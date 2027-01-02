//! Native bridge ABI exports matching `panel/port/avh811/bridge.h`:
//! Master Volume & HUD, Live Telemetry/Diagnostics, Ring-Buffer Debug Log,
//! and Outbound Native Hardware Action Queue.
//! Included from `panel/src/home/abi.rs` for `#[cfg(any(test, target_os = "none"))]`.
use super::{with, Home, Reply, INVALID, STATE};
use crate::{
    bridge::{format_log_entry, NativeTelemetry, AVH_ACT_NONE, AVH_MUTE_ATT, LOG_CAP},
    menu::View,
    ui::Page,
};
use core::mem::size_of;

pub(in crate::home) fn push_volume(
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
            Some(View::Leaf(
                "diagnostics" | "volume" | "wheel" | "wheel_learn"
            ))
        );
    if hud_changed || (vol_changed && (next_hud || visible_vol)) {
        if !(vol_changed && visible_vol) && home.paint_volume() {
            return Ok(crate::home::FRAME);
        }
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

    let trim = |t: &NativeTelemetry| {
        (
            crate::menu::active_sla_row(t),
            t.sla_db,
            t.front_source,
            t.aap_connected,
            t.carplay_raw,
            t.radio_subband,
            t.disc_form,
        )
    };
    if home
        .panel
        .telemetry
        .as_ref()
        .is_some_and(|old| trim(old) != trim(&snap))
    {
        home.native_actions
            .retain(|a| a.0 != crate::bridge::AVH_ACT_SLA);
        if home.panel.page == Page::Settings
            && matches!(
                home.panel.menu.current(),
                Some(View::Leaf("sources" | "other_levels"))
            )
        {
            home.cancel();
        }
    }
    if home.panel.dial_interrupted(&snap) {
        // Losing the brake or switching the selected HFP registration must
        // cancel even a held confirmation before ordinary telemetry deferral.
        home.cancel();
        home.panel.cancel_dial();
    }
    let old_call = home
        .panel
        .telemetry
        .as_ref()
        .and_then(NativeTelemetry::call_key);
    let call_changed = old_call != snap.call_key();
    let old_pair = home
        .panel
        .telemetry
        .as_ref()
        .and_then(NativeTelemetry::pair_key);
    let pair_changed = old_pair != snap.pair_key();
    if pair_changed {
        // A tap belongs to the code it was aimed at, never to the next one.
        home.cancel();
        home.panel.pair_pending = false;
        home.native_actions
            .retain(|&(op, _, _)| op != crate::bridge::AVH_ACT_BT_PAIR);
    }
    if call_changed {
        use crate::bridge::{AVH_ACT_BT_ANSWER, AVH_ACT_BT_HANGUP};
        // A held Answer must never turn into Hang up, even if the hands-free
        // device changes or another call arrives before the next dequeue.
        home.cancel();
        home.panel.call_pending = false;
        home.native_actions
            .retain(|&(op, _, _)| !matches!(op, AVH_ACT_BT_ANSWER | AVH_ACT_BT_HANGUP));
    } else if home.panel.guidance_interrupted(&snap) {
        use crate::bridge::{AVH_ACT_GUIDANCE_MUTE, AVH_ACT_GUIDANCE_STEP};
        home.cancel();
        home.native_actions
            .retain(|&(op, _, _)| !matches!(op, AVH_ACT_GUIDANCE_STEP | AVH_ACT_GUIDANCE_MUTE));
    } else if !pair_changed && (home.pressed.is_some() || home.touch.preview().is_some()) {
        if !home.panel.tuner_interrupted(&snap)
            && !home.panel.video_interrupted(&snap)
            && !home.panel.mix_interrupted(&snap)
            && !home.panel.key_memo_interrupted(&snap)
            && !home.panel.wheel_interrupted(&snap)
        {
            // Task 31 polls again after release for ordinary telemetry.
            return Ok(0);
        }
        // A held switch cannot toggle the replacement value or band.
        home.cancel();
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
    let next_disc = Some((
        snap.disc_avail != 0,
        snap.front_source == 6,
        snap.disc_active(),
    ));
    let av = |t: &NativeTelemetry| (t.av_ready(), t.front_source == 13);
    let disc_changed =
        prev_disc != next_disc || home.panel.telemetry.as_ref().map(av) != Some(av(&snap));
    let wireless_changed = home.panel.wireless_report() != snap.wireless();
    if home.panel.video_interrupted(&snap) {
        home.native_actions
            .retain(|a| a.0 != crate::bridge::AVH_ACT_SCREEN_FIT);
    }
    if home.panel.tuner_interrupted(&snap) {
        home.native_actions.retain(|a| {
            a.0 != crate::bridge::AVH_ACT_RADIO_PTY
                && !(crate::bridge::AVH_ACT_RADIO_FM_STEP..=crate::bridge::AVH_ACT_RADIO_NEWS)
                    .contains(&a.0)
        });
    }
    if home.panel.wheel_interrupted(&snap) {
        home.native_actions.retain(|a| {
            !matches!(
                a.0,
                crate::bridge::AVH_ACT_WHEEL_ASSIGN | crate::bridge::AVH_ACT_WHEEL_SETUP
            )
        });
        while matches!(home.panel.menu.current(), Some(View::WheelKey { .. } | View::WheelSetup(1..))) {
            home.panel.menu_action(crate::menu::Command::Back, 0);
        }
    }
    if home.panel.mix_interrupted(&snap) {
        home.native_actions
            .retain(|a| a.0 != crate::bridge::AVH_ACT_MIX_EFFECT);
    }
    if home.panel.key_memo_interrupted(&snap) {
        home.native_actions
            .retain(|a| a.0 != crate::bridge::AVH_ACT_KEY_MEMO);
    }
    if home.panel.telemetry.as_ref().is_some_and(|old| {
        (
            old.front_source,
            old.disc_form,
            old.disc_avail,
            old.dvd_lang,
            old.parking_brake,
        ) != (
            snap.front_source,
            snap.disc_form,
            snap.disc_avail,
            snap.dvd_lang,
            snap.parking_brake,
        )
    }) {
        use crate::bridge::{AVH_ACT_DVD_ASPECT, AVH_ACT_DVD_MENU};
        home.native_actions
            .retain(|a| !(AVH_ACT_DVD_ASPECT..=AVH_ACT_DVD_MENU).contains(&a.0));
        home.panel.clear_disc_code();
    }
    let music_before = home.panel.pcm_tuning();
    home.panel.track_pty(&snap);
    home.panel.telemetry = Some(snap);
    if music_before != home.panel.pcm_tuning() {
        home.queue_dap_sync();
    }
    if !home.panel.bt_pin_ready() {
        home.panel.cancel_bt_pin();
    }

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
        if (snap.autoeq_en == 1 || snap.autoeq_en == 2) && home.panel.autoeq_en != snap.autoeq_en {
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
        // TA uses the raw receiver mode and 2.5 cm steps directly. Do not
        // overwrite the portable profile or turn its integer cm into edits.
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
        if matches!(snap.cam_guides, 1 | 2) {
            s.set("guides", i16::from(snap.cam_guides - 1));
        }
        if matches!(snap.cam_polarity, 1 | 2) {
            s.set("polarity", i16::from(snap.cam_polarity - 1));
        }
        if let Some(i) = crate::bridge::CAMERA_FORMATS
            .iter()
            .position(|&v| v == snap.cam_signal)
        {
            s.set("signal_camera", i as i16);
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
                Some(
                    View::BluetoothPin
                        | View::Dial
                        | View::PairPhone
                        | View::HandsFree
                        | View::ForgetPhone(_)
                        | View::AutoEqReview
                        | View::UpdateReview
                        | View::ClockReview { .. }
                        | View::WheelSetup(_)
                        | View::WheelKey { .. }
                        | View::RadioScan { .. }
                ) | Some(View::Choices(
                    "front_hp" | "rear_hp" | "hp_order" | "rear_output"
                )) | Some(View::Choices("pcm_hp" | "pcm_shape" | "pcm_slope"))
                    | Some(View::Choices("duration" | "effect"))
                    | Some(View::Choices(
                        "aspect" | "subtitles" | "dub" | "dvd_menu" | "interval" | "zoom"
                    ))
                    | Some(View::Code("code_0" | "code_1" | "code_2"))
                    | Some(View::Leaf(
                        "dvd" | "languages" | "photos" | "screen" | "codes"
                    ))
                    | Some(View::Choices(
                        "fm_step" | "am_step" | "local_fm" | "local_am"
                    ))
                    | Some(View::Choices(
                        "polarity"
                            | "signal_camera"
                            | "signal_av"
                            | "signal_aux"
                            | "app_radio"
                            | "side"
                            | "keyboard_lang_id"
                            | "mute"
                    ))
                    | Some(View::Leaf(
                        "diagnostics"
                            | "stations"
                            | "radio"
                            | "rds"
                            | "interrupt"
                            | "set_clock"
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
                            | "guidance"
                            | "formats"
                            | "speakers"
                            | "timing"
                            | "stereo"
                            | "music_filters"
                            | "distances"
                            | "delayview"
                            | "speaker_output"
                            | "general"
                            | "keyboard_lang"
                            | "mix"
                            | "flash"
                            | "keys"
                            | "autoeq"
                            | "measure"
                            | "profiles"
                            | "input"
                            | "rear"
                            | "camera_view"
                            | "signal"
                            | "picture"
                            | "brightness"
                            | "source_picture"
                    ))
            ));

    if call_changed
        || pair_changed
        || visible
        || settings_changed
        || panel_changed
        || source_flags != 0
    {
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
        && home.panel.menu.current() == Some(View::Leaf("wheel"))
        && tag == crate::bridge::AVH_LOG_KEY
        && a == 5
        && b == 0
        && matches!(val, 3..=5 | 15 | 16 | 62)
    {
        home.panel.last_volume_key = Some(val as u8);
        return Ok(home.paint());
    }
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
pub extern "C" fn material_native_volume(focus: u32, vol: u8, mute_mode: u8, show_hud: u8) -> i32 {
    with(|home| push_volume(home, focus, vol, mute_mode, show_hud))
}

/// Receive one transient USB or disc page.
///
/// # Safety
/// `page` must point to an aligned readable page for the duration of this call.
#[no_mangle]
pub unsafe extern "C" fn material_native_catalog(
    focus: u32,
    page: *const crate::bridge::MediaPage,
    bytes: usize,
) -> i32 {
    if page.is_null() || !page.is_aligned() || bytes != size_of::<crate::bridge::MediaPage>() {
        return INVALID;
    }
    with(|home| {
        home.require(focus)?;
        // SAFETY: the caller owns the immutable page until return.
        Ok(home.receive_files(unsafe { page.read() }))
    })
}

/// Push live 512-byte hardware telemetry snapshot into Rust.
///
/// # Safety
/// `t` must point to a readable, aligned `NativeTelemetry` of 512 bytes.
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

/// Transfer one explicitly reviewed number outside the generic action queue.
/// Returns the positive route token, zero when idle or a negative ABI error.
///
/// # Safety
/// `out` must be writable for 33 bytes and disjoint from the Material arena.
#[no_mangle]
pub unsafe extern "C" fn material_native_dial_take(focus: u32, out: *mut u8, len: usize) -> i32 {
    if out.is_null() || len != 33 {
        return INVALID;
    }
    with(|home| {
        home.require(focus)?;
        let token = home.panel.take_dial(|digits| {
            // SAFETY: the ABI requires a distinct 33-byte output.
            unsafe {
                core::ptr::copy_nonoverlapping(digits.as_ptr(), out, 32);
                out.add(32).write(0);
            }
        });
        Ok(token as i32)
    })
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
        // A PIN never enters the VecDeque or a diagnostic action tuple.
        // Copy once to the controller stack while this focus still owns it.
        home.require(focus)?;
        if home.panel.take_bt_pin(|bytes| {
            // SAFETY: the ABI requires two writable i32 outputs and one u32.
            unsafe {
                core::ptr::copy_nonoverlapping(bytes.as_ptr(), arg0_out.cast::<u8>(), 4);
                core::ptr::copy_nonoverlapping(bytes.as_ptr().add(4), arg1_out.cast::<u8>(), 4);
                op_out.write(crate::bridge::AVH_ACT_BT_PIN_SET);
            }
        }) {
            home.readback_due = true;
            return Ok(1);
        }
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
#[path = "native_inputs_tests.rs"]
mod native_inputs_tests;

#[cfg(test)]
#[path = "native_radio_settings_tests.rs"]
mod native_radio_settings_tests;

#[cfg(test)]
#[path = "native_video_tests.rs"]
mod native_video_tests;

#[cfg(test)]
#[path = "native_pairing_tests.rs"]
mod native_pairing_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        bridge::{
            AVH_ACT_MUTE_TOGGLE, AVH_ACT_VOL_UP, AVH_LOG_BOOT, AVH_LOG_VOLUME_CMD, AVH_MUTE_CLEAR,
            AVH_MUTE_MUTED, AVH_WIFI_USB_DETECTED,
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

    fn hfp_report(phase: u8, token: u32) -> NativeTelemetry {
        let mut t = NativeTelemetry {
            bt_hfp_state: phase,
            bt_hfp_slot: 2,
            bt_call_token: token,
            front_source: 7,
            top_window: 43,
            cam_mode: 0,
            ..Default::default()
        };
        t.bt_names[1][..5].copy_from_slice(b"Pixel");
        t
    }

    #[test]
    fn hfp_controls_are_modal_explicit_and_wait_for_readback() {
        use crate::bridge::{AVH_ACT_BT_ANSWER, AVH_ACT_BT_HANGUP};
        use crate::home::tests::{assert_compact_frame_clean, native_opened};
        use crate::home::Input;

        let mut m = native_opened();
        let f = m.focus;
        m.input(f, Input::Eq, 1).unwrap();
        let idle = hfp_report(1, 0);
        push_telemetry(&mut m, f, idle).unwrap();
        let before = m.frame.as_ref().unwrap().hits.clone();
        let mut ms = 100;
        for (phase, x, op) in [
            (2, 664, AVH_ACT_BT_ANSWER),
            (3, 420, AVH_ACT_BT_HANGUP),
            (4, 420, AVH_ACT_BT_HANGUP),
            (2, 176, AVH_ACT_BT_HANGUP),
        ] {
            let token = 0x8000_0000 + ms;
            let report = hfp_report(phase, token);
            assert_eq!(push_telemetry(&mut m, f, report), Ok(FRAME));
            let frame = m.frame.as_ref().unwrap();
            assert_compact_frame_clean(frame, "hands-free call");
            assert_eq!(frame.hits.len(), if phase == 2 { 2 } else { 1 });
            assert_eq!(frame.center(Act::BtAnswer(token)).is_some(), phase == 2);
            if phase != 2 {
                assert_eq!(frame.pick(664, 364), None);
                m.apply(Act::BtAnswer(token), 0, 0);
            }
            m.apply(Act::BtHangUp(token - 1), 0, 0);
            m.input(f, Input::Home, ms).unwrap();
            assert_eq!(m.panel.page, Page::Eq);
            m.input(f, Input::Down(x, 364), ms + 10).unwrap();
            assert_eq!(take_action(&mut m, f), Ok(None));
            m.input(f, Input::Up(x, 364), ms + 40).unwrap();
            assert_eq!(
                take_action(&mut m, f),
                Ok(Some((op, phase.into(), token as i32)))
            );
            assert_eq!(m.panel.telemetry, Some(report));
            assert!(m.frame.as_ref().unwrap().hits.is_empty());
            m.apply(Act::BtHangUp(token), 0, 0);
            assert_eq!(take_action(&mut m, f), Ok(None));
            ms += 200;
        }
        assert_eq!(push_telemetry(&mut m, f, idle), Ok(FRAME));
        assert_eq!(m.frame.as_ref().unwrap().hits, before);
    }

    #[test]
    fn pairing_question_is_modal_one_shot_and_bound_to_its_code() {
        use crate::bridge::AVH_ACT_BT_PAIR;
        use crate::home::tests::{assert_compact_frame_clean, native_opened};
        use crate::home::Input;

        let mut m = native_opened();
        let f = m.focus;
        m.input(f, Input::Eq, 1).unwrap();
        let idle = hfp_report(1, 0);
        push_telemetry(&mut m, f, idle).unwrap();
        let before = m.frame.as_ref().unwrap().hits.clone();
        let ask = |serial: u32, phase: u32, code| NativeTelemetry {
            pair_ticket: serial << 8 | phase,
            pair_code: code,
            ..idle
        };
        for blocked in [
            ask(0, 1, 5),
            ask(1, 0, 5),
            ask(1, 5, 5),
            NativeTelemetry {
                cam_mode: 1,
                ..ask(1, 1, 5)
            },
            NativeTelemetry {
                top_window: 16,
                ..ask(1, 1, 5)
            },
            NativeTelemetry {
                pair_ticket: 0x101,
                ..hfp_report(2, 7)
            },
        ] {
            assert!(blocked.pair_key().is_none());
        }
        let mut ms = 100;
        for (serial, code, x, choice) in [
            (1, 12_345, 664, 1),
            (2, 999_999, 176, 2),
            (3, u32::MAX, 664, 1),
        ] {
            let ticket = serial << 8 | 1;
            assert_eq!(push_telemetry(&mut m, f, ask(serial, 1, code)), Ok(FRAME));
            let frame = m.frame.as_ref().unwrap();
            assert_compact_frame_clean(frame, "pairing question");
            assert_eq!(frame.hits.len(), 2);
            m.input(f, Input::Home, ms).unwrap();
            assert_eq!(m.panel.page, Page::Eq);
            m.apply(Act::BtPair(ticket + 256, true), 0, 0);
            m.input(f, Input::Down(x, 378), ms + 10).unwrap();
            assert_eq!(take_action(&mut m, f), Ok(None));
            m.input(f, Input::Up(x, 378), ms + 40).unwrap();
            assert_eq!(
                take_action(&mut m, f),
                Ok(Some((AVH_ACT_BT_PAIR, choice, ticket as i32)))
            );
            assert!(m.frame.as_ref().unwrap().hits.is_empty());
            m.apply(Act::BtPair(ticket, true), 0, 0);
            assert_eq!(take_action(&mut m, f), Ok(None));
            ms += 200;
        }
        // A new code revokes both a held tap and one not yet sent.
        push_telemetry(&mut m, f, ask(4, 1, 1)).unwrap();
        m.input(f, Input::Down(664, 378), ms).unwrap();
        push_telemetry(&mut m, f, ask(5, 1, 2)).unwrap();
        assert!(m.pressed.is_none());
        m.apply(Act::BtPair(5 << 8 | 1, true), 0, 0);
        push_telemetry(&mut m, f, ask(6, 1, 3)).unwrap();
        assert_eq!(take_action(&mut m, f), Ok(None));
        for phase in 2..=4 {
            push_telemetry(&mut m, f, ask(6 + phase, phase, 0)).unwrap();
            let frame = m.frame.as_ref().unwrap();
            assert_compact_frame_clean(frame, "pairing result");
            assert!(frame.hits.is_empty());
        }
        assert_eq!(push_telemetry(&mut m, f, idle), Ok(FRAME));
        assert_eq!(m.frame.as_ref().unwrap().hits, before);
    }

    #[test]
    fn hfp_priority_and_phone_changes_revoke_held_and_queued_taps() {
        use crate::home::{tests::native_opened, Input};
        let mut m = native_opened();
        let f = m.focus;
        let ring = hfp_report(2, 7);
        for blocked in [
            hfp_report(2, 0),
            hfp_report(5, 7),
            hfp_report(6, 7),
            hfp_report(7, 7),
            NativeTelemetry {
                bt_hfp_slot: 0,
                ..ring
            },
            NativeTelemetry {
                bt_hfp_slot: 6,
                ..ring
            },
            NativeTelemetry {
                cam_mode: 1,
                ..ring
            },
            NativeTelemetry {
                top_window: 16,
                ..ring
            },
            NativeTelemetry {
                ext_mode: 3,
                ..ring
            },
            NativeTelemetry {
                carplay_raw: 1,
                ..ring
            },
            NativeTelemetry {
                aap_connected: 1,
                ..ring
            },
            NativeTelemetry {
                proj_audio_focus: crate::bridge::AVH_PROJ_AA_CALL,
                ..ring
            },
        ] {
            assert!(blocked.call_key().is_none());
        }
        push_telemetry(&mut m, f, ring).unwrap();
        m.input(f, Input::Down(664, 364), 20).unwrap();
        let next = NativeTelemetry {
            bt_hfp_slot: 3,
            bt_call_token: 8,
            ..ring
        };
        assert_eq!(push_telemetry(&mut m, f, next), Ok(FRAME));
        assert!(m.pressed.is_none());
        m.apply(Act::BtAnswer(7), 0, 0);
        assert_eq!(take_action(&mut m, f), Ok(None));
        m.apply(Act::BtAnswer(8), 0, 0);
        assert!(m.panel.call_pending);
        push_telemetry(&mut m, f, hfp_report(3, 9)).unwrap();
        assert_eq!(take_action(&mut m, f), Ok(None));
        m.apply(Act::BtHangUp(9), 0, 0);
        m.release(f).unwrap();
        assert!(!m.panel.call_pending);
        assert!(m.native_actions.is_empty());
        assert!(m.panel.telemetry.is_none());
    }

    struct ClearApp;
    impl Drop for ClearApp {
        fn drop(&mut self) {
            *APP.lock() = None;
        }
    }

    #[test]
    fn autoeq_requires_a_live_review_and_never_infers_a_stored_result() {
        use crate::bridge::AVH_ACT_AUTOEQ_MEASURE;
        use crate::home::tests::{assert_compact_frame_clean, native_opened};

        let mut m = native_opened();
        let f = m.focus;
        let review = Act::Menu(Command::Tap("run_measure"));
        let load = Act::Menu(Command::Tap("autoeq_load"));
        let ready = NativeTelemetry {
            front_source: 1,
            parking_brake: 2,
            autoeq_mic: 2,
            autoeq_status: 1,
            autoeq_measured: 1,
            autoeq_en: 1,
            ..Default::default()
        };
        m.apply(Act::Show(Page::Settings), 0, 0);
        m.apply(Act::Menu(Command::Open(View::Leaf("measure"))), 0, 0);
        push_telemetry(&mut m, f, ready).unwrap();
        m.apply(Act::AutoEqMeasure, 0, 0);
        m.apply(review, 0, 0);
        m.apply(Act::Menu(Command::Back), 0, 0);
        assert_eq!(m.panel.menu.current(), Some(View::Leaf("measure")));
        assert_eq!(take_action(&mut m, f), Ok(None));

        m.panel.settings.set("measure_seat", 1);
        m.apply(review, 0, 0);
        for (brake, mic, ext, status) in [
            (1, 2, 0, 1),
            (2, 1, 0, 1),
            (2, 2, 1, 1),
            (2, 2, 0, 0),
            (2, 2, 0, 2),
            (2, 2, 0, 3),
            (2, 2, 0, 4),
            (2, 2, 0, 8),
        ] {
            let tel = NativeTelemetry {
                parking_brake: brake,
                autoeq_mic: mic,
                ext_mode: ext,
                autoeq_status: status,
                autoeq_measured: 2,
                ..ready
            };
            assert_eq!(push_telemetry(&mut m, f, tel), Ok(FRAME));
            let frame = m.frame.as_ref().unwrap();
            assert_compact_frame_clean(frame, "autoeq-blocked");
            assert!(frame.center(Act::AutoEqMeasure).is_none());
            m.apply(Act::AutoEqMeasure, 0, 0);
            if status != 1 {
                m.apply(load, 0, 0);
                m.apply(Act::AutoEqToggle, 0, 0);
            }
            assert_eq!(take_action(&mut m, f), Ok(None));
        }
        for status in [5, 6, 7] {
            let tel = NativeTelemetry {
                autoeq_status: status,
                ..ready
            };
            assert_eq!(push_telemetry(&mut m, f, tel), Ok(FRAME));
            assert!(m
                .frame
                .as_ref()
                .unwrap()
                .center(Act::AutoEqMeasure)
                .is_some());
            m.apply(load, 0, 0);
            m.apply(Act::AutoEqToggle, 0, 0);
            assert_eq!(take_action(&mut m, f), Ok(None));
        }
        m.apply(Act::AutoEqMeasure, 0, 0);
        m.apply(Act::AutoEqMeasure, 0, 0);
        assert_eq!(
            take_action(&mut m, f),
            Ok(Some((AVH_ACT_AUTOEQ_MEASURE, 0, 0)))
        );
        assert_eq!(take_action(&mut m, f), Ok(None));
        m.apply(review, 0, 0);
        m.release(f).unwrap();
        m.acquire().unwrap();
        assert_eq!(m.panel.menu.current(), Some(View::Leaf("measure")));
        assert!(m.frame.as_ref().unwrap().center(review).is_none());
    }

    #[test]
    fn native_music_delay_and_crossover_respect_receiver_readback() {
        use crate::bridge::AVH_ACT_DAP_SYNC;
        use crate::home::tests::{assert_compact_frame_clean, native_opened};
        let mut m = native_opened();
        let f = m.focus;
        m.apply(Act::Show(Page::Settings), 0, 0);
        m.apply(Act::Menu(Command::Open(View::Leaf("music_filters"))), 0, 0);
        let tel = NativeTelemetry {
            speaker_mode: 1,
            ta_mode: 1,
            rear_out: 1,
            autoeq_status: 1,
            autoeq_en: 1,
            ta_mask: 0x60,
            ..Default::default()
        };
        let left = Act::Menu(Command::Delta("pcm_left", 1));
        for (ta_mask, speaker_mode, autoeq_en, autoeq_status) in [
            (0, 1, 1, 1),
            (0x60, 2, 1, 1),
            (0x60, 1, 2, 1),
            (0x60, 1, 1, 2),
        ] {
            push_telemetry(
                &mut m,
                f,
                NativeTelemetry {
                    ta_mask,
                    speaker_mode,
                    autoeq_en,
                    autoeq_status,
                    ..tel
                },
            )
            .unwrap();
            m.apply(left, 0, 0);
            assert_eq!(take_action(&mut m, f), Ok(None));
            assert!(m.frame.as_ref().unwrap().center(left).is_none());
        }
        push_telemetry(&mut m, f, tel).unwrap();
        assert_compact_frame_clean(m.frame.as_ref().unwrap(), "music-filters");
        assert!(m.frame.as_ref().unwrap().center(left).is_some());
        for (key, value) in [("pcm_hp", 7), ("pcm_shape", 1), ("pcm_slope", 1)] {
            m.apply(Act::Menu(Command::Tap(key)), 0, 0);
            m.apply(Act::Menu(Command::Choose(key, value)), 0, 0);
        }
        m.apply(left, 0, 0);
        m.apply(Act::Menu(Command::Delta("pcm_right", 1)), 0, 0);
        let hp = (7 << 15) | (3 << 19);
        let width_delay = 100 | (1 << 8) | (1 << 16);
        let sync = |a, b| Ok(Some((AVH_ACT_DAP_SYNC, a, b)));
        assert_eq!(take_action(&mut m, f), sync(hp, width_delay));
        assert_eq!(take_action(&mut m, f), Ok(None));
        // Onboard TA enabled, then onboard HP enabled, then both disabled.
        push_telemetry(&mut m, f, NativeTelemetry { ta_mode: 2, ..tel }).unwrap();
        assert_eq!(take_action(&mut m, f), sync(hp, 100));
        push_telemetry(
            &mut m,
            f,
            NativeTelemetry {
                ta_mask: 0x40,
                ..tel
            },
        )
        .unwrap();
        assert_eq!(take_action(&mut m, f), sync(0, width_delay));
        push_telemetry(&mut m, f, tel).unwrap();
        assert_eq!(take_action(&mut m, f), sync(hp, width_delay));
        m.apply(Act::Menu(Command::Tap("pcm_reset")), 0, 0);
        assert_eq!(take_action(&mut m, f), sync(0, 100));
        assert_eq!(take_action(&mut m, f), Ok(None));
    }

    #[test]
    fn receiver_clock_needs_a_parked_review_and_rereads_the_actual_time() {
        use crate::bridge::{NativeTelemetry, AVH_ACT_SET_CLOCK};
        use crate::home::tests::{assert_compact_frame_clean, hit, native_opened};
        const NOW: u32 = 29_974_208;
        let mut m = native_opened();
        let f = m.focus;
        let tel = NativeTelemetry {
            top_window: 43,
            front_source: 1,
            cam_mode: 0,
            parking_brake: 2,
            autoeq_status: 1,
            ..Default::default()
        };
        let open = Act::Menu(Command::Tap("apply_clock"));
        let accept = Act::Menu(Command::Confirm("apply_clock"));
        let increment = Act::Menu(Command::Delta("time_hour", 1));
        push_telemetry(&mut m, f, tel).unwrap();
        m.apply(Act::Show(Page::Settings), 0, 0);
        m.apply(Act::Menu(Command::Open(View::Leaf("set_clock"))), 0, 0);
        assert!(m.frame.as_ref().unwrap().center(open).is_none());
        assert_eq!(m.clock(NOW, None), Ok(FRAME));
        assert!(m.frame.as_ref().unwrap().center(open).is_none());
        hit(&mut m, increment, 10);
        assert_eq!(m.setting(m.revision, "time_hour"), Ok(11));
        assert_eq!(
            avh_state::clock::Date::on_receiver(NOW, || m.panel.review_clock()),
            Some(Ok((NOW, NOW + 60)))
        );
        assert_compact_frame_clean(m.frame.as_ref().unwrap(), "clock-adjust");
        m.apply(accept, 0, 0);
        hit(&mut m, open, 50);
        assert_compact_frame_clean(m.frame.as_ref().unwrap(), "clock-review");
        m.apply(accept, 0, 0);
        assert_eq!(take_action(&mut m, f), Ok(None));
        push_telemetry(
            &mut m,
            f,
            NativeTelemetry {
                parking_brake: 1,
                ..tel
            },
        )
        .unwrap();
        assert!(m.frame.as_ref().unwrap().center(accept).is_none());
        m.apply_at(accept, 0, 0, Some(70));
        push_telemetry(&mut m, f, tel).unwrap();
        // The minute rolled over since opening the review.
        assert_eq!(m.clock(NOW + 1, None), Ok(FRAME));
        assert!(m.frame.as_ref().unwrap().center(accept).is_none());
        m.apply_at(accept, 0, 0, Some(90));
        assert_eq!(take_action(&mut m, f), Ok(None));
        hit(&mut m, Act::Menu(Command::Back), 120);
        hit(&mut m, open, 160);
        hit(&mut m, accept, 200);
        let target = NOW + 61;
        assert_eq!(
            take_action(&mut m, f),
            Ok(Some((AVH_ACT_SET_CLOCK, target as i32, NOW as i32 + 1)))
        );
        assert_eq!(m.panel.menu.current(), Some(View::Leaf("set_clock")));
        assert!(m.frame.as_ref().unwrap().center(open).is_none());
        assert_eq!(m.local, NOW + 1);
        m.clock(target, None).unwrap();
        assert_eq!(
            m.setting(m.revision, "time_hour"),
            Ok(((target / 60) % 24) as i16)
        );
        assert_eq!(take_action(&mut m, f), Ok(None));
    }

    #[test]
    fn time_alignment_waits_for_the_receiver_and_never_replays_profile_distances() {
        use crate::bridge::{AVH_ACT_TA_SET, AVH_ACT_TA_STEP};
        use crate::home::tests::{assert_compact_frame_clean, native_opened};
        use crate::home::Input;
        let mut m = native_opened();
        let f = m.focus;
        m.apply(Act::Show(Page::Settings), 0, 0);
        m.apply(Act::Menu(Command::Open(View::Leaf("timing"))), 0, 0);
        let mut tel = NativeTelemetry {
            speaker_mode: 1,
            listen_pos: 1,
            ta_mode: 1,
            rear_out: 1,
            autoeq_status: 1,
            ta_mask: 0x9f,
            ta_steps: [41, 42, 45, 44, 50],
            ..Default::default()
        };
        let tap = |m: &mut Home, cmd, ms| {
            let frame = m.frame.as_ref().unwrap();
            assert_compact_frame_clean(frame, "time-alignment");
            let (x, y) = frame.center(Act::Menu(cmd)).unwrap();
            m.input(f, Input::Down(x as u16, y as u16), ms).unwrap();
            m.input(f, Input::Up(x as u16, y as u16), ms + 30).unwrap();
        };
        push_telemetry(&mut m, f, tel).unwrap();
        assert_eq!(take_action(&mut m, f), Ok(None));
        tap(&mut m, Command::Tap("time_align"), 10);
        assert_eq!(
            take_action(&mut m, f),
            Ok(Some((AVH_ACT_TA_SET, 2, 0x010101)))
        );
        assert_eq!(m.panel.telemetry.unwrap().ta_mode, 1);
        tel.ta_mode = 2;
        push_telemetry(&mut m, f, tel).unwrap();
        tap(&mut m, Command::Tap("distances"), 100);
        let before = m.panel.settings.value("dist0");
        tap(&mut m, Command::Delta("dist0", 1), 200);
        assert_eq!(
            take_action(&mut m, f),
            Ok(Some((AVH_ACT_TA_STEP, 1, 0x010129)))
        );
        m.apply(Act::Menu(Command::Delta("dist0", 1)), 0, 0);
        m.apply(Act::Menu(Command::Slide("dist0")), 672, 0);
        assert_eq!(take_action(&mut m, f), Ok(None));
        assert_eq!(m.panel.telemetry.unwrap().ta_steps[0], 41);
        assert_eq!(m.panel.settings.value("dist0"), before);
        tel.ta_steps[0] = 42;
        assert_eq!(push_telemetry(&mut m, f, tel), Ok(FRAME));
        tap(&mut m, Command::Delta("dist0", -1), 300);
        assert_eq!(
            take_action(&mut m, f),
            Ok(Some((AVH_ACT_TA_STEP, 0, 0x01012a)))
        );
        m.release(f).unwrap();
        m.acquire().unwrap();
        assert!(m.panel.telemetry.is_none());
        assert_eq!(m.panel.menu.current(), Some(View::Leaf("distances")));
        assert!(m.panel.ta_request(Command::Delta("dist0", -1)).is_none());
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
        let radio = NativeTelemetry {
            front_source: 2,
            ..Default::default()
        };
        push_telemetry(&mut m, f, radio).unwrap();
        assert_eq!(m.panel.settings.mixer.active_source(), 3);
        assert_ne!(m.apply(Act::Source(4), 0, 0) & SOURCE, 0);
        assert_eq!(m.panel.page, Page::Player);
        let usb = m.session;
        push_telemetry(&mut m, f, radio).unwrap();
        assert_eq!(m.panel.settings.mixer.active_source(), 4);
        assert_eq!(
            m.apply(Act::Show(Page::Home), 0, 0) & (SOURCE | QUERY),
            QUERY
        );
        assert_eq!(m.panel.settings.mixer.active_source(), 3);
        assert_ne!(m.session, usb);
        assert_ne!(m.session, 0);
        assert_eq!(take_action(&mut m, f), Ok(None));
    }

    #[test]
    fn android_music_and_usb_trim_recheck_the_active_source_on_release() {
        use crate::bridge::{
            AVH_ACT_SLA, AVH_PROJ_AA_CALL, AVH_PROJ_AA_MEDIA, AVH_PROJ_AA_NAV, AVH_PROJ_AA_VIDEO,
        };
        use crate::home::{
            tests::{hit, native_opened},
            Input,
        };
        let mut m = native_opened();
        let f = m.focus;
        let mut t = NativeTelemetry {
            front_source: 16,
            carplay_raw: 3,
            aap_connected: 1,
            aap_allowed: 1,
            proj_audio_focus: AVH_PROJ_AA_MEDIA,
            top_window: 43,
            cam_mode: 0,
            parking_brake: 2,
            autoeq_status: 1,
            sla_db: -2,
            ..Default::default()
        };
        push_telemetry(&mut m, f, t).unwrap();
        m.apply(Act::Show(Page::Settings), 0, 0);
        m.apply(Act::Menu(Command::Open(View::Leaf("sources"))), 0, 0);
        let up = Act::Menu(Command::Delta("src1", 1));
        let usb = Act::Menu(Command::Delta("src4", 1));
        assert!(m.frame.as_ref().unwrap().center(usb).is_none());
        hit(&mut m, up, 100);
        let stamp = i32::from_le_bytes([16, 24, 3, 0xfe]);
        assert_eq!(take_action(&mut m, f), Ok(Some((AVH_ACT_SLA, -1, stamp))));
        assert_eq!(m.panel.settings.value("src1"), -2);
        hit(&mut m, up, 200);
        assert_eq!(take_action(&mut m, f), Ok(Some((AVH_ACT_SLA, -1, stamp))));
        t.sla_db = -1;
        push_telemetry(&mut m, f, t).unwrap();
        for (i, interrupted) in [
            NativeTelemetry {
                aap_connected: 0,
                proj_audio_focus: 0,
                ..t
            },
            NativeTelemetry {
                carplay_raw: 1,
                ..t
            },
            NativeTelemetry {
                aap_allowed: 0,
                ..t
            },
            NativeTelemetry {
                front_source: 22,
                ..t
            },
            NativeTelemetry {
                proj_audio_focus: 0,
                ..t
            },
            NativeTelemetry {
                proj_audio_focus: AVH_PROJ_AA_MEDIA | AVH_PROJ_AA_CALL,
                ..t
            },
            NativeTelemetry {
                proj_audio_focus: AVH_PROJ_AA_MEDIA | AVH_PROJ_AA_NAV,
                ..t
            },
            NativeTelemetry {
                proj_audio_focus: AVH_PROJ_AA_MEDIA | AVH_PROJ_AA_VIDEO,
                ..t
            },
            NativeTelemetry {
                parking_brake: 1,
                ..t
            },
            NativeTelemetry {
                autoeq_status: 3,
                ..t
            },
            NativeTelemetry { sla_db: 127, ..t },
        ]
        .into_iter()
        .enumerate()
        {
            let now = 300 + i as u32 * 200;
            let (x, y) = m.frame.as_ref().unwrap().center(up).unwrap();
            m.input(f, Input::Down(x as u16, y as u16), now).unwrap();
            push_telemetry(&mut m, f, interrupted).unwrap();
            assert!(m.frame.as_ref().unwrap().center(up).is_none(), "row {i}");
            push_telemetry(&mut m, f, t).unwrap();
            assert_eq!(
                m.input(f, Input::Up(x as u16, y as u16), now + 60),
                Err(STATE),
                "stale release {i}"
            );
            assert_eq!(take_action(&mut m, f), Ok(None), "row {i}");
        }
        hit(&mut m, up, 3000);
        t.aap_connected = 0;
        t.proj_audio_focus = 0;
        push_telemetry(&mut m, f, t).unwrap();
        assert_eq!(take_action(&mut m, f), Ok(None));
        hit(&mut m, usb, 3300);
        assert_eq!(take_action(&mut m, f), Ok(Some((AVH_ACT_SLA, 0, 16))));
        assert_eq!(m.panel.settings.value("src4"), -1);
        t.sla_db = 0;
        push_telemetry(&mut m, f, t).unwrap();
        assert_eq!(m.panel.settings.value("src4"), 0);
    }

    #[test]
    fn am_level_requests_bind_the_displayed_band_subband_and_signed_level() {
        use crate::home::tests::native_opened;
        let mut m = native_opened();
        let f = m.focus;
        let mut tel = NativeTelemetry {
            front_source: 2,
            radio_family: 2,
            radio_subband: 1,
            sla_db: -2,
            top_window: 43,
            parking_brake: 2,
            autoeq_status: 1,
            cam_mode: 0,
            ..Default::default()
        };
        push_telemetry(&mut m, f, tel).unwrap();
        assert_eq!(m.panel.settings.value("src_am"), -2);
        let edit = Act::Menu(Command::Delta("src_am", 1));
        m.apply(edit, 0, 0);
        let stamp = i32::from_le_bytes([2, 2, 1, 0xfe]);
        assert_eq!(
            take_action(&mut m, f),
            Ok(Some((crate::bridge::AVH_ACT_SLA, -1, stamp)))
        );
        tel.sla_db = -1;
        push_telemetry(&mut m, f, tel).unwrap();
        for (family, sub, brake) in [(1, 1, 2), (2, 3, 2), (2, 0, 1)] {
            tel.radio_family = family;
            tel.radio_subband = sub;
            tel.parking_brake = brake;
            push_telemetry(&mut m, f, tel).unwrap();
            m.apply(edit, 0, 0);
            assert_eq!(m.panel.settings.value("src_am"), -1);
            assert_eq!(take_action(&mut m, f), Ok(None));
        }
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
        assert_eq!(
            take_action(&mut m, f),
            Ok(Some((crate::bridge::AVH_ACT_SLA, -1, 22)))
        );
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
        let next = record
            .now
            .command(crate::media::Transport::Next, 0)
            .unwrap();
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
    fn telemetry_layout_is_exact_500_bytes() {
        assert_eq!(size_of::<NativeTelemetry>(), 512);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, screen_fit), 496);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, pair_ticket), 500);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, pair_code), 504);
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
        assert_eq!(
            core::mem::offset_of!(NativeTelemetry, proj_audio_focus),
            298
        );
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
        assert_eq!(core::mem::offset_of!(NativeTelemetry, bt_call_token), 384);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, bt_pin_ready), 388);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, ta_steps), 389);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, ta_mask), 394);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, cam_guides), 395);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, cam_mode), 396);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, cam_allowed), 397);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, cam_polarity), 398);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, cam_signal), 399);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, phone_volume), 400);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, av_input), 404);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, beep), 405);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, bt_ring), 406);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, av_signal), 407);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, aux_signal), 408);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, app_radio), 409);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, auto_mix), 410);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, demo), 411);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, driver_side), 412);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, aa_launch), 413);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, mute_level), 414);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, keyboard_lang), 415);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, radio_settings), 416);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, radio_family), 426);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, radio_subband), 427);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, mix_duration), 428);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, mix_display), 429);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, mix_cut), 430);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, mix_style), 431);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, mix_flash), 432);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, key_mode), 433);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, key_tone), 434);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, key_level), 435);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, guidance), 436);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, dvd_lang), 440);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, dvd_aspect), 446);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, photo_interval), 449);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, mix_effects), 450);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, radio_pty_mode), 452);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, radio_pty_group), 453);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, mix_needs_cut), 454);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, wheel_mode), 455);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, wheel_keys), 456);
        assert_eq!(core::mem::offset_of!(NativeTelemetry, screen_fit), 496);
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
            assert_eq!(material_native_telemetry(1, ptr::null(), 512), INVALID);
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
        assert_eq!(
            material_native_volume(focus, 41, AVH_MUTE_CLEAR, 1),
            INVALID
        );
        assert_eq!(material_native_volume(focus, 20, 4, 1), INVALID);
        assert_eq!(
            material_native_volume(focus, 20, AVH_MUTE_CLEAR, 2),
            INVALID
        );
        assert_eq!(
            material_native_volume(focus + 1, 20, AVH_MUTE_CLEAR, 1),
            STALE
        );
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
            assert_eq!(material_native_telemetry(focus, &tel, 384), INVALID);
            assert_eq!(material_native_telemetry(focus, &tel, 404), INVALID);
            assert_eq!(material_native_telemetry(focus, &tel, 412), INVALID);
            assert_eq!(material_native_telemetry(focus, &tel, 400), INVALID);
            assert_eq!(material_native_telemetry(focus, &tel, 428), INVALID);
            assert_eq!(material_native_telemetry(focus, &tel, 416), INVALID);
            assert_eq!(material_native_telemetry(focus + 1, &tel, 512), STALE);
            assert_eq!(material_native_telemetry(focus, &tel, 512), FRAME);
            assert_eq!(material_native_telemetry(focus, &tel, 512), 0);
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
            assert_eq!(s.value("time_align"), 0);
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
                assert_eq!(material_native_telemetry(focus, &tel, 512), BUSY);
                assert_eq!(
                    material_native_action_take(focus, &mut op, &mut a0, &mut a1),
                    BUSY
                );
            }
        }

        // Action queue empty -> returns 0 and writes AVH_ACT_NONE.
        unsafe {
            assert_eq!(
                material_native_action_take(focus, &mut op, &mut a0, &mut a1),
                0
            );
            assert_eq!((op, a0, a1), (AVH_ACT_NONE, 0, 0));
        }
        {
            let mut guard = APP.lock();
            let h = guard.as_mut().unwrap();
            h.queue_native_action(AVH_ACT_VOL_UP, 1, 0);
            h.queue_native_action(AVH_ACT_MUTE_TOGGLE, 0, 0);
        }
        unsafe {
            assert_eq!(
                material_native_action_take(focus, &mut op, &mut a0, &mut a1),
                1
            );
            assert_eq!((op, a0, a1), (AVH_ACT_VOL_UP, 1, 0));
            assert_eq!(
                material_native_action_take(focus, &mut op, &mut a0, &mut a1),
                1
            );
            assert_eq!((op, a0, a1), (AVH_ACT_MUTE_TOGGLE, 0, 0));
            assert_eq!(
                material_native_action_take(focus, &mut op, &mut a0, &mut a1),
                0
            );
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

#[cfg(test)]
#[test]
fn confirmed_phone_volume_is_separate_from_car_volume_and_guarded_on_change() {
    use crate::bridge::{NativeTelemetry, AVH_ACT_PHONE_VOLUME};
    use crate::home::tests::{hit, native_opened};
    use crate::ui::Act;
    let mut m = native_opened();
    let f = m.focus;
    hit(&mut m, Act::Source(2), 10);
    let mut t = NativeTelemetry {
        front_source: 22,
        bt_generation: 7,
        bt_active_slot: 1,
        bt_connected: 1,
        master_vol: 4,
        ..Default::default()
    };
    push_telemetry(&mut m, f, t).unwrap();
    let key = 0x8abc_de41;
    let step = Act::PhoneVolume(1, key);
    assert!(m.frame.as_ref().unwrap().center(step).is_none());
    t.phone_volume = key;
    push_telemetry(&mut m, f, t).unwrap();
    assert_eq!(m.frame.as_ref().unwrap().center(step), Some((434, 39)));
    hit(&mut m, step, 90);
    hit(&mut m, step, 140);
    assert_eq!(
        m.native_actions.pop_front(),
        Some((AVH_ACT_PHONE_VOLUME, 1, key as i32))
    );
    assert!(m.native_actions.is_empty());
    assert_eq!(m.panel.master_vol, Some(4));
    t.phone_volume = 0x123480;
    push_telemetry(&mut m, f, t).unwrap();
    assert!(m
        .frame
        .as_ref()
        .unwrap()
        .center(Act::PhoneVolume(1, t.phone_volume))
        .is_none());
    m.apply(step, 0, 0);
    assert!(m.native_actions.is_empty());
    hit(&mut m, Act::PhoneVolume(-1, t.phone_volume), 220);
    assert_eq!(
        m.native_actions.pop_front(),
        Some((AVH_ACT_PHONE_VOLUME, -1, 0x123480))
    );
    t.bt_connected = 0;
    push_telemetry(&mut m, f, t).unwrap();
    assert!(m
        .frame
        .as_ref()
        .unwrap()
        .center(Act::PhoneVolume(-1, t.phone_volume))
        .is_none());
}

#[cfg(test)]
#[test]
fn guidance_requests_use_one_observed_channel_and_cancel_on_route_change() {
    use crate::bridge::{AVH_ACT_GUIDANCE_MUTE, AVH_ACT_GUIDANCE_STEP};
    use crate::home::tests::{hit, native_opened};
    use crate::home::Input;
    use crate::menu::Command;
    use crate::ui::Act;
    let mut m = native_opened();
    let focus = m.focus;
    let mut t = NativeTelemetry {
        master_vol: 7,
        mute_state: 1,
        front_source: 2,
        top_window: 43,
        cam_mode: 0,
        autoeq_status: 1,
        carplay_raw: 1,
        guidance: 0x8103_0110,
        ..Default::default()
    };
    push_telemetry(&mut m, focus, t).unwrap();
    hit(&mut m, Act::Show(Page::Settings), 10);
    hit(&mut m, Act::Menu(Command::Open(View::Category(4))), 50);
    hit(&mut m, Act::Menu(Command::Open(View::Leaf("guidance"))), 90);
    let up = Act::GuidanceStep(1, t.guidance);
    let mute = Act::GuidanceMute(2, t.guidance);
    hit(&mut m, up, 130);
    hit(&mut m, mute, 170);
    assert_eq!(
        m.native_actions.pop_front(),
        Some((AVH_ACT_GUIDANCE_STEP, 1, t.guidance as i32))
    );
    assert!(m.native_actions.is_empty());
    assert_eq!(m.panel.telemetry.unwrap().guidance, t.guidance);
    hit(&mut m, mute, 210);
    assert_eq!(
        m.native_actions.pop_front(),
        Some((AVH_ACT_GUIDANCE_MUTE, 2, t.guidance as i32))
    );
    hit(&mut m, mute, 250);
    let (x, y) = m.frame.as_ref().unwrap().center(up).unwrap();
    m.input(focus, Input::Down(x as u16, y as u16), 300)
        .unwrap();
    t.carplay_raw = 0;
    t.aap_connected = 1;
    t.aap_allowed = 1;
    t.guidance = 0x8204_0210;
    push_telemetry(&mut m, focus, t).unwrap();
    assert_eq!(
        m.input(focus, Input::Up(x as u16, y as u16), 350),
        Err(STATE)
    );
    m.apply(up, 0, 0);
    assert!(m.native_actions.is_empty());
    assert_eq!(m.panel.master_vol, Some(7));
    assert_eq!(m.panel.mute_mode, 1);
    let unmute = Act::GuidanceMute(1, t.guidance);
    hit(&mut m, unmute, 400);
    assert_eq!(
        m.native_actions.pop_front(),
        Some((AVH_ACT_GUIDANCE_MUTE, 1, t.guidance as i32))
    );
}
