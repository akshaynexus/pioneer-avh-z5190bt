use super::{push_telemetry, take_action};
use crate::{
    bridge::{
        NativeTelemetry, AVH_ACT_AA_LAUNCH, AVH_ACT_APP_RADIO, AVH_ACT_AUTO_MIX,
        AVH_ACT_AUX_SIGNAL, AVH_ACT_AV_INPUT, AVH_ACT_AV_SIGNAL, AVH_ACT_BEEP, AVH_ACT_BT_RING,
        AVH_ACT_DEMO, AVH_ACT_DRIVER_SIDE, AVH_ACT_KEYBOARD_LANG, AVH_ACT_MUTE_LEVEL,
    },
    home::{
        tests::{assert_compact_frame_clean, hit, native_opened},
        Home, FRAME,
    },
    menu::{Command, View},
    ui::{Act, Page},
};

fn parked() -> NativeTelemetry {
    NativeTelemetry {
        front_source: 1,
        top_window: 43,
        parking_brake: 2,
        autoeq_status: 1,
        cam_mode: 0,
        bt_pin_ready: 1,
        smartphone_mode: 3,
        av_input: 2,
        aux_en: 2,
        beep: 1,
        bt_ring: 1,
        av_signal: 2,
        aux_signal: 3,
        app_radio: 1,
        auto_mix: 1,
        demo: 1,
        driver_side: 1,
        aa_launch: 1,
        mute_level: 3,
        keyboard_lang: 5,
        ..Default::default()
    }
}

fn settings(view: View) -> Home {
    let mut m = native_opened();
    m.apply(Act::Show(Page::Settings), 0, 0);
    m.apply(Act::Menu(Command::Open(view)), 0, 0);
    m
}

#[test]
fn switches_wait_for_feedback_and_never_change_a_profile() {
    for (view, id, op, expected) in [
        (View::Leaf("input"), "av_input", AVH_ACT_AV_INPUT, 2),
        (View::Leaf("general"), "beep", AVH_ACT_BEEP, 1),
        (View::Leaf("speaker_output"), "beep", AVH_ACT_BEEP, 1),
        (
            View::Leaf("speaker_output"),
            "auto_mix",
            AVH_ACT_AUTO_MIX,
            1,
        ),
        (View::Leaf("general"), "demo", AVH_ACT_DEMO, 1),
        (View::Leaf("calls"), "ring", AVH_ACT_BT_RING, 1),
        (View::HandsFree, "ring", AVH_ACT_BT_RING, 1),
        (View::Leaf("projection"), "aa_launch", AVH_ACT_AA_LAUNCH, 1),
    ] {
        let mut m = settings(view);
        let f = m.focus;
        let cmd = Command::Tap(id);
        let act = Act::Menu(cmd);
        assert!(m.frame.as_ref().unwrap().center(act).is_none());
        m.apply(act, 0, 0);
        push_telemetry(&mut m, f, parked()).unwrap();
        assert_eq!(take_action(&mut m, f), Ok(None));
        assert_compact_frame_clean(m.frame.as_ref().unwrap(), id);
        let before = m.snapshot().unwrap();
        let target = 3 - expected;
        hit(&mut m, act, 50);
        m.apply(act, 0, 0);
        assert_eq!(take_action(&mut m, f), Ok(Some((op, target, expected))));
        assert_eq!(take_action(&mut m, f), Ok(None));
        assert_eq!(m.panel.input_request(cmd), Some((op, target, expected)));
        assert_eq!(m.snapshot().unwrap(), before);
        let echo = NativeTelemetry {
            beep: 2,
            bt_ring: 2,
            av_input: 1,
            auto_mix: 2,
            demo: 2,
            aa_launch: 2,
            ..parked()
        };
        assert_eq!(push_telemetry(&mut m, f, echo), Ok(FRAME));
        assert_eq!(m.panel.input_request(cmd), Some((op, expected, target)));
        assert_eq!(take_action(&mut m, f), Ok(None));
        assert_eq!(m.snapshot().unwrap(), before);
    }
}

#[test]
fn choices_preserve_pal_ntsc_order_and_recheck_open_lists() {
    for (leaf, id, op, expected, selected, index, target) in [
        ("signal", "signal_av", AVH_ACT_AV_SIGNAL, 2, 2, 1, 3),
        ("signal", "signal_aux", AVH_ACT_AUX_SIGNAL, 3, 1, 2, 2),
        ("input", "app_radio", AVH_ACT_APP_RADIO, 1, 0, 1, 2),
        ("general", "side", AVH_ACT_DRIVER_SIDE, 1, 0, 1, 2),
        ("projection", "side", AVH_ACT_DRIVER_SIDE, 1, 0, 1, 2),
        ("speaker_output", "mute", AVH_ACT_MUTE_LEVEL, 3, 0, 2, 1),
    ] {
        let mut m = settings(View::Leaf(leaf));
        let f = m.focus;
        let tap = Act::Menu(Command::Tap(id));
        let choose = Act::Menu(Command::Choose(id, index));
        m.apply(tap, 0, 0);
        assert_eq!(m.panel.menu.current(), Some(View::Leaf(leaf)));
        push_telemetry(&mut m, f, parked()).unwrap();
        let before = m.snapshot().unwrap();
        hit(&mut m, tap, 50);
        assert_eq!(m.panel.menu.current(), Some(View::Choices(id)));
        assert_compact_frame_clean(m.frame.as_ref().unwrap(), id);
        for invalid in [-1, 6, i16::MAX] {
            m.apply(Act::Menu(Command::Choose(id, invalid)), 0, 0);
        }
        let moving = NativeTelemetry {
            parking_brake: 1,
            ..parked()
        };
        assert_eq!(push_telemetry(&mut m, f, moving), Ok(FRAME));
        assert!(m.frame.as_ref().unwrap().center(choose).is_none());
        m.apply(choose, 0, 0);
        assert_eq!(take_action(&mut m, f), Ok(None));
        push_telemetry(&mut m, f, parked()).unwrap();
        hit(&mut m, Act::Menu(Command::Choose(id, selected)), 150);
        assert_eq!(m.panel.menu.current(), Some(View::Leaf(leaf)));
        assert_eq!(take_action(&mut m, f), Ok(None));
        hit(&mut m, tap, 250);
        hit(&mut m, choose, 350);
        assert_eq!(take_action(&mut m, f), Ok(Some((op, target, expected))));
        assert_eq!(m.panel.menu.current(), Some(View::Leaf(leaf)));
        m.apply(choose, 0, 0);
        assert_eq!(take_action(&mut m, f), Ok(None));
        assert_eq!(m.snapshot().unwrap(), before);
    }
}

