//! Native bridge ABI exports matching `panel/port/avh811/bridge.h`:
//! Master Volume & HUD, Live Telemetry/Diagnostics, Ring-Buffer Debug Log,
//! and Outbound Native Hardware Action Queue.
//! Included from `panel/src/home/abi.rs` for `#[cfg(any(test, target_os = "none"))]`.
use super::{with, Home, Reply, INVALID, STATE};
use crate::{
    bridge::{
        format_log_entry, NativeTelemetry, AVH_ACT_NONE, AVH_MUTE_ATT, LOG_CAP,
    },
    menu::View,
    ui::Page,
};
use core::mem::size_of;

pub(super) fn push_volume(
    home: &mut Home,
    focus: u32,
    vol: u8,
    mute_mode: u8,
    show_hud: u8,
) -> Reply<i32> {
    if (vol > 40 && vol != 0xff) || mute_mode > AVH_MUTE_ATT || show_hud > 1 {
        return Err(INVALID);
    }
    if !home.panel.factory_home {
        return Err(STATE);
    }
    home.require(focus)?;

    let next_vol = (vol <= 40).then_some(vol);
    let next_hud = show_hud != 0;
    let vol_changed = home.panel.master_vol != next_vol || home.panel.mute_mode != mute_mode;
    let hud_changed = home.panel.vol_hud_active != next_hud;

    home.panel.master_vol = next_vol;
    home.panel.mute_mode = mute_mode;
    home.panel.vol_hud_active = next_hud;

    let visible_vol = home.panel.page == Page::Settings
        && matches!(
            home.panel.menu.current(),
            Some(View::Leaf("diagnostics" | "volume" | "wheel" | "wheel_learn"))
        );
    if hud_changed || (vol_changed && (next_hud || visible_vol)) {
        Ok(home.paint())
    } else {
        Ok(0)
    }
}

