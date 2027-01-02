//! C entry points for one receiver and one board-assigned video layer.
//! No background thread, OS syscalls, file paths, raw registers or presumed
//! display addresses. UI and audio use independent, nonblocking locks.
use super::{
    audio::MixerState, Home, Input, Reply, StatusReport, BUSY, IMAGE_BYTES, INVALID, PROFILE_MAX,
    SPACE, STALE, STATE,
};
use alloc::boxed::Box;
use avh_state::connection::Status;
use core::{ptr, slice};
use spin::Mutex;
static APP: Mutex<Option<Box<Home>>> = Mutex::new(None);
static AUDIO: Mutex<Option<MixerState>> = Mutex::new(None);
#[cfg(test)]
pub(super) static TEST_APP_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(any(test, target_os = "none"))]
use super::{token, SoundIntent};
#[cfg(any(test, target_os = "none"))]
#[path = "art.rs"]
mod art;
#[path = "bt_art.rs"]
mod bt_art;
#[cfg(any(test, target_os = "none"))]
#[path = "native_bridge.rs"]
mod native_bridge;
#[cfg(test)]
pub(super) use native_bridge::push_volume;
#[cfg(any(test, target_os = "none"))]
#[path = "native_prefs.rs"]
mod native_prefs;
#[cfg(any(test, target_os = "none"))]
#[path = "native_sound.rs"]
mod native_sound;
#[cfg(test)]
#[path = "native_sound_ui_tests.rs"]
mod native_sound_ui_tests;
#[cfg(any(test, target_os = "none"))]
#[path = "native_tone.rs"]
mod native_tone;

/// Plain provenance tag for a downstream board link. This is not a signature.
#[no_mangle]
pub static MATERIAL_SOURCE: [u8; 64] = {
    let mut tag = [0; 64];
    if let Some(value) = option_env!("AVH_HOME_SOURCE") {
        let bytes = value.as_bytes();
        assert!(bytes.len() == 64);
        let mut i = 0;
        while i < 64 {
            tag[i] = bytes[i];
            i += 1;
        }
    }
    tag
};

fn result(v: Reply<i32>) -> i32 {
    v.unwrap_or_else(|code| code)
}
fn with(f: impl FnOnce(&mut Home) -> Reply<i32>) -> i32 {
    let Some(mut guard) = APP.try_lock() else {
        return BUSY;
    };
    let Some(home) = guard.as_deref_mut() else {
        return STATE;
    };
    result(f(home))
}
fn light(value: u32) -> Reply<Option<bool>> {
    match value {
        0 => Ok(None),
        1 => Ok(Some(false)),
        2 => Ok(Some(true)),
        _ => Err(INVALID),
    }
}
/// Empty slices may be represented by a null pointer.
unsafe fn input<'a>(p: *const u8, len: usize, max: usize) -> Reply<&'a [u8]> {
    if len == 0 {
        return Ok(&[]);
    }
    if p.is_null() || len > max {
        return Err(INVALID);
    }
    // SAFETY: each exported entry documents the caller's memory contract.
    Ok(unsafe { slice::from_raw_parts(p, len) })
}
#[no_mangle]
pub extern "C" fn material_abi() -> u32 {
    0x0001_0000
}

/// # Safety
/// For the cooperative controller port only. The owner must keep this
/// allocation exclusive for the lifetime of the controller process.
#[cfg(target_os = "none")]
#[no_mangle]
pub unsafe extern "C" fn material_native_start(base: *mut u8, bytes: usize, minutes: u32) -> i32 {
    // SAFETY: the board holds this entire arena until power down.
    let code = unsafe { crate::heap::initialize(base, bytes, true) };
    if code != 0 {
        return code;
    }
    // SAFETY: no profile is supplied at first start.
    let code = unsafe { material_start(minutes, 0, ptr::null(), 0) };
    if code != 0 {
        return code;
    }
    with(|home| {
        home.panel.factory_home = true;
        Ok(0)
    })
}