#[test]
fn unavailable_input_states_hide_targets_and_deny_stale_taps() {
    let t = parked();
    for (view, id, tel) in [
        ("input", "av_input", NativeTelemetry { av_input: 0, ..t }),
        ("input", "av_input", NativeTelemetry { av_input: 3, ..t }),
        ("input", "av_input", NativeTelemetry { av_input: 4, ..t }),
        (
            "input",
            "av_input",
            NativeTelemetry {
                front_source: 13,
                ..t
            },
        ),
        (
            "input",
            "app_radio",
            NativeTelemetry {
                smartphone_mode: 2,
                ..t
            },
        ),
        ("signal", "signal_aux", NativeTelemetry { aux_en: 1, ..t }),
        ("signal", "signal_av", NativeTelemetry { av_signal: 7, ..t }),
        ("signal", "signal_av", NativeTelemetry { av_input: 3, ..t }),
        (
            "calls",
            "ring",
            NativeTelemetry {
                bt_pin_ready: 2,
                ..t
            },
        ),
        (
            "calls",
            "ring",
            NativeTelemetry {
                bt_hfp_state: 3,
                ..t
            },
        ),
        (
            "speaker_output",
            "auto_mix",
            NativeTelemetry { auto_mix: 0, ..t },
        ),
        (
            "general",
            "demo",
            NativeTelemetry {
                front_source: 14,
                ..t
            },
        ),
        (
            "general",
            "beep",
            NativeTelemetry {
                parking_brake: 0,
                ..t
            },
        ),
        (
            "general",
            "beep",
            NativeTelemetry {
                carplay_raw: 1,
                ..t
            },
        ),
        (
            "general",
            "beep",
            NativeTelemetry {
                aap_connected: 1,
                ..t
            },
        ),
        (
            "general",
            "beep",
            NativeTelemetry {
                autoeq_status: 2,
                ..t
            },
        ),
        ("general", "beep", NativeTelemetry { cam_mode: 1, ..t }),
    ] {
        let mut m = settings(View::Leaf(view));
        let f = m.focus;
        let tap = Act::Menu(Command::Tap(id));
        push_telemetry(&mut m, f, tel).unwrap();
        assert!(m.frame.as_ref().unwrap().center(tap).is_none(), "{id}");
        let before = m.snapshot().unwrap();
        m.apply(tap, 0, 0);
        m.apply(Act::Menu(Command::Choose(id, 1)), 0, 0);
        assert_eq!(m.panel.menu.current(), Some(View::Leaf(view)));
        assert_eq!(take_action(&mut m, f), Ok(None));
        assert_eq!(m.snapshot().unwrap(), before);
    }
}

#[test]
fn demo_source_off_requires_a_live_parked_receiver_and_a_separate_tap() {
    let mut m = settings(View::Leaf("general"));
    let f = m.focus;
    let source = Act::SourceOff(14);
    let demo = Act::Menu(Command::Tap("demo"));
    let t = NativeTelemetry {
        front_source: 14,
        ..parked()
    };
    for locked in [
        NativeTelemetry { demo: 0, ..t },
        NativeTelemetry {
            parking_brake: 1,
            ..t
        },
        NativeTelemetry {
            top_window: 30,
            ..t
        },
        NativeTelemetry {
            bt_pin_ready: 2,
            ..t
        },
    ] {
        push_telemetry(&mut m, f, locked).unwrap();
        assert!(m.frame.as_ref().unwrap().center(source).is_none());
        m.apply(source, 0, 0);
        assert_eq!(take_action(&mut m, f), Ok(None));
    }
    push_telemetry(&mut m, f, t).unwrap();
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "demo");
    assert!(m.frame.as_ref().unwrap().center(demo).is_none());
    hit(&mut m, source, 50);
    assert_eq!(
        take_action(&mut m, f),
        Ok(Some((crate::bridge::AVH_ACT_SOURCE_OFF, 14, 0)))
    );
    push_telemetry(&mut m, f, parked()).unwrap();
    assert_eq!(take_action(&mut m, f), Ok(None));
    assert!(m.frame.as_ref().unwrap().center(source).is_none());
    hit(&mut m, demo, 150);
    assert_eq!(take_action(&mut m, f), Ok(Some((AVH_ACT_DEMO, 2, 1))));
}