pub(super) fn push_telemetry(home: &mut Home, focus: u32, snap: NativeTelemetry) -> Reply<i32> {
    if !home.panel.factory_home {
        return Err(STATE);
    }
    home.require(focus)?;

    // Task 31 polls again after release. Never bind a held hit target to
    // a different source or cache a report that wasn't applied.
    if home.pressed.is_some() || home.touch.preview().is_some() {
        return Ok(0);
    }
    if !home.readback_due && home.panel.telemetry == Some(snap) {
        return Ok(0);
    }
    home.readback_due = false;
    let prev_disc = home
        .panel
        .telemetry
        .as_ref()
        .map(|t| (t.disc_avail != 0, t.front_source == 6, t.disc_active()));
    let next_disc = Some((snap.disc_avail != 0, snap.front_source == 6, snap.disc_active()));
    let disc_changed = prev_disc != next_disc;
    let wireless_changed = home.panel.wireless_report() != snap.wireless();
    home.panel.telemetry = Some(snap);

    if snap.master_vol <= 40 && home.panel.master_vol.is_none() {
        home.panel.master_vol = Some(snap.master_vol);
    }
    if snap.mute_state <= AVH_MUTE_ATT && home.panel.mute_mode == 0 {
        home.panel.mute_mode = snap.mute_state;
    }

    // Seed hardware settings non-destructively when idle (no outbound actions emitted).
    // speaker_mode is strictly read-only and never emitted back to Pioneer.
    let settings_changed;
    let mut panel_changed = false;
    let source_flags;
    {
        if (2..=4).contains(&snap.smartphone_mode)
            && home.panel.smartphone_mode != snap.smartphone_mode
        {
            home.panel.smartphone_mode = snap.smartphone_mode;
            panel_changed = true;
        }
        if (snap.autoeq_en == 1 || snap.autoeq_en == 2)
            && home.panel.autoeq_en != snap.autoeq_en
        {
            home.panel.autoeq_en = snap.autoeq_en;
            panel_changed = true;
        }

        let s = &mut home.panel.settings;
        let before = s.clone();

        for (i, id) in ["gain0", "gain1", "gain2", "gain3"].into_iter().enumerate() {
            let v = snap.spk_levels[i];
            if (-24..=10).contains(&v) {
                s.set(id, i16::from(v));
            }
        }
        if snap.speaker_mode == 1 || snap.speaker_mode == 2 {
            s.set("speaker_mode", i16::from(snap.speaker_mode - 1));
        }
        if snap.listen_pos <= 4 {
            s.set("seat", i16::from(snap.listen_pos));
        }
        if snap.ta_mode <= 1 {
            s.set("time_align", i16::from(snap.ta_mode));
        }
        if snap.rear_out == 1 || snap.rear_out == 2 {
            s.set("rear_output", i16::from(snap.rear_out - 1));
        }
        if snap.bt_audio_en == 1 || snap.bt_audio_en == 2 {
            s.set("bt_audio", i16::from(snap.bt_audio_en - 1));
        }
        if snap.bt_autoconn <= 1 {
            s.set("auto_connect", i16::from(snap.bt_autoconn));
        }
        if snap.bt_visibility <= 1 {
            s.set("visible", i16::from(snap.bt_visibility));
        }
        if snap.bt_autoanswer == 1 || snap.bt_autoanswer == 2 {
            s.set("answer", i16::from(snap.bt_autoanswer - 1));
        }
        if snap.usb_mtp_mode == 1 || snap.usb_mtp_mode == 2 {
            s.set("usb_mtp", i16::from(snap.usb_mtp_mode - 1));
        }
        if snap.aux_en == 1 || snap.aux_en == 2 {
            s.set("aux", i16::from(snap.aux_en - 1));
        }
        if snap.cam_en == 1 || snap.cam_en == 2 {
            s.set("camera_input", i16::from(snap.cam_en - 1));
        }
        if let Some(id) = crate::menu::active_sla_row(&snap) {
            s.set(id, i16::from(snap.sla_db));
        }
        source_flags = home.follow_front(&snap);
        let s = &mut home.panel.settings;
        for (i, (id, lo, hi)) in [
            ("black", -24i8, 24i8),
            ("picture_contrast", -24, 24),
            ("chroma", -24, 24),
            ("hue", -24, 24),
            ("temp", -3, 3),
        ]
        .into_iter()
        .enumerate()
        {
            let v = snap.pic_vals[i];
            if s.value("picture_source") == 0 && (lo..=hi).contains(&v) {
                s.set(id, i16::from(v));
            }
        }
        settings_changed = *s != before;
    }

    let visible = matches!(home.panel.page, Page::Player | Page::Light | Page::Phone(_))
        || (home.panel.page == Page::Home && (disc_changed || wireless_changed))
        || (home.panel.page == Page::Settings
            && matches!(
                home.panel.menu.current(),
                Some(View::PairPhone | View::HandsFree | View::ForgetPhone(_))
                | Some(View::Choices("front_hp" | "rear_hp" | "hp_order" | "rear_output"))
                | Some(View::Leaf(
                    "diagnostics"
                        | "filters"
                        | "wheel"
                        | "wheel_learn"
                        | "volume"
                        | "sources"
                        | "other_levels"
                        | "device"
                        | "info"
                        | "update"
                        | "bluetooth"
                        | "paired"
                        | "bt_clear"
                        | "pairing"
                        | "calls"
                        | "projection"
                        | "formats"
                        | "speakers"
                        | "timing"
                        | "speaker_output"
                        | "autoeq"
                        | "measure"
                        | "profiles"
                        | "input"
                        | "rear"
                        | "camera_view"
                        | "picture"
                        | "brightness"
                        | "source_picture"
                ))
            ));

    if visible || settings_changed || panel_changed || source_flags != 0 {
        Ok(home.paint() | source_flags)
    } else {
        Ok(0)
    }
}