/// The board owns the surface exclusively between UI calls. Its presenter
/// can exchange the pixels with its inactive slot for a reversible handoff.
/// It must restore RGBA before the next UI call or retire the whole frame.
#[cfg(target_os = "none")]
#[no_mangle]
pub extern "C" fn material_native_pixels(focus: u32, frame: u32) -> *mut u8 {
    let Some(mut guard) = APP.try_lock() else {
        return ptr::null_mut();
    };
    guard
        .as_mut()
        .filter(|h| h.panel.factory_home && h.require(focus).is_ok() && h.generation == frame)
        .and_then(|h| h.frame.as_mut())
        .map_or(ptr::null_mut(), |f| f.p.pixels.data_mut().as_mut_ptr())
}

/// # Safety
/// profile must be readable for len bytes, or null with zero length.
#[no_mangle]
pub unsafe extern "C" fn material_start(
    local: u32,
    lights: u32,
    profile: *const u8,
    len: usize,
) -> i32 {
    #[cfg(target_os = "none")]
    if !crate::heap::ready() {
        return STATE;
    }
    let Some(mut guard) = APP.try_lock() else {
        return BUSY;
    };
    if guard.is_some() {
        return STATE;
    }
    result((|| {
        // SAFETY: borrowed for this call only.
        let profile = unsafe { input(profile, len, PROFILE_MAX) }?;
        *guard = Some(Box::new(Home::start(profile, local, light(lights)?)?));
        Ok(0)
    })())
}
#[no_mangle]
pub extern "C" fn material_stop() -> i32 {
    let Some(mut guard) = APP.try_lock() else {
        return BUSY;
    };
    if !guard.as_ref().is_some_and(|s| s.focus == 0) {
        return STATE;
    }
    let Some(mut stream) = AUDIO.try_lock() else {
        return BUSY;
    };
    *stream = None;
    *guard = None;
    0
}
#[no_mangle]
pub extern "C" fn material_resume() -> i32 {
    with(Home::acquire)
}
#[no_mangle]
pub extern "C" fn material_suspend(focus: u32) -> i32 {
    with(|s| s.release(focus))
}
#[no_mangle]
pub extern "C" fn material_event(focus: u32, op: u32, x: u16, y: u16, ms: u32) -> i32 {
    with(|s| {
        s.require(focus)?;
        if op > 3 && (x != 0 || y != 0) {
            s.cancel();
            return Err(INVALID);
        }
        let ev = match op {
            1 => Input::Down(x, y),
            2 => Input::Move(x, y),
            3 => Input::Up(x, y),
            4 => Input::Cancel,
            5 => Input::Home,
            6 => Input::Back,
            7 => Input::Eq,
            8 => Input::Sub,
            9 => Input::Light,
            10 => Input::Settings,
            _ => {
                s.cancel();
                return Err(INVALID);
            }
        };
        s.input(focus, ev, ms)
    })
}
/// Advance active Material 3 animations at ~60 FPS (0=idle, 1=animating, 2=settled).
#[cfg(target_os = "none")]
#[no_mangle]
pub extern "C" fn material_native_anim(focus: u32, ms: u32) -> i32 {
    with(|s| s.anim_tick(focus, ms))
}

/// Take three rectangles `[x0, y0, x1, y1]` that cover everything drawn since
/// the previous call, up to and including `frame`. Empty when `x0 >= x1`.
/// # Safety
/// `out` must point to 12 writable aligned `u16` values.
#[cfg(target_os = "none")]
#[no_mangle]
pub unsafe extern "C" fn material_native_dirty(focus: u32, frame: u32, out: *mut u16) -> i32 {
    if out.is_null() || !out.is_aligned() {
        return INVALID;
    }
    with(|s| {
        let rects = s.take_dirty(focus, frame)?.rects();
        // SAFETY: caller provides 12 aligned writable u16s.
        unsafe { ptr::copy_nonoverlapping(rects.as_ptr().cast(), out, 12) };
        Ok(0)
    })
}