#[test]
fn app_radio_language_uses_all_twenty_receiver_codes_only_with_iphone() {
    let mut m = settings(View::Leaf("keyboard_lang"));
    let f = m.focus;
    let id = "keyboard_lang_id";
    let tap = Act::Menu(Command::Tap(id));
    push_telemetry(&mut m, f, parked()).unwrap();
    assert!(m.frame.as_ref().unwrap().center(tap).is_none());
    let mut t = NativeTelemetry {
        smartphone_mode: 2,
        ..parked()
    };
    push_telemetry(&mut m, f, t).unwrap();
    let before = m.snapshot().unwrap();
    hit(&mut m, tap, 50);
    assert_eq!(m.panel.menu.current(), Some(View::Choices(id)));
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "AppRadio language");
    for (index, raw) in [
        15, 13, 14, 6, 4, 5, 10, 0, 19, 1, 2, 16, 7, 18, 8, 12, 3, 11, 9, 17,
    ]
    .into_iter()
    .enumerate()
    {
        let choice = Command::Choose(id, index as i16);
        assert!(m
            .frame
            .as_ref()
            .unwrap()
            .center(Act::Menu(choice))
            .is_some());
        assert_eq!(
            m.panel.input_request(choice),
            Some((AVH_ACT_KEYBOARD_LANG, raw + 1, 5))
        );
    }
    for index in [-1, 20, i16::MAX] {
        m.apply(Act::Menu(Command::Choose(id, index)), 0, 0);
    }
    let arabic = Act::Menu(Command::Choose(id, 0));
    push_telemetry(&mut m, f, parked()).unwrap();
    m.apply(arabic, 0, 0);
    assert_eq!(take_action(&mut m, f), Ok(None));
    push_telemetry(&mut m, f, t).unwrap();
    hit(&mut m, arabic, 100);
    assert_eq!(
        take_action(&mut m, f),
        Ok(Some((AVH_ACT_KEYBOARD_LANG, 16, 5)))
    );
    t.keyboard_lang = 16;
    push_telemetry(&mut m, f, t).unwrap();
    hit(&mut m, tap, 150);
    hit(&mut m, Act::Menu(Command::Choose(id, 19)), 200);
    assert_eq!(
        take_action(&mut m, f),
        Ok(Some((AVH_ACT_KEYBOARD_LANG, 18, 16)))
    );
    t.keyboard_lang = 18;
    push_telemetry(&mut m, f, t).unwrap();
    assert_eq!(m.snapshot().unwrap(), before);
}

fn usb_mix() -> NativeTelemetry {
    NativeTelemetry {
        front_source: 16,
        mix_duration: 1,
        mix_display: 2,
        mix_cut: 1,
        mix_style: 1,
        mix_flash: 16,
        key_mode: 4,
        key_tone: 51,
        key_level: 10,
        ..parked()
    }
}

#[test]
fn mixtrax_requires_usb_audio_and_waits_for_receiver_feedback() {
    use crate::bridge::{
        AVH_ACT_MIX_CUT, AVH_ACT_MIX_DISPLAY, AVH_ACT_MIX_DURATION, AVH_ACT_MIX_STYLE,
    };
    let mut m = settings(View::Leaf("mix"));
    let f = m.focus;
    let t = usb_mix();
    push_telemetry(&mut m, f, t).unwrap();
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "MIXTRAX");
    let before = m.snapshot().unwrap();
    for (id, op, expected) in [
        ("mix_display", AVH_ACT_MIX_DISPLAY, 2),
        ("cut_in", AVH_ACT_MIX_CUT, 1),
    ] {
        let act = Act::Menu(Command::Tap(id));
        hit(&mut m, act, 50);
        m.apply(act, 0, 0);
        assert_eq!(
            take_action(&mut m, f),
            Ok(Some((op, 3 - expected, expected)))
        );
        assert_eq!(take_action(&mut m, f), Ok(None));
    }
    for (id, op, max) in [
        ("duration", AVH_ACT_MIX_DURATION, 7),
        ("effect", AVH_ACT_MIX_STYLE, 3),
    ] {
        hit(&mut m, Act::Menu(Command::Tap(id)), 100);
        assert_eq!(m.panel.menu.current(), Some(View::Choices(id)));
        assert_compact_frame_clean(m.frame.as_ref().unwrap(), id);
        for index in 0..max {
            let cmd = Command::Choose(id, index);
            assert!(m.frame.as_ref().unwrap().center(Act::Menu(cmd)).is_some());
            assert_eq!(
                m.panel.input_request(cmd),
                Some((op, i32::from(index) + 1, 1))
            );
        }
        for index in [-1, max, i16::MAX] {
            m.apply(Act::Menu(Command::Choose(id, index)), 0, 0);
        }
        let act = Act::Menu(Command::Choose(id, max - 1));
        for bad in [
            NativeTelemetry {
                front_source: 1,
                ..t
            },
            NativeTelemetry {
                parking_brake: 1,
                ..t
            },
            NativeTelemetry {
                mix_duration: 0,
                mix_style: 0,
                ..t
            },
        ] {
            assert_eq!(push_telemetry(&mut m, f, bad).unwrap() & FRAME, FRAME);
            assert!(m.frame.as_ref().unwrap().center(act).is_none());
            m.apply(act, 0, 0);
            assert_eq!(take_action(&mut m, f), Ok(None));
        }
        push_telemetry(&mut m, f, t).unwrap();
        hit(&mut m, act, 200);
        assert_eq!(take_action(&mut m, f), Ok(Some((op, i32::from(max), 1))));
        assert_eq!(m.panel.menu.current(), Some(View::Leaf("mix")));
    }
    assert_eq!(m.snapshot().unwrap(), before);
}