pub(super) fn push_log(home: &mut Home, ms: u32, tag: u8, a: u8, b: u8, val: u32) -> Reply<i32> {
    let line = format_log_entry(ms, tag, a, b, val);
    let log = &mut home.panel.debug_log;
    if log.len() >= LOG_CAP {
        log.pop_front();
    }
    log.push_back(line);
    if home.focus != 0
        && home.panel.page == Page::Settings
        && home.panel.menu.current() == Some(View::Leaf("debug_log"))
    {
        Ok(home.paint())
    } else {
        Ok(0)
    }
}

pub(super) fn take_action(home: &mut Home, focus: u32) -> Reply<Option<(u32, i32, i32)>> {
    if !home.panel.factory_home {
        return Err(STATE);
    }
    home.require(focus)?;
    let action = home.native_actions.pop_front();
    // A rejected command can produce the same exact hardware report as
    // before the edit. Reconcile even that report with the UI once.
    home.readback_due |= action.is_some();
    Ok(action)
}

/// Push live Master Volume (0..40 or 0xff), mute state (0..3), and HUD visibility (0/1).
#[no_mangle]
pub extern "C" fn material_native_volume(
    focus: u32,
    vol: u8,
    mute_mode: u8,
    show_hud: u8,
) -> i32 {
    with(|home| push_volume(home, focus, vol, mute_mode, show_hud))
}

/// Push live 384-byte hardware telemetry snapshot into Rust.
///
/// # Safety
/// `t` must point to a readable, aligned `NativeTelemetry` of 384 bytes.
#[no_mangle]
pub unsafe extern "C" fn material_native_telemetry(
    focus: u32,
    t: *const NativeTelemetry,
    bytes: usize,
) -> i32 {
    if t.is_null() || !t.is_aligned() || bytes != size_of::<NativeTelemetry>() {
        return INVALID;
    }
    // SAFETY: caller provides one valid, aligned NativeTelemetry for this call.
    let snap = unsafe { t.read() };
    with(|home| push_telemetry(home, focus, snap))
}

/// Append one compact timestamped controller event to Rust's 32-entry ring-buffer debug log.
#[no_mangle]
pub extern "C" fn material_native_log(ms: u32, tag: u8, a: u8, b: u8, val: u32) -> i32 {
    with(|home| push_log(home, ms, tag, a, b, val))
}