#[no_mangle]
pub extern "C" fn material_clock(local: u32, lights: u32) -> i32 {
    with(|s| s.clock(local, light(lights)?))
}
#[no_mangle]
pub extern "C" fn material_media_key(focus: u32, key: u32, session: u32, item: u32) -> i32 {
    with(|s| s.media_key(focus, key, session, item))
}
#[no_mangle]
pub extern "C" fn material_display_report(focus: u32, backlight: u32, refresh_millihz: u32) -> i32 {
    with(|s| s.display(focus, backlight, refresh_millihz))
}
/// Controller-only duty and settled thermal limit (zero means no limit).
/// The 8.11 controller has no refresh-rate telemetry.
#[cfg(target_os = "none")]
#[no_mangle]
pub extern "C" fn material_native_display_report(focus: u32, backlight: u32, limit: u32) -> i32 {
    with(|s| s.display_report(focus, backlight, 0, limit))
}
#[no_mangle]
pub extern "C" fn material_projection(configured: u8, allowed: u8, active: u8, step: u8) -> i32 {
    with(|s| {
        let v = if [configured, allowed, active, step] == [0; 4] {
            None
        } else {
            Some(Status::decode([1, configured, allowed, active, step]).map_err(|_| INVALID)?)
        };
        Ok(s.phone(v))
    })
}
#[repr(C)]
struct NowWithAlbum {
    now: crate::media::Now,
    album: [u8; 96],
}
const _: () = assert!(size_of::<NowWithAlbum>() == 352);