#[test]
fn a_source_picked_before_an_interruption_reopens_once_the_receiver_confirms_it() {
    let on = |front_source| NativeTelemetry {
        front_source,
        top_window: 43,
        ..Default::default()
    };
    // (tile, front after the return, page)
    for (tile, front, page) in [
        (2, 22, Page::Player),
        (3, 2, Page::Player),
        (4, 16, Page::Player),
        (4, 6, Page::Player),
        (5, 14, Page::Player),
        (2, 1, Page::Home),
        (2, 2, Page::Home),
        (2, 7, Page::Home),
    ] {
        let mut m = native_opened();
        hit(&mut m, Act::Source(tile), 20);
        let f = m.focus;
        // The receiver can answer "not available yet" while it switches.
        if front != 2 {
            let waiting = crate::media::Now {
                session: m.session,
                source: tile as u32,
                item: 0,
                state: 0,
                caps: 0,
                modes: 0,
                position_ms: 0,
                duration_ms: 0,
                band: 0,
                khz: 0,
                presets: [0; 6],
                title: [0; 96],
                artist: [0; 96],
            };
            m.playback(f, waiting).unwrap();
        }
        m.release(f).unwrap();
        m.acquire().unwrap();
        assert_eq!(m.panel.page, Page::Home);
        let f = m.focus;
        push_telemetry(&mut m, f, on(front)).unwrap();
        assert_eq!(m.panel.page, page, "tile {tile} front {front}");
        assert!(m.native_actions.is_empty(), "selected the source again");
        if page == Page::Player {
            assert_ne!(m.session, 0);
            assert_eq!(m.panel.disc_view, front == 6);
        } else {
            // Only the first report counts. Home must not jump away later.
            push_telemetry(&mut m, f, on(22)).unwrap();
            assert_eq!(m.panel.page, Page::Home);
        }
    }
}

#[test]
fn wheel_setup_needs_parking_and_captures_unassigned_buttons() {
    use crate::bridge::{AVH_ACT_WHEEL_ASSIGN, AVH_ACT_WHEEL_SETUP};
    use crate::home::{Input, STATE};
    let mut m = settings(View::Leaf("wheel"));
    let f = m.focus;
    let base = NativeTelemetry {
        wheel_config: 0x8000,
        ..parked()
    };
    push_telemetry(&mut m, f, base).unwrap();
    super::push_log(&mut m, 140, crate::bridge::AVH_LOG_KEY, 5, 0, 4).unwrap();
    assert_eq!(m.panel.last_volume_key, Some(4));
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "steering page");

    // Open in-Material Wheel setup and select Direct 1 (target 2).
    hit(&mut m, Act::Menu(Command::Open(View::WheelSetup(0))), 200);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "wheel setup page");
    hit(&mut m, Act::Menu(Command::Open(View::WheelSetup(2))), 300);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "wheel setup confirm");

    let apply_setup = Act::Menu(Command::Confirm("wheel_setup"));
    let (x, y) = m.frame.as_ref().unwrap().center(apply_setup).unwrap();
    let (x, y) = (x as u16, y as u16);

    // Too-short hold does not emit an action.
    m.input(f, Input::Down(x, y), 400).unwrap();
    m.input(f, Input::Up(x, y), 2399).unwrap();
    assert_eq!(take_action(&mut m, f), Ok(None));

    // Releasing parking brake during the hold cancels it.
    m.input(f, Input::Down(x, y), 3000).unwrap();
    push_telemetry(
        &mut m,
        f,
        NativeTelemetry {
            parking_brake: 1,
            ..base
        },
    )
    .unwrap();
    assert_eq!(m.input(f, Input::Up(x, y), 5100), Err(STATE));
    assert_eq!(take_action(&mut m, f), Ok(None));
    assert!(m.frame.as_ref().unwrap().center(apply_setup).is_none());

    // Valid 2-second parked hold emits AVH_ACT_WHEEL_SETUP(2, 0x8000).
    assert_eq!(m.panel.menu.current(), Some(View::WheelSetup(0)));
    push_telemetry(&mut m, f, base).unwrap();
    hit(&mut m, Act::Menu(Command::Open(View::WheelSetup(2))), 5300);
    let (x, y) = m.frame.as_ref().unwrap().center(apply_setup).unwrap();
    let (x, y) = (x as u16, y as u16);
    m.input(f, Input::Down(x, y), 5400).unwrap();
    m.input(f, Input::Up(x, y), 7400).unwrap();
    assert_eq!(
        take_action(&mut m, f),
        Ok(Some((AVH_ACT_WHEEL_SETUP, 2, 0x8000)))
    );

    // Once Direct 1 is active, pressing an unassigned (0x00 or 0xff) wheel
    // button offers quick Volume down / Volume up / More functions right in Material.
    for empty in [0u8, 0xff] {
        let mut keys = [0u8; 40];
        keys[4] = empty;
        let captured = NativeTelemetry {
            wheel_config: 0x8102,
            wheel_mode: 2,
            wheel_button: 5,
            wheel_keys: keys,
            ..parked()
        };
        push_telemetry(&mut m, f, captured).unwrap();
        assert_eq!(m.panel.menu.current(), Some(View::WheelSetup(0)));
        assert_compact_frame_clean(m.frame.as_ref().unwrap(), "wheel setup captured");
        let assign_vol_up = Act::Menu(Command::Open(View::WheelKey {
            slot: 4,
            mode: 2,
            from: empty,
            to: 4,
        }));
        hit(&mut m, assign_vol_up, 8100);
        let apply_key = Act::Menu(Command::Confirm("wheel_assign"));
        let (kx, ky) = m.frame.as_ref().unwrap().center(apply_key).unwrap();
        let (kx, ky) = (kx as u16, ky as u16);
        m.input(f, Input::Down(kx, ky), 8200).unwrap();
        m.input(f, Input::Up(kx, ky), 10200).unwrap();
        assert_eq!(
            take_action(&mut m, f),
            Ok(Some((
                AVH_ACT_WHEEL_ASSIGN,
                4,
                4 | (i32::from(empty) << 8) | (2 << 16)
            )))
        );
    }

    // Verify 3-column submenu layout for dense categories (Speaker setup & System)
    // and top-bar Steering wheel shortcut on Settings root render cleanly.
    let mut root = native_opened();
    root.apply(Act::Show(Page::Settings), 0, 0);
    assert_compact_frame_clean(root.frame.as_ref().unwrap(), "settings root");
    assert!(root
        .frame
        .as_ref()
        .unwrap()
        .center(Act::Menu(Command::Open(View::Leaf("wheel"))))
        .is_some());
    for (cat, label) in [(2, "speaker setup 3-col"), (8, "system 3-col")] {
        hit(&mut root, Act::Menu(Command::Open(View::Category(cat))), 200);
        assert_compact_frame_clean(root.frame.as_ref().unwrap(), label);
        hit(&mut root, Act::Menu(Command::Back), 250);
    }
}