/// Dequeue at most one pending outbound hardware action `(op, arg0, arg1)`.
/// Returns 1 if an action was popped, 0 if empty, <0 on error.
///
/// # Safety
/// `op_out`, `arg0_out`, and `arg1_out` must be valid, aligned, writable pointers.
#[no_mangle]
pub unsafe extern "C" fn material_native_action_take(
    focus: u32,
    op_out: *mut u32,
    arg0_out: *mut i32,
    arg1_out: *mut i32,
) -> i32 {
    if op_out.is_null()
        || arg0_out.is_null()
        || arg1_out.is_null()
        || !op_out.is_aligned()
        || !arg0_out.is_aligned()
        || !arg1_out.is_aligned()
    {
        return INVALID;
    }
    with(|home| {
        let popped = take_action(home, focus)?;
        if let Some((op, arg0, arg1)) = popped {
            // SAFETY: caller supplies aligned writable outputs.
            unsafe {
                op_out.write(op);
                arg0_out.write(arg0);
                arg1_out.write(arg1);
            }
            Ok(1)
        } else {
            // SAFETY: caller supplies aligned writable outputs.
            unsafe {
                op_out.write(AVH_ACT_NONE);
                arg0_out.write(0);
                arg1_out.write(0);
            }
            Ok(0)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        bridge::{
            AVH_ACT_MUTE_TOGGLE, AVH_ACT_VOL_UP, AVH_LOG_BOOT, AVH_LOG_VOLUME_CMD,
            AVH_MUTE_CLEAR, AVH_MUTE_MUTED, AVH_WIFI_USB_DETECTED,
        },
        home::{
            abi::{APP, TEST_APP_LOCK},
            Home, BUSY, FRAME, STALE,
        },
        menu::{Command, View},
        ui::{Act, Page},
    };
    use core::ptr;

    const NOW: u32 = 29_974_208;

    struct ClearApp;
    impl Drop for ClearApp {
        fn drop(&mut self) {
            *APP.lock() = None;
        }
    }

    #[test]
    fn wheel_volume_redraws_and_a_held_mute_cannot_undo_it() {
        use crate::bridge::AVH_ACT_VOL_DOWN;
        use crate::home::{tests::native_opened, Input};
        let mut m = native_opened();
        let f = m.focus;
        m.apply(Act::Show(Page::Settings), 0, 0);
        m.apply(Act::Menu(Command::Open(View::Leaf("volume"))), 0, 0);
        assert_eq!(push_volume(&mut m, f, 12, AVH_MUTE_CLEAR, 0), Ok(FRAME));
        let target = Act::MasterMute(AVH_MUTE_CLEAR);
        let (x, y) = m.frame.as_ref().unwrap().center(target).unwrap();
        m.input(f, Input::Down(x as u16, y as u16), 10).unwrap();
        assert_eq!(push_volume(&mut m, f, 13, AVH_MUTE_MUTED, 0), Ok(FRAME));
        m.input(f, Input::Up(x as u16, y as u16), 40).unwrap();
        assert_eq!(take_action(&mut m, f), Ok(None));
        assert_eq!(m.panel.master_vol, Some(13));
        assert_eq!(m.panel.mute_mode, AVH_MUTE_MUTED);
        for (key, op, arg) in [
            (21, AVH_ACT_VOL_DOWN, 0),
            (22, AVH_ACT_VOL_UP, 0),
            (23, AVH_ACT_MUTE_TOGGLE, i32::from(AVH_MUTE_MUTED)),
        ] {
            m.media_key(f, key, 0, 0).unwrap();
            assert_eq!(take_action(&mut m, f), Ok(Some((op, arg, 0))));
            assert_eq!(take_action(&mut m, f), Ok(None));
        }
    }

    #[test]
    fn leaving_failed_usb_selection_restores_the_playing_radio_without_a_switch() {
        use crate::home::{tests::native_opened, QUERY, SOURCE};
        let mut m = native_opened();
        let f = m.focus;
        let radio = NativeTelemetry { front_source: 2, ..Default::default() };
        push_telemetry(&mut m, f, radio).unwrap();
        assert_eq!(m.panel.settings.mixer.active_source(), 3);
        assert_ne!(m.apply(Act::Source(4), 0, 0) & SOURCE, 0);
        assert_eq!(m.panel.page, Page::Player);
        let usb = m.session;
        push_telemetry(&mut m, f, radio).unwrap();
        assert_eq!(m.panel.settings.mixer.active_source(), 4);
        assert_eq!(m.apply(Act::Show(Page::Home), 0, 0) & (SOURCE | QUERY), QUERY);
        assert_eq!(m.panel.settings.mixer.active_source(), 3);
        assert_ne!(m.session, usb);
        assert_ne!(m.session, 0);
        assert_eq!(take_action(&mut m, f), Ok(None));
    }

    #[test]
    fn live_source_and_rejected_edits_follow_the_next_receiver_report() {
        use crate::home::{tests::native_opened, QUERY};
        let mut m = native_opened();
        let f = m.focus;
        let mut tel = NativeTelemetry {
            front_source: 22,
            bt_audio_en: 2,
            carplay_raw: 3,
            sla_db: -2,
            ..Default::default()
        };
        assert_eq!(push_telemetry(&mut m, f, tel), Ok(FRAME | QUERY));
        assert_eq!(m.panel.settings.mixer.active_source(), 2);
        assert_eq!(take_action(&mut m, f), Ok(None));
        m.apply(Act::Menu(Command::Delta("src2", 1)), 0, 0);
        assert_eq!(m.panel.settings.value("src2"), -1);
        assert_eq!(take_action(&mut m, f), Ok(Some((crate::bridge::AVH_ACT_SLA, -1, 22))));
        push_telemetry(&mut m, f, tel).unwrap();
        assert_eq!(m.panel.settings.value("src2"), -2);
        m.apply(Act::Menu(Command::Tap("bt_audio")), 0, 0);
        assert_eq!(m.session, 0);
        assert!(take_action(&mut m, f).unwrap().is_some());
        assert_eq!(push_telemetry(&mut m, f, tel), Ok(FRAME | QUERY));
        assert_ne!(m.session, 0);
        m.clock(NOW, Some(false)).unwrap();
        tel.front_source = 6;
        tel.disc_avail = 1;
        tel.disc_form = 2;
        tel.disc_state = 3;
        assert_eq!(push_telemetry(&mut m, f, tel), Ok(FRAME | QUERY));
        let disc = m.session;
        assert!(m.panel.disc_view);
        let frame = m.frame.as_ref().unwrap();
        assert!(frame.center(Act::DiscOpen).is_some());
        crate::home::tests::assert_compact_frame_clean(frame, "disc-and-clock");
        tel.front_source = 16;
        assert_eq!(push_telemetry(&mut m, f, tel), Ok(FRAME | QUERY));
        assert_ne!(m.session, disc);
        assert!(!m.panel.disc_view);
        tel.front_source = 1;
        assert_eq!(push_telemetry(&mut m, f, tel), Ok(FRAME));
        assert_eq!(m.session, 0);
        assert_eq!(take_action(&mut m, f), Ok(None));
    }

    #[test]
    fn bluetooth_album_updates_are_atomic_and_legacy_reports_clear_them() {
        use crate::home::abi::{material_playback, NowWithAlbum};
        use crate::media::{Now, PLAYBACK, PLAYING, SKIP};
        let _serial = TEST_APP_LOCK.lock().unwrap();
        let _cleanup = ClearApp;
        let mut home = crate::home::tests::native_opened();
        home.apply(Act::Source(2), 0, 0);
        let focus = home.focus;
        let mut record = NowWithAlbum {
            now: Now {
                session: home.session,
                source: 2,
                item: 7,
                state: PLAYING,
                caps: PLAYBACK | SKIP,
                modes: 0,
                position_ms: 1000,
                duration_ms: 3000,
                band: 0,
                khz: 0,
                presets: [0; 6],
                title: [0; 96],
                artist: [0; 96],
            },
            album: [0; 96],
        };
        record.now.title[..4].copy_from_slice(b"Song");
        *APP.lock() = Some(alloc::boxed::Box::new(home));
        let send = |r: &NowWithAlbum, bytes| {
            // SAFETY: both the legacy prefix and extension are initialized.
            unsafe { material_playback(focus, core::ptr::addr_of!(r.now), bytes) }
        };
        let album = || APP.lock().as_ref().unwrap().panel.bt_album.clone();
        assert_eq!(send(&record, 256), FRAME);
        let next = record.now.command(crate::media::Transport::Next, 0).unwrap();
        APP.lock().as_mut().unwrap().command = next;
        record.album[..6].copy_from_slice("東京".as_bytes());
        assert_eq!(send(&record, 351), INVALID);
        assert_eq!(send(&record, 352), FRAME);
        assert_eq!(album(), "東京");
        assert_eq!(APP.lock().as_ref().unwrap().command, next);
        assert_eq!(send(&record, 352), 0);
        assert_eq!(APP.lock().as_ref().unwrap().command, (0, 0));
        record.now.source = 4;
        assert_eq!(send(&record, 352), INVALID);
        record.now.source = 2;
        record.now.session += 1;
        assert_eq!(send(&record, 352), STALE);
        assert_eq!(album(), "東京");
        record.now.session -= 1;
        assert_eq!(send(&record, 256), FRAME);
        assert!(album().is_empty());
        assert_eq!(send(&record, 352), FRAME);
        record.album[0] = 0xff;
        assert_eq!(send(&record, 352), FRAME);
        assert!(album().is_empty());
    }

    #[test]
    fn telemetry_layout_is_exact_384_bytes() {
        assert_eq!(size_of::<NativeTelemetry>(), 384);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, fw_main), 0);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, fw_bt), 16);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, fw_mecha), 32);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, bt_device), 48);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, bt_connected), 96);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, stock_heap_free), 128);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, mat_heap_peak), 132);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, spk_levels), 136);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, pic_vals), 140);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, bt_generation), 147);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, bt_names), 148);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, bt_local_mac), 268);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, bt_autoconn), 286);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, bt_visibility), 287);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, bt_autoanswer), 288);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, bt_hfp_state), 289);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, bt_hfp_slot), 290);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, bt_slot_caps), 291);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, smartphone_mode), 296);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, usb_mtp_mode), 297);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, proj_audio_focus), 298);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, autoeq_mic), 299);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, autoeq_measured), 300);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, autoeq_status), 301);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, parking_brake), 302);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, disc_avail), 303);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, disc_form), 304);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, disc_state), 305);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, media_repeat), 306);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, media_shuffle), 307);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, proj_phone_name), 308);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, media_folder), 344);
    }

    #[test]
    fn native_volume_telemetry_log_and_action_ffi_roundtrip() {
        let _serial = TEST_APP_LOCK.lock().unwrap();
        let _cleanup = ClearApp;
        let mut op = 99u32;
        let mut a0 = 99i32;
        let mut a1 = 99i32;

        // Before start: STATE / INVALID guards.
        assert_eq!(material_native_volume(1, 20, AVH_MUTE_CLEAR, 1), STATE);
        assert_eq!(material_native_log(100, AVH_LOG_BOOT, 1, 0, 0), STATE);
        unsafe {
            assert_eq!(
                material_native_telemetry(1, ptr::null(), 384),
                INVALID
            );
            assert_eq!(
                material_native_action_take(1, ptr::null_mut(), &mut a0, &mut a1),
                INVALID
            );
        }

        let mut home = Home::start(&[], NOW, Some(false)).unwrap();
        home.panel.factory_home = true;
        home.acquire().unwrap();
        let focus = home.focus;
        *APP.lock() = Some(alloc::boxed::Box::new(home));

        // Volume validation & HUD repaint.
        assert_eq!(material_native_volume(focus, 41, AVH_MUTE_CLEAR, 1), INVALID);
        assert_eq!(material_native_volume(focus, 20, 4, 1), INVALID);
        assert_eq!(material_native_volume(focus, 20, AVH_MUTE_CLEAR, 2), INVALID);
        assert_eq!(material_native_volume(focus + 1, 20, AVH_MUTE_CLEAR, 1), STALE);
        assert_eq!(material_native_volume(focus, 22, AVH_MUTE_CLEAR, 1), FRAME);
        assert_eq!(material_native_volume(focus, 22, AVH_MUTE_CLEAR, 1), 0);
        assert_eq!(material_native_volume(focus, 22, AVH_MUTE_MUTED, 1), FRAME);
        assert_eq!(material_native_volume(focus, 22, AVH_MUTE_MUTED, 0), FRAME);

        // Telemetry non-destructive seeding without queuing outbound actions.
        let mut tel = NativeTelemetry::default();
        tel.fw_main[..4].copy_from_slice(b"8.11");
        tel.fw_bt[..5].copy_from_slice(b"01.20");
        tel.bt_device[..5].copy_from_slice(b"Pixel");
        tel.bt_connected = 1;
        tel.bt_active_slot = 2;
        tel.bt_paired_count = 2;
        tel.bt_names[0][..6].copy_from_slice(b"iPhone");
        tel.bt_names[1][..5].copy_from_slice(b"Pixel");
        tel.wifi_state = AVH_WIFI_USB_DETECTED;
        tel.spk_levels = [-2, 1, -4, 3];
        tel.listen_pos = 3;
        tel.ta_mode = 1;
        tel.rear_out = 2;
        tel.bt_audio_en = 2;
        tel.aux_en = 1;
        tel.cam_en = 2;
        tel.pic_vals = [4, -3, 2, -1, 1];
        tel.bt_autoconn = 0;
        tel.bt_visibility = 1;
        tel.bt_autoanswer = 2;
        tel.smartphone_mode = 3;
        tel.usb_mtp_mode = 1;
        tel.autoeq_en = 2;
        unsafe {
            assert_eq!(material_native_telemetry(focus, &tel, 383), INVALID);
            assert_eq!(material_native_telemetry(focus + 1, &tel, 384), STALE);
            assert_eq!(material_native_telemetry(focus, &tel, 384), FRAME);
            assert_eq!(material_native_telemetry(focus, &tel, 384), 0);
        }
        {
            let guard = APP.lock();
            let h = guard.as_ref().unwrap();
            let s = &h.panel.settings;
            assert_eq!(s.value("gain0"), -2);
            assert_eq!(s.value("gain1"), 1);
            assert_eq!(s.value("gain2"), -4);
            assert_eq!(s.value("gain3"), 3);
            assert_eq!(s.value("seat"), 3);
            assert_eq!(s.value("time_align"), 1);
            assert_eq!(s.value("rear_output"), 1);
            assert_eq!(s.value("bt_audio"), 1);
            assert_eq!(s.value("auto_connect"), 0);
            assert_eq!(s.value("visible"), 1);
            assert_eq!(s.value("answer"), 1);
            assert_eq!(s.value("usb_mtp"), 0);
            assert_eq!(h.panel.smartphone_mode, 3);
            assert_eq!(h.panel.autoeq_en, 2);
            assert_eq!(s.value("aux"), 0);
            assert_eq!(s.value("camera_input"), 1);
            assert_eq!(s.value("black"), 4);
            assert_eq!(s.value("picture_contrast"), -3);
            assert_eq!(s.value("chroma"), 2);
            assert_eq!(s.value("hue"), -1);
            assert_eq!(s.value("temp"), 1);
            assert!(h.native_actions.is_empty());
        }

        // Busy lock guard returns BUSY without corrupting state.
        {
            let _guard = APP.lock();
            assert_eq!(material_native_volume(focus, 15, AVH_MUTE_CLEAR, 1), BUSY);
            assert_eq!(material_native_log(500, AVH_LOG_BOOT, 0, 0, 0), BUSY);
            unsafe {
                assert_eq!(material_native_telemetry(focus, &tel, 384), BUSY);
                assert_eq!(
                    material_native_action_take(focus, &mut op, &mut a0, &mut a1),
                    BUSY
                );
            }
        }

        // Action queue empty -> returns 0 and writes AVH_ACT_NONE.
        unsafe {
            assert_eq!(material_native_action_take(focus, &mut op, &mut a0, &mut a1), 0);
            assert_eq!((op, a0, a1), (AVH_ACT_NONE, 0, 0));
        }
        {
            let mut guard = APP.lock();
            let h = guard.as_mut().unwrap();
            h.queue_native_action(AVH_ACT_VOL_UP, 1, 0);
            h.queue_native_action(AVH_ACT_MUTE_TOGGLE, 0, 0);
        }
        unsafe {
            assert_eq!(material_native_action_take(focus, &mut op, &mut a0, &mut a1), 1);
            assert_eq!((op, a0, a1), (AVH_ACT_VOL_UP, 1, 0));
            assert_eq!(material_native_action_take(focus, &mut op, &mut a0, &mut a1), 1);
            assert_eq!((op, a0, a1), (AVH_ACT_MUTE_TOGGLE, 0, 0));
            assert_eq!(material_native_action_take(focus, &mut op, &mut a0, &mut a1), 0);
        }

        // Ring buffer log: 40 pushes keep latest 32; returns FRAME only when debug_log open.
        assert_eq!(material_native_log(1200, AVH_LOG_BOOT, 1, 0, 42), 0);
        {
            let mut guard = APP.lock();
            let h = guard.as_mut().unwrap();
            h.apply(Act::Show(Page::Settings), 0, 0);
            h.apply(Act::Menu(Command::Open(View::Leaf("debug_log"))), 0, 0);
        }
        for i in 0..40u32 {
            assert_eq!(
                material_native_log(2000 + i * 100, AVH_LOG_VOLUME_CMD, 1, 0, i),
                FRAME
            );
        }
        {
            let guard = APP.lock();
            let h = guard.as_ref().unwrap();
            assert_eq!(h.panel.debug_log.len(), LOG_CAP);
            assert!(h.panel.debug_log.back().unwrap().contains("val=39"));
        }
    }
}