/// # Safety
/// The caller supplies one aligned, initialized material_now or
/// material_now_with_album of the advertised size for this synchronous call.
#[no_mangle]
pub unsafe extern "C" fn material_playback(
    focus: u32,
    now: *const crate::media::Now,
    len: usize,
) -> i32 {
    if now.is_null() || !now.is_aligned() {
        return INVALID;
    }
    if len == size_of::<NowWithAlbum>() {
        // SAFETY: now is the first field and both layouts have u32 alignment.
        let record = unsafe { &*now.cast::<NowWithAlbum>() };
        if record.now.source != 2 {
            return INVALID;
        }
        let album = crate::bridge::cstr_clean(&record.album);
        return with(|s| s.playback_with_album(focus, record.now, album));
    }
    if len != size_of::<crate::media::Now>() {
        return INVALID;
    }
    // SAFETY: the caller owns the immutable record and Rust retains no pointer.
    let report = unsafe { now.read() };
    with(|s| s.playback(focus, report))
}
/// # Safety
/// The pointer must be readable for len bytes during this synchronous call.
/// Pass packed blocks per material_home.h, or null and zero to clear.
#[no_mangle]
pub unsafe extern "C" fn material_cover(
    focus: u32,
    session: u32,
    item: u32,
    blocks: *const u8,
    len: usize,
) -> i32 {
    with(|s| {
        // SAFETY: input is bounded and copied before returning to the caller.
        s.cover(focus, session, item, unsafe {
            input(blocks, len, crate::artwork::BYTES)
        }?)
    })
}
/// # Safety
/// key points to len readable UTF-8 bytes. out is a separate aligned i16.
/// An invalid key, action or stale revision leaves the output untouched.
#[no_mangle]
pub unsafe extern "C" fn material_setting(
    revision: u32,
    key: *const u8,
    len: usize,
    out: *mut i16,
) -> i32 {
    if out.is_null() || !out.is_aligned() {
        return INVALID;
    }
    with(|s| {
        // SAFETY: the caller lends the key for this call only.
        let id = core::str::from_utf8(unsafe { input(key, len, 64)? }).map_err(|_| INVALID)?;
        let value = s.setting(revision, id)?;
        // SAFETY: the caller supplies an exclusive, aligned out parameter.
        unsafe { out.write(value) };
        Ok(0)
    })
}
/// # Safety
/// dst points to a writable, exclusive status struct of the given size.
#[no_mangle]
pub unsafe extern "C" fn material_status(dst: *mut StatusReport, len: usize) -> i32 {
    if dst.is_null() || !dst.is_aligned() || len != size_of::<StatusReport>() {
        return INVALID;
    }
    with(|s| {
        // SAFETY: caller owns one status object. No references are retained.
        unsafe { dst.write(s.status()) };
        Ok(0)
    })
}
/// # Safety
/// dst must be ordinary writable RAM of len bytes, exclusive for this call.
/// Present via the board compositor only if focus still belongs to Home.
#[no_mangle]
pub unsafe extern "C" fn material_blit(
    focus: u32,
    frame: u32,
    dst: *mut u8,
    len: usize,
    stride: usize,
    format: u32,
) -> i32 {
    if dst.is_null() || len > isize::MAX as usize {
        return INVALID;
    }
    with(|s| {
        // SAFETY: exclusive output provided by the caller. No MMIO or DMA in progress.
        s.copy_frame(
            focus,
            frame,
            unsafe { slice::from_raw_parts_mut(dst, len) },
            stride,
            format.try_into()?,
        )?;
        Ok(0)
    })
}
/// # Safety
/// dst must be writable and exclusive for cap bytes, or null with cap=0
/// to query the required size. Returns the exact number of profile bytes.
#[no_mangle]
pub unsafe extern "C" fn material_save(revision: u32, dst: *mut u8, cap: usize) -> i32 {
    if dst.is_null() && cap != 0 {
        return INVALID;
    }
    with(|s| {
        if revision != s.revision {
            return Err(STALE);
        }
        let bytes = s.snapshot()?;
        if !dst.is_null() {
            if cap < bytes.len() {
                return Err(SPACE);
            }
            // SAFETY: caller-owned memory disjoint from internal allocations.
            unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len()) }
        }
        Ok(bytes.len() as i32)
    })
}
/// # Safety
/// rgb is a readable packed 840x480 RGB image or null with len=0 to clear.
#[no_mangle]
pub unsafe extern "C" fn material_wallpaper(rgb: *const u8, len: usize) -> i32 {
    with(|s| {
        // SAFETY: copied into the heap before returning.
        s.wallpaper(unsafe { input(rgb, len, IMAGE_BYTES) }?)
    })
}
#[no_mangle]
pub extern "C" fn material_audio_prepare(
    revision: u32,
    rate: u32,
    channels: u32,
    output: u32,
) -> i32 {
    with(|s| {
        if s.sound_revision != revision {
            return Err(STALE);
        }
        let next = MixerState::prepare(
            &s.panel.settings,
            revision,
            rate,
            channels as usize,
            output as usize,
        )?;
        let mut guard = AUDIO.try_lock().ok_or(BUSY)?;
        if let Some(existing) = guard.as_mut() {
            existing.replace(next);
        } else {
            *guard = Some(next);
        }
        Ok(0)
    })
}
#[no_mangle]
pub extern "C" fn material_audio_stop() -> i32 {
    let Some(mut stream) = AUDIO.try_lock() else {
        return BUSY;
    };
    *stream = None;
    0
}
/// # Safety
/// Use non-overlapping interleaved signed PCM buffers, each aligned to i16.
/// Lengths are sample counts, not bytes. No pointers are retained.
#[no_mangle]
pub unsafe extern "C" fn material_audio(
    src: *const i16,
    n: usize,
    dst: *mut i16,
    cap: usize,
) -> i32 {
    if src.is_null()
        || dst.is_null()
        || !src.is_aligned()
        || !dst.is_aligned()
        || n == 0
        || n > 2048 * 10
        || cap == 0
        || cap > isize::MAX as usize / 2
    {
        return INVALID;
    }
    let cap = cap.min(2048 * 5);
    let (a, b) = (src as usize, dst as usize);
    if a < b.saturating_add(2 * cap) && b < a.saturating_add(2 * n) {
        return INVALID;
    }
    let Some(mut stream) = AUDIO.try_lock() else {
        return BUSY;
    };
    let Some(m) = stream.as_mut() else {
        return STATE;
    };
    // SAFETY: caller guarantees live input and exclusive output until return.
    let (src, dst) = unsafe {
        (
            slice::from_raw_parts(src, n),
            slice::from_raw_parts_mut(dst, cap),
        )
    };
    result(m.process(src, dst).map(|count| count as i32))
}