#[test]
fn wheel_edits_require_a_live_learned_key_and_a_parked_hold() {
    use crate::bridge::AVH_ACT_WHEEL_ASSIGN;
    use crate::home::{Input, STATE};
    let mut m = settings(View::Leaf("wheel"));
    let f = m.focus;
    let t = NativeTelemetry {
        wheel_mode: 3,
        wheel_keys: [4; 40],
        ..parked()
    };
    let open = |to| {
        Act::Menu(Command::Open(View::WheelKey {
            slot: 39,
            mode: 3,
            from: 4,
            to,
        }))
    };
    let apply = Act::Menu(Command::Confirm("wheel_assign"));
    push_telemetry(&mut m, f, t).unwrap();
    hit(
        &mut m,
        Act::Menu(Command::Open(View::Leaf("wheel_learn"))),
        80,
    );
    let next = Act::Menu(Command::Delta("wheel_page", 1));
    for n in 1..=4 {
        assert!(m.frame.as_ref().unwrap().center(open(0)).is_none());
        hit(&mut m, next, 100 * n);
    }
    assert!(m.frame.as_ref().unwrap().center(next).is_none());
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "steering key list");
    hit(&mut m, open(0), 500);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "steering functions");
    assert!(m.frame.as_ref().unwrap().center(open(4)).is_none());
    assert!(m.frame.as_ref().unwrap().center(open(0xff)).is_none());
    hit(&mut m, open(0x3e), 600);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "steering review");
    let (x, y) = m.frame.as_ref().unwrap().center(apply).unwrap();
    let (x, y) = (x as u16, y as u16);
    for (start, end) in [
        (700, Input::Up(x, y)),
        (4_000, Input::Cancel),
        (7_000, Input::Up(120, y)),
    ] {
        m.input(f, Input::Down(x, y), start).unwrap();
        m.input(f, end, start + if start == 700 { 1999 } else { 2000 })
            .unwrap();
        assert_eq!(take_action(&mut m, f), Ok(None));
    }
    m.input(f, Input::Down(x, y), 10_000).unwrap();
    let mut changed = t;
    changed.wheel_keys[5] = 3;
    push_telemetry(&mut m, f, changed).unwrap();
    push_telemetry(&mut m, f, t).unwrap();
    assert_eq!(m.input(f, Input::Up(x, y), 12_000), Err(STATE));
    assert_eq!(m.panel.menu.current(), Some(View::Leaf("wheel_learn")));
    assert_eq!(take_action(&mut m, f), Ok(None));
    hit(&mut m, open(0), 13_000);
    hit(&mut m, open(0x3e), 13_100);
    m.input(f, Input::Down(x, y), u32::MAX - 499).unwrap();
    assert_eq!(take_action(&mut m, f), Ok(None));
    m.input(f, Input::Up(x, y), 1_500).unwrap();
    assert_eq!(
        take_action(&mut m, f),
        Ok(Some((AVH_ACT_WHEEL_ASSIGN, 0x3e, 39 | 4 << 8 | 3 << 16)))
    );
    assert_eq!(take_action(&mut m, f), Ok(None));
    assert_eq!(m.panel.telemetry.as_ref(), Some(&t));
    changed = t;
    changed.wheel_keys[39] = 0x3e;
    push_telemetry(&mut m, f, changed).unwrap();
    assert_eq!(m.panel.menu.current(), Some(View::Leaf("wheel_learn")));
    assert!(m.frame.as_ref().unwrap().center(open(0)).is_none());
}

