//! Main task for a board integration. All receiver-specific calls are supplied
//! by the display owner. The application never scans for a free framebuffer.
use super::{
    abi::*, Reply, StatusReport, INVALID, LIGHT, PROFILE, PROFILE_MAX, SOUND, STALE, STATE,
};
use core::{ffi::c_void, mem::size_of};

type Ctx = *mut c_void;
#[repr(C)]
#[derive(Default)]
pub struct Message {
    kind: u32,
    focus: u32,
    first: u32,
    second: u32,
    ms: u32,
}
#[repr(C)]
pub struct Port {
    abi: u32,
    bytes: u32,
    ctx: Ctx,
    local: u32,
    lights: u32,
    scratch: *mut u8,
    capacity: usize,
    loaded: usize,
    next: Option<unsafe extern "C" fn(Ctx, *mut Message) -> i32>,
    output: Option<unsafe extern "C" fn(Ctx, *const StatusReport, u32) -> i32>,
    store: Option<unsafe extern "C" fn(Ctx, *const u8, usize) -> i32>,
    hide: Option<unsafe extern "C" fn(Ctx, u32)>,
    now: *const crate::media::Now,
}

fn checked(n: i32) -> Reply<i32> {
    if n < 0 {
        Err(n)
    } else {
        Ok(n)
    }
}
fn info() -> Reply<StatusReport> {
    let mut s = StatusReport::default();
    // SAFETY: valid private result with the matching ABI layout.
    checked(unsafe { material_status(&mut s, size_of::<StatusReport>()) })?;
    Ok(s)
}
impl Port {
    fn validate(&self) -> bool {
        self.abi == material_abi()
            && self.bytes as usize == size_of::<Self>()
            && !self.scratch.is_null()
            && self.capacity == PROFILE_MAX
            && self.loaded <= self.capacity
            && self.next.is_some()
            && self.output.is_some()
            && self.store.is_some()
            && self.hide.is_some()
    }
    fn persist(&self, state: &StatusReport) -> Reply<()> {
        // SAFETY: the owner supplies a private 64 KiB scratch buffer for this run.
        let n = checked(unsafe { material_save(state.revision, self.scratch, self.capacity) })?;
        // SAFETY: valid until the callback returns. The board commits atomically.
        checked(unsafe { self.store.ok_or(INVALID)?(self.ctx, self.scratch, n as usize) })?;
        Ok(())
    }
    fn hide(&self, focus: u32) -> Reply<()> {
        // SAFETY: a second hide must be harmless. Priority has already been
        // handled by the compositor, outside this event loop.
        unsafe { self.hide.ok_or(INVALID)?(self.ctx, focus) };
        checked(material_suspend(focus))?;
        Ok(())
    }
    fn pump(&self) -> Reply<()> {
        let mut state = info()?;
        let mut dirty = false;
        loop {
            let mut msg = Message::default();
            // SAFETY: the supplied receiver task writes at most one message.
            checked(unsafe { self.next.ok_or(INVALID)?(self.ctx, &mut msg) })?;
            let Message {
                kind,
                focus,
                first,
                second,
                ms,
            } = msg;
            let flags = match kind {
                0 => {
                    if state.focus != 0 {
                        self.hide(state.focus)?;
                    }
                    if dirty {
                        self.persist(&state)?;
                    }
                    return Ok(());
                }
                1..=10 | 12 | 14 | 16..=23 if state.focus == 0 || focus != state.focus => continue,
                1..=10 => {
                    if first > u16::MAX.into() || second > u16::MAX.into() {
                        checked(material_event(focus, 4, 0, 0, ms))?
                    } else {
                        match material_event(focus, kind, first as u16, second as u16, ms) {
                            INVALID | STATE => checked(material_event(focus, 4, 0, 0, ms))?,
                            n => checked(n)?,
                        }
                    }
                }
                11 => {
                    if state.focus != 0 || focus != 0 {
                        return Err(STATE);
                    }
                    checked(material_resume())? | SOUND | LIGHT
                }
                12 => {
                    self.hide(focus)?;
                    0
                }
                13 => checked(material_clock(first, second))?,
                14 => {
                    let [configured, allowed, active, step] = first.to_le_bytes();
                    checked(material_projection(configured, allowed, active, step))?
                }
                15 => {
                    if dirty {
                        self.persist(&state)?;
                        dirty = false;
                    }
                    continue;
                }
                18..=23 => {
                    let n = material_media_key(focus, kind, first, second);
                    if n == STALE {
                        continue;
                    }
                    checked(n)?
                }
                17 => checked(material_display_report(focus, first, second))?,
                16 => {
                    // SAFETY: the event callback writes a complete snapshot in the
                    // port's mailbox. It stays immutable until the next callback.
                    let n = unsafe {
                        material_playback(focus, self.now, size_of::<crate::media::Now>())
                    };
                    if n == STALE {
                        continue;
                    }
                    checked(n)?
                }
                _ => return Err(INVALID),
            };
            state = info()?;
            dirty |= flags & PROFILE != 0;
            if flags != 0 && state.focus != 0 {
                // SAFETY: output receives a borrowed immutable report. The owner
                // checks its grant again on presentation, even after copying.
                let n = unsafe { self.output.ok_or(INVALID)?(self.ctx, &state, flags as u32) };
                if n == STALE {
                    self.hide(state.focus)?;
                    state = info()?;
                } else {
                    checked(n)?;
                }
            }
        }
    }
}
/// Main receiver entry. It returns to the caller on stop or any port failure.
///
/// # Safety
/// The owner keeps the complete port, callbacks, context and exclusive scratch
/// space alive until return. Only this task may change UI state while running.
/// The caller must initialize the arena once before entering on bare metal.
#[no_mangle]
pub unsafe extern "C" fn material_run(port: *const Port) -> i32 {
    if port.is_null() || !port.is_aligned() {
        return INVALID;
    }
    // SAFETY: the port is borrowed, never retained or modified.
    let port = unsafe { &*port };
    if !port.validate() {
        return INVALID;
    }
    // SAFETY: loaded bytes are readable and bounded by the caller's buffer.
    let opened = unsafe { material_start(port.local, port.lights, port.scratch, port.loaded) };
    if opened != 0 {
        return opened;
    }
    let result = port.pump();
    if let Ok(state) = info() {
        if state.focus != 0 {
            let _ = port.hide(state.focus);
        }
    }
    let stopped = material_stop();
    result.map_or_else(|e| e, |()| stopped)
}