#[test]
fn phone_audio_refreshes_live_connection_and_media_focus() {
    use crate::bridge::{AVH_PROJ_AA_MEDIA, AVH_PROJ_CP_AUDIO};
    use crate::home::{tests::native_opened, Act, Command, FRAME};
    let mut m = native_opened();
    let focus = m.focus;
    m.apply(Act::Show(Page::Settings), 0, 0);
    m.apply(Act::Menu(Command::Open(View::Leaf("formats"))), 0, 0);
    let pixels = |m: &Home| m.frame.as_ref().unwrap().p.pixels.data().to_vec();
    let idle = pixels(&m);
    for (bt_connected, proj_audio_focus) in [(1, 0), (0, AVH_PROJ_AA_MEDIA), (0, AVH_PROJ_CP_AUDIO)]
    {
        let tel = NativeTelemetry {
            bt_connected,
            proj_audio_focus,
            ..Default::default()
        };
        assert_eq!(push_telemetry(&mut m, focus, tel), Ok(FRAME));
        assert!(pixels(&m) != idle);
        assert_eq!(push_telemetry(&mut m, focus, tel), Ok(0));
        assert_eq!(
            push_telemetry(&mut m, focus, NativeTelemetry::default()),
            Ok(FRAME)
        );
        assert!(pixels(&m) == idle);
    }
}