#[test]
fn wheel_read_only_modes_never_offer_assignments() {
    let mut m = settings(View::Leaf("wheel_learn"));
    let f = m.focus;
    for (mode, key, brake) in [(0, 4, 2), (1, 4, 2), (2, 0, 2), (2, 0xff, 2), (3, 4, 1)] {
        let t = NativeTelemetry {
            wheel_mode: mode,
            wheel_keys: [key; 40],
            parking_brake: brake,
            ..parked()
        };
        push_telemetry(&mut m, f, t).unwrap();
        assert_compact_frame_clean(m.frame.as_ref().unwrap(), "steering read only");
        let select = View::WheelKey {
            slot: 0,
            mode,
            from: key,
            to: 0,
        };
        assert!(m
            .frame
            .as_ref()
            .unwrap()
            .center(Act::Menu(Command::Open(select)))
            .is_none());
        assert_eq!(m.panel.wheel_request(), None);
        assert_eq!(take_action(&mut m, f), Ok(None));
    }
}

#[test]
fn custom_recall_does_not_restore_an_old_cut_in_bit() {
    let mut m = settings(View::Leaf("mix"));
    let f = m.focus;
    let t = NativeTelemetry {
        mix_needs_cut: 1,
        mix_effects: 0x168a,
        ..usb_mix()
    };
    push_telemetry(&mut m, f, t).unwrap();
    hit(&mut m, Act::Menu(Command::Tap("effect")), 200);
    let custom = Command::Choose("effect", 2);
    assert!(m
        .frame
        .as_ref()
        .unwrap()
        .center(Act::Menu(custom))
        .is_none());
    assert_eq!(m.panel.input_request(custom), None);
    assert!(m
        .panel
        .input_request(Command::Choose("effect", 1))
        .is_some());
    push_telemetry(
        &mut m,
        f,
        NativeTelemetry {
            mix_needs_cut: 0,
            mix_cut: 2,
            ..t
        },
    )
    .unwrap();
    assert!(m.panel.input_request(custom).is_some());
}

#[test]
fn ten_effect_switches_use_live_masks_and_only_save_confirmed_custom_audio() {
    use crate::bridge::AVH_ACT_MIX_EFFECT;
    let mut m = settings(View::Leaf("mix"));
    let f = m.focus;
    let t = NativeTelemetry {
        mix_effects: 0x168a,
        ..usb_mix()
    };
    push_telemetry(&mut m, f, t).unwrap();
    hit(&mut m, Act::Menu(Command::Tap("effect")), 100);
    let before = m.snapshot().unwrap();
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "Effect style");
    let effect = |i| Act::Menu(Command::Choose("mix_effect", i));
    for i in 0..10 {
        hit(&mut m, effect(i), 500 + i as u32 * 300);
        assert_eq!(
            take_action(&mut m, f),
            Ok(Some((AVH_ACT_MIX_EFFECT, i32::from(i) + 1, 0x168a)))
        );
        assert_eq!(m.panel.menu.current(), Some(View::Choices("effect")));
        assert_eq!(m.panel.telemetry.as_ref().unwrap().mix_effects, 0x168a);
    }
    for i in [-1, 10, 11, i16::MAX] {
        m.apply(effect(i), 0, 0);
        assert_eq!(take_action(&mut m, f), Ok(None));
    }
    for bad in [
        NativeTelemetry {
            front_source: 1,
            ..t
        },
        NativeTelemetry {
            parking_brake: 1,
            ..t
        },
        NativeTelemetry {
            mix_effects: 0,
            ..t
        },
        NativeTelemetry {
            mix_effects: 0x168e,
            ..t
        },
        NativeTelemetry {
            mix_effects: 0xd60e,
            mix_style: 3,
            ..t
        },
    ] {
        push_telemetry(&mut m, f, bad).unwrap();
        for i in 0..=10 {
            assert!(m.frame.as_ref().unwrap().center(effect(i)).is_none());
            m.apply(effect(i), 0, 0);
            assert_eq!(take_action(&mut m, f), Ok(None));
        }
    }
    let saved = NativeTelemetry {
        mix_effects: 0x160e,
        mix_style: 3,
        ..t
    };
    push_telemetry(
        &mut m,
        f,
        NativeTelemetry {
            mix_effects: 0x560e,
            ..saved
        },
    )
    .unwrap();
    hit(&mut m, effect(10), 4100);
    assert_eq!(
        take_action(&mut m, f),
        Ok(Some((AVH_ACT_MIX_EFFECT, 11, 0x560e)))
    );
    push_telemetry(&mut m, f, saved).unwrap();
    assert!(m.frame.as_ref().unwrap().center(effect(10)).is_none());
    assert_eq!(m.snapshot().unwrap(), before);
}

#[test]
fn flash_grid_has_sixteen_live_patterns_and_no_local_fallback() {
    use crate::bridge::AVH_ACT_MIX_FLASH;
    let mut m = settings(View::Leaf("mix"));
    let f = m.focus;
    let t = usb_mix();
    push_telemetry(&mut m, f, t).unwrap();
    hit(&mut m, Act::Menu(Command::Tap("flash")), 50);
    assert_eq!(m.panel.menu.current(), Some(View::Leaf("flash")));
    let before = m.snapshot().unwrap();
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "Flash");
    for i in 0..16 {
        let cmd = Command::Choose("mix_flash", i);
        assert_eq!(
            m.panel.mix_request(cmd, 0),
            Some((AVH_ACT_MIX_FLASH, i32::from(i) + 1, 16))
        );
        hit(&mut m, Act::Menu(cmd), 100 + i as u32 * 100);
        assert_eq!(
            take_action(&mut m, f),
            Ok((i != 15).then_some((AVH_ACT_MIX_FLASH, i32::from(i) + 1, 16)))
        );
    }
    for cmd in [
        Command::Choose("mix_flash", 16),
        Command::Choose("mix_flash", -1),
        Command::Choose("pattern", 1),
        Command::Delta("flash_number", 1),
        Command::Delta("random", 1),
    ] {
        m.apply(Act::Menu(cmd), 0, 0);
    }
    for bad in [
        NativeTelemetry {
            front_source: 1,
            ..t
        },
        NativeTelemetry {
            parking_brake: 1,
            ..t
        },
        NativeTelemetry { mix_flash: 0, ..t },
        NativeTelemetry { mix_flash: 17, ..t },
    ] {
        assert_eq!(push_telemetry(&mut m, f, bad).unwrap() & FRAME, FRAME);
        let act = Act::Menu(Command::Choose("mix_flash", 0));
        assert!(m.frame.as_ref().unwrap().center(act).is_none());
        m.apply(act, 0, 0);
    }
    assert_eq!(take_action(&mut m, f), Ok(None));
    assert_eq!(m.snapshot().unwrap(), before);
}

#[test]
fn physical_keys_require_a_confirmed_custom_mode_before_color_edits() {
    use crate::bridge::{AVH_ACT_KEY_LEVEL, AVH_ACT_KEY_MODE, AVH_ACT_KEY_TONE};
    let mut m = settings(View::Leaf("keys"));
    let f = m.focus;
    let mut t = usb_mix();
    push_telemetry(&mut m, f, t).unwrap();
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "Button colors");
    let before = m.snapshot().unwrap();
    for (index, mode) in [4, 1, 2, 3, 5, 12, 13].into_iter().enumerate() {
        let cmd = Command::Choose("key_mode", index as i16);
        assert_eq!(
            m.panel.mix_request(cmd, 0),
            Some((AVH_ACT_KEY_MODE, mode, 4))
        );
        assert!(m.frame.as_ref().unwrap().center(Act::Menu(cmd)).is_some());
    }
    hit(&mut m, Act::Menu(Command::Choose("key_mode", 5)), 100);
    assert_eq!(take_action(&mut m, f), Ok(Some((AVH_ACT_KEY_MODE, 12, 4))));
    for cmd in [
        Command::Choose("key_mode", 7),
        Command::Choose("key_mode", -1),
        Command::Delta("key_tone", 1),
        Command::Tap("key_level"),
        Command::Choose("illumination", 1),
        Command::Delta("key_r", 1),
        Command::Slide("key_g"),
        Command::Delta("key_b", -1),
    ] {
        m.apply(Act::Menu(cmd), 500, 0);
    }
    assert_eq!(take_action(&mut m, f), Ok(None));
    t.key_mode = 12;
    assert_eq!(push_telemetry(&mut m, f, t), Ok(FRAME));
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "Custom keys");
    for (id, op, old, max) in [
        ("key_tone", AVH_ACT_KEY_TONE, 51, 112),
        ("key_level", AVH_ACT_KEY_LEVEL, 10, 20),
    ] {
        hit(&mut m, Act::Menu(Command::Delta(id, -1)), 200);
        assert_eq!(take_action(&mut m, f), Ok(Some((op, old - 1, old))));
        hit(&mut m, Act::Menu(Command::Tap(id)), 300);
        assert_eq!(take_action(&mut m, f), Ok(Some((op, max / 2 + 1, old))));
        for (x, value) in [(326, 1), (706, max)] {
            m.apply(Act::Menu(Command::Tap(id)), x, 0);
            assert_eq!(take_action(&mut m, f), Ok(Some((op, value, old))));
        }
        for x in [i32::MIN, 325, 707, i32::MAX] {
            m.apply(Act::Menu(Command::Tap(id)), x, 0);
        }
        m.apply(Act::Menu(Command::Delta(id, 2)), 0, 0);
    }
    for bad in [
        NativeTelemetry { key_mode: 6, ..t },
        NativeTelemetry { key_tone: 113, ..t },
        NativeTelemetry { key_level: 0, ..t },
        NativeTelemetry {
            parking_brake: 1,
            ..t
        },
        NativeTelemetry { top_window: 0, ..t },
        NativeTelemetry { ext_mode: 1, ..t },
    ] {
        push_telemetry(&mut m, f, bad).unwrap();
        for cmd in [
            Command::Choose("key_mode", 0),
            Command::Delta("key_tone", 1),
            Command::Tap("key_level"),
        ] {
            assert!(m.frame.as_ref().unwrap().center(Act::Menu(cmd)).is_none());
            m.apply(Act::Menu(cmd), 500, 0);
        }
    }
    assert_eq!(take_action(&mut m, f), Ok(None));
    assert_eq!(m.snapshot().unwrap(), before);
}