#[test]
fn phone_reports_update_without_enabling_a_wired_session() {
    use crate::home::{
        tests::{assert_compact_frame_clean, native_opened},
        Act, Command, Mode, FRAME,
    };
    use avh_state::wireless::*;
    let mut m = native_opened();
    let f = m.focus;
    let mut home = crate::bridge::NativeTelemetry::default();
    push_telemetry(&mut m, f, home).unwrap();
    home.wifi_state = PAIR;
    assert_eq!(push_telemetry(&mut m, f, home), Ok(FRAME));
    assert_eq!(push_telemetry(&mut m, f, home), Ok(0));
    for (i, mode) in [Mode::Apple, Mode::Android].into_iter().enumerate() {
        m.apply(Act::Show(Page::Phone(mode)), 0, 0);
        let mut tel = crate::bridge::NativeTelemetry {
            wifi_configured: 3,
            wifi_platform: mode.mask(),
            ..Default::default()
        };
        for state in [
            ABSENT,
            USB,
            DRIVER,
            CALIBRATION,
            PAIR,
            AP,
            JOIN,
            LINK,
            ACTIVE,
            ENDED,
            INVALID_REPORT,
            SERVICE,
            UNKNOWN,
        ] {
            tel.wifi_state = state;
            tel.wifi_error = if state == ENDED { ERR_PHONE } else { 0 };
            assert_eq!(push_telemetry(&mut m, f, tel), Ok(FRAME));
            let frame = m.frame.as_ref().unwrap();
            assert_compact_frame_clean(frame, "phone radio status");
            let action = Act::Menu(Command::Tap(["carplay", "android"][i]));
            assert!(frame.center(action).is_none());
            assert_eq!(m.panel.wireless_report().state, state);
            assert_eq!(push_telemetry(&mut m, f, tel), Ok(0));
        }
        for id in ["diagnostics", "projection", "bluetooth"] {
            let act = Act::OpenSourceSetting(id);
            assert!(m.frame.as_ref().unwrap().center(act).is_some());
            m.apply(act, 0, 0);
            assert_eq!(m.panel.menu.current(), Some(View::Leaf(id)));
            m.apply(Act::Menu(Command::Back), 0, 0);
            assert_eq!(m.panel.page, Page::Phone(mode));
        }
    }
}