#[test]
fn key_memo_requires_a_completed_custom_hold_and_unchanged_feedback() {
    use crate::{bridge::AVH_ACT_KEY_MEMO, home::Input};
    let mut m = settings(View::Leaf("keys"));
    let f = m.focus;
    let memo = Act::Menu(Command::Tap("key_memo"));
    let t = NativeTelemetry {
        key_mode: 12,
        ..usb_mix()
    };
    push_telemetry(&mut m, f, usb_mix()).unwrap();
    assert!(m.frame.as_ref().unwrap().center(memo).is_none());
    assert_eq!(m.status().detail, 27);
    push_telemetry(&mut m, f, t).unwrap();
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "Key Memo");
    let (x, y) = m.frame.as_ref().unwrap().center(memo).unwrap();
    let (x, y) = (x as u16, y as u16);
    let before = m.snapshot().unwrap();
    let stamp = 12 | (51 << 8) | (10 << 16);
    for i in [-1, 0, 1, 2] {
        m.apply(Act::Menu(Command::Choose("key_memo", i)), 0, 0);
    }
    assert_eq!(take_action(&mut m, f), Ok(None));
    for (start, duration, target) in [
        (100u32, 1_999, 1),
        (2_500, 2_000, 2),
        (u32::MAX - 900, 2_100, 2),
    ] {
        m.input(f, Input::Down(x, y), start).unwrap();
        m.input(f, Input::Move(x, y), start.wrapping_add(1_000))
            .unwrap();
        assert_eq!(take_action(&mut m, f), Ok(None));
        m.input(f, Input::Up(x, y), start.wrapping_add(duration))
            .unwrap();
        assert_eq!(
            take_action(&mut m, f),
            Ok(Some((AVH_ACT_KEY_MEMO, target, stamp)))
        );
        assert_eq!(take_action(&mut m, f), Ok(None));
        assert_eq!(m.panel.telemetry.as_ref(), Some(&t));
        assert_eq!(m.snapshot().unwrap(), before);
    }
    for event in [Input::Cancel, Input::Up(743, y)] {
        m.input(f, Input::Down(x, y), 3_000).unwrap();
        m.input(f, event, 5_000).unwrap();
        assert_eq!(take_action(&mut m, f), Ok(None));
    }
    for changed in [
        NativeTelemetry { key_tone: 52, ..t },
        NativeTelemetry { key_level: 11, ..t },
        NativeTelemetry { key_mode: 13, ..t },
        NativeTelemetry {
            parking_brake: 1,
            ..t
        },
        NativeTelemetry {
            front_source: 1,
            ..t
        },
    ] {
        m.input(f, Input::Down(x, y), 6_000).unwrap();
        push_telemetry(&mut m, f, changed).unwrap();
        push_telemetry(&mut m, f, t).unwrap();
        assert_eq!(m.input(f, Input::Up(x, y), 8_000), Err(crate::home::STATE));
        assert_eq!(take_action(&mut m, f), Ok(None));
    }
    m.input(f, Input::Down(x, y), 9_000).unwrap();
    m.input(f, Input::Up(x, y), 11_000).unwrap();
    let echo = NativeTelemetry {
        key_tone: 1,
        key_level: 20,
        ..t
    };
    push_telemetry(&mut m, f, echo).unwrap();
    assert_eq!(take_action(&mut m, f), Ok(None));
    hit(&mut m, memo, 11_100);
    assert_eq!(
        take_action(&mut m, f),
        Ok(Some((AVH_ACT_KEY_MEMO, 1, 12 | (1 << 8) | (20 << 16))))
    );
    assert_eq!(m.snapshot().unwrap(), before);
}

#[test]
fn composite_av_is_separate_from_aux_and_only_its_button_opens_the_picture() {
    use crate::bridge::AVH_ACT_AV_OPEN;
    let mut m = native_opened();
    let f = m.focus;
    let has = |m: &Home, act| m.frame.as_ref().unwrap().center(act).is_some();
    let mut t = NativeTelemetry {
        front_source: 1,
        avail_mask: [0, 1 << 3, 0, 0],
        ..parked()
    };
    push_telemetry(&mut m, f, t).unwrap();
    assert!(!has(&m, Act::AvOpen) && !has(&m, Act::AvVideo));
    for disc in [0, 1] {
        t.disc_avail = disc;
        t.front_source = 16;
        t.avail_mask[1] = 1 << 5;
        push_telemetry(&mut m, f, t).unwrap();
        m.apply(Act::Show(Page::Home), 0, 0);
        assert_compact_frame_clean(m.frame.as_ref().unwrap(), "home-av-ready");
        assert!(has(&m, Act::SourceOff(16)) && !has(&m, Act::AvVideo));
        assert_eq!(has(&m, Act::DiscOpen), disc != 0);
        m.apply(Act::AvVideo, 0, 0);
        assert_eq!(take_action(&mut m, f), Ok(None));
        hit(&mut m, Act::AvOpen, 100);
        assert_eq!(take_action(&mut m, f), Ok(Some((AVH_ACT_AV_OPEN, 0, 0))));

        // The input can drop out of the selectable mask while it is playing.
        t.front_source = 13;
        t.avail_mask[1] = 0;
        push_telemetry(&mut m, f, t).unwrap();
        assert_eq!((m.session, m.panel.page), (0, Page::Home));
        assert_compact_frame_clean(m.frame.as_ref().unwrap(), "home-av-playing");
        assert!(has(&m, Act::SourceOff(13)) && has(&m, Act::Pioneer));
        m.apply(Act::AvOpen, 0, 0);
        assert_eq!(take_action(&mut m, f), Ok(None));
        hit(&mut m, Act::AvVideo, 300);
        assert_eq!(take_action(&mut m, f), Ok(Some((AVH_ACT_AV_OPEN, 1, 0))));
    }
}
