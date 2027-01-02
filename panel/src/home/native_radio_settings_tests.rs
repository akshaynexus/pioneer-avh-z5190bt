use super::{push_telemetry, take_action};
use crate::{
    bridge::*,
    home::{
        tests::{assert_compact_frame_clean, hit, native_opened},
        Home, Input, FRAME,
    },
    media::{self, Now, Transport::*},
    menu::{Command, View},
    ui::{Act, Page},
};

fn receiver(family: u8) -> NativeTelemetry {
    NativeTelemetry {
        front_source: if family == 0 { 1 } else { 2 },
        top_window: 43,
        parking_brake: 2,
        autoeq_status: 1,
        cam_mode: 0,
        radio_family: family,
        radio_subband: if family == 1 { 2 } else { 0 },
        radio_settings: match family {
            0 => [1, 2, 0, 0, 0, 0, 1, 0, 0, 0],
            1 => [0, 0, 5, 0, 2, 1, 0, 1, 2, 1],
            2 => [0, 0, 0, 3, 0, 0, 0, 0, 0, 0],
            _ => [0; 10],
        },
        ..Default::default()
    }
}

fn settings(leaf: &'static str) -> Home {
    let mut m = native_opened();
    m.apply(Act::Show(Page::Settings), 0, 0);
    m.apply(Act::Menu(Command::Open(View::Leaf(leaf))), 0, 0);
    m
}

fn fm_tuner() -> (Home, NativeTelemetry) {
    let mut m = native_opened();
    hit(&mut m, Act::Source(3), 1);
    let t = NativeTelemetry {
        radio_pty_mode: 1,
        ..receiver(1)
    };
    let f = m.focus;
    push_telemetry(&mut m, f, t).unwrap();
    m.playback(
        f,
        Now {
            session: m.session,
            source: 3,
            item: 500,
            state: media::PLAYING,
            caps: media::SCAN
                | media::BAND
                | media::PRESETS
                | media::STORE_PRESET
                | media::BEST_STATIONS,
            modes: 0,
            position_ms: 0,
            duration_ms: 0,
            band: 1,
            khz: 93300,
            presets: [94900, 0, 0, 0, 0, 0],
            title: [0; 96],
            artist: [0; 96],
        },
    )
    .unwrap();
    hit(&mut m, Act::OpenSourceSetting("stations"), 20);
    (m, t)
}

fn button(id: &'static str) -> Act {
    Act::Menu(Command::Tap(id))
}

#[test]
fn radio_pty_search_waits_for_confirmed_groups_and_never_writes_on_its_own() {
    let (mut m, mut t) = fm_tuner();
    let f = m.focus;
    let before = m.snapshot().unwrap();
    for (i, (id, mode, group, op)) in [
        ("pty_open", 1, 0, 1),
        ("pty_up", 145, 1, 2),
        ("pty_down", 145, 2, 3),
        ("pty_search", 145, 4, 4),
        ("pty_cancel", 9, 4, 5),
        ("pty_close", 145, 3, 6),
    ]
    .into_iter()
    .enumerate()
    {
        t.radio_pty_mode = mode;
        t.radio_pty_group = group;
        push_telemetry(&mut m, f, t).unwrap();
        assert_compact_frame_clean(m.frame.as_ref().unwrap(), id);
        assert_eq!(take_action(&mut m, f), Ok(None));
        if mode != 1 {
            assert!(m.panel.radio_review().is_none());
            assert!(m.frame.as_ref().unwrap().center(Act::Media(Band)).is_none());
        }
        hit(&mut m, button(id), 60 + i as u32 * 100);
        m.apply(button(id), 0, 0);
        let stamp = i32::from_le_bytes([2, mode, 2, group]);
        assert_eq!(
            take_action(&mut m, f),
            Ok(Some((AVH_ACT_RADIO_PTY, op, stamp)))
        );
        t.radio_pty_group |= 0x80;
        push_telemetry(&mut m, f, t).unwrap();
        assert!(m.panel.radio_review().is_none());
        assert!(m.frame.as_ref().unwrap().center(Act::Media(Band)).is_none());
        assert!(m.frame.as_ref().unwrap().center(button(id)).is_none());
        m.apply(button(id), 0, 0);
        assert_eq!(take_action(&mut m, f), Ok(None));
    }
    t.radio_pty_mode = 1;
    t.radio_pty_group = 0;
    push_telemetry(&mut m, f, t).unwrap();
    assert!(m
        .frame
        .as_ref()
        .unwrap()
        .center(button("pty_open"))
        .is_some());
    assert_eq!(take_action(&mut m, f), Ok(None));
    assert_eq!(m.snapshot().unwrap(), before);
}

#[test]
fn radio_pty_resume_and_close_in_player_lock_transport_during_search() {
    let (mut m, mut t) = fm_tuner();
    let f = m.focus;
    for (mode, id, op) in [(145, "pty_close", 6), (9, "pty_cancel", 5)] {
        t.radio_pty_mode = mode;
        t.radio_pty_group = 3;
        push_telemetry(&mut m, f, t).unwrap();
        m.input(f, Input::Back, 100).unwrap();
        assert_eq!(m.panel.page, Page::Player);
        let frame = m.frame.as_ref().unwrap();
        assert_compact_frame_clean(frame, id);
        for control in [Band, Recall(0), Store(0), BestStations] {
            assert!(frame.center(Act::Media(control)).is_none());
        }
        assert_eq!(take_action(&mut m, f), Ok(None));
        let n = m.panel.now.unwrap();
        assert!(n.command(ScanUp, 0).is_some());
        assert_eq!(
            m.media_key(f, 20, n.session, n.item).unwrap() & crate::home::TRANSPORT,
            0
        );
        assert_eq!(m.status().transport, 0);
        hit(&mut m, button(id), 180);
        let stamp = i32::from_le_bytes([2, mode, 2, 3]);
        assert_eq!(
            take_action(&mut m, f),
            Ok(Some((AVH_ACT_RADIO_PTY, op, stamp)))
        );
        hit(&mut m, Act::OpenSourceSetting("stations"), 240);
        assert!(m.frame.as_ref().unwrap().center(button(id)).is_some());
        assert_eq!(take_action(&mut m, f), Ok(None));
    }
}

#[test]
fn radio_pty_drops_a_held_search_on_interruption_or_automatic_mode_change() {
    let (mut m, mut t) = fm_tuner();
    let f = m.focus;
    t.radio_pty_mode = 145;
    t.radio_pty_group = 3;
    let tap = button("pty_search");
    for stale in [
        NativeTelemetry {
            radio_pty_mode: 9,
            ..t
        },
        NativeTelemetry {
            radio_pty_group: 0,
            ..t
        },
        NativeTelemetry {
            radio_pty_group: 5,
            ..t
        },
        NativeTelemetry {
            radio_pty_group: 0x83,
            ..t
        },
        NativeTelemetry {
            parking_brake: 1,
            ..t
        },
        NativeTelemetry { cam_mode: 2, ..t },
        NativeTelemetry {
            radio_family: 2,
            ..t
        },
        NativeTelemetry {
            front_source: 22,
            ..t
        },
    ] {
        push_telemetry(&mut m, f, t).unwrap();
        let (x, y) = m.frame.as_ref().unwrap().center(tap).unwrap();
        m.input(f, Input::Down(x as u16, y as u16), 100).unwrap();
        push_telemetry(&mut m, f, stale).unwrap();
        assert!(m.frame.as_ref().unwrap().center(tap).is_none());
        m.apply(tap, 0, 0);
        push_telemetry(&mut m, f, t).unwrap();
        assert_eq!(
            m.input(f, Input::Up(x as u16, y as u16), 150),
            Err(crate::home::STATE)
        );
        assert_eq!(take_action(&mut m, f), Ok(None));
    }
}

#[test]
fn radio_steps_and_local_follow_the_receiver_and_reject_a_changed_route() {
    for (id, family, op, expected, values) in [
        ("fm_step", 0, 101, 1, &[2, 1][..]),
        ("am_step", 0, 102, 2, &[1, 2]),
        ("local_fm", 1, 103, 5, &[1, 2, 3, 4, 5]),
        ("local_am", 2, 104, 3, &[1, 2, 3]),
    ] {
        let mut m = settings("radio");
        let f = m.focus;
        let tap = Act::Menu(Command::Tap(id));
        assert!(m.frame.as_ref().unwrap().center(tap).is_none());
        let t = receiver(family);
        let stamp = i32::from_le_bytes([expected, t.front_source, t.radio_family, t.radio_subband]);
        assert_ne!(push_telemetry(&mut m, f, t).unwrap() & FRAME, 0);
        assert_compact_frame_clean(m.frame.as_ref().unwrap(), id);
        hit(&mut m, tap, 50);
        assert_eq!(m.panel.menu.current(), Some(View::Choices(id)));
        assert_compact_frame_clean(m.frame.as_ref().unwrap(), id);
        for invalid in [-1, values.len() as i16, i16::MAX] {
            m.apply(Act::Menu(Command::Choose(id, invalid)), 0, 0);
        }
        let choose = Act::Menu(Command::Choose(id, 0));
        let mut stale = receiver(if family == 1 { 2 } else { 1 });
        stale.radio_settings = t.radio_settings;
        assert_ne!(push_telemetry(&mut m, f, stale).unwrap() & FRAME, 0);
        assert!(m.frame.as_ref().unwrap().center(choose).is_none());
        m.apply(choose, 0, 0);
        assert_eq!(take_action(&mut m, f), Ok(None));
        push_telemetry(&mut m, f, t).unwrap();
        let before = m.snapshot().unwrap();
        for (index, &target) in values.iter().enumerate() {
            let ms = 100 + 200 * index as u32;
            if index != 0 {
                hit(&mut m, tap, ms);
            }
            hit(
                &mut m,
                Act::Menu(Command::Choose(id, index as i16)),
                ms + 70,
            );
            assert_eq!(m.panel.menu.current(), Some(View::Leaf("radio")));
            let req = (target != expected).then_some((op, target.into(), stamp));
            assert_eq!(take_action(&mut m, f), Ok(req));
            assert_eq!(m.snapshot().unwrap(), before);
        }
    }
}

#[test]
fn radio_interrupts_and_rds_require_a_matching_parked_view_and_live_value() {
    for (leaf, id, family, op) in [
        ("rds", "region", 1, 105),
        ("rds", "alternate", 1, 106),
        ("rds", "pi", 0, 107),
        ("interrupt", "alarm", 1, 108),
        ("interrupt", "traffic", 1, 109),
        ("interrupt", "news", 1, 110),
        ("rds", "traffic", 1, 109),
        ("rds", "news", 1, 110),
    ] {
        let mut m = settings(leaf);
        let f = m.focus;
        let cmd = Command::Tap(id);
        let tap = Act::Menu(cmd);
        let mut t = receiver(family);
        let idx = (op - 101) as usize;
        let old = t.radio_settings[idx];
        let mut unknown = t;
        unknown.radio_settings[idx] = 255;
        for stale in [
            receiver(2),
            unknown,
            NativeTelemetry {
                parking_brake: 1,
                ..t
            },
            NativeTelemetry { cam_mode: 2, ..t },
            NativeTelemetry {
                autoeq_status: 3,
                ..t
            },
            NativeTelemetry { ext_mode: 2, ..t },
            NativeTelemetry { top_window: 7, ..t },
            NativeTelemetry {
                carplay_raw: 1,
                ..t
            },
            NativeTelemetry {
                aap_connected: 1,
                ..t
            },
        ] {
            push_telemetry(&mut m, f, stale).unwrap();
            assert!(m.frame.as_ref().unwrap().center(tap).is_none());
            m.apply(tap, 0, 0);
            assert_eq!(take_action(&mut m, f), Ok(None));
        }
        push_telemetry(&mut m, f, t).unwrap();
        assert_compact_frame_clean(m.frame.as_ref().unwrap(), id);
        let before = m.snapshot().unwrap();
        let target = 3 - old;
        let stamp = i32::from_le_bytes([old, t.front_source, t.radio_family, t.radio_subband]);
        let request = (op, target.into(), stamp);
        hit(&mut m, tap, 100);
        m.apply(tap, 0, 0);
        assert_eq!(take_action(&mut m, f), Ok(Some(request)));
        assert_eq!(take_action(&mut m, f), Ok(None));
        assert_eq!(m.panel.tuner_request(cmd), Some(request));
        t.radio_settings[idx] = target;
        assert_eq!(push_telemetry(&mut m, f, t), Ok(FRAME));
        assert_eq!(m.panel.tuner_request(cmd).unwrap().1, i32::from(old));
        assert_eq!(take_action(&mut m, f), Ok(None));
        assert_eq!(m.snapshot().unwrap(), before);
        m.apply(Act::Menu(Command::Open(View::Leaf("radio"))), 0, 0);
        m.apply(tap, 0, 0);
        assert_eq!(take_action(&mut m, f), Ok(None));
    }
}

#[test]
fn radio_held_toggle_drops_on_source_loss_and_source_off_is_separate() {
    let mut m = settings("rds");
    let f = m.focus;
    push_telemetry(&mut m, f, receiver(1)).unwrap();
    let tap = Act::Menu(Command::Tap("region"));
    let (x, y) = m.frame.as_ref().unwrap().center(tap).unwrap();
    m.input(f, Input::Down(x as u16, y as u16), 10).unwrap();
    push_telemetry(&mut m, f, receiver(2)).unwrap();
    push_telemetry(&mut m, f, receiver(1)).unwrap();
    assert_eq!(
        m.input(f, Input::Up(x as u16, y as u16), 100),
        Err(crate::home::STATE)
    );
    let pi = Act::Menu(Command::Tap("pi"));
    assert!(m.frame.as_ref().unwrap().center(pi).is_none());
    m.apply(pi, 0, 0);
    assert_eq!(take_action(&mut m, f), Ok(None));
    hit(&mut m, Act::SourceOff(2), 200);
    assert_eq!(
        take_action(&mut m, f),
        Ok(Some((AVH_ACT_SOURCE_OFF, 2, 101)))
    );
    push_telemetry(&mut m, f, receiver(0)).unwrap();
    assert!(m.frame.as_ref().unwrap().center(pi).is_some());
    assert_eq!(take_action(&mut m, f), Ok(None));
    m.apply(Act::Menu(Command::Open(View::Leaf("stations"))), 0, 0);
    let pty = Act::Menu(Command::Tap("pty"));
    assert!(m.frame.as_ref().unwrap().center(pty).is_none());
    m.apply(pty, 0, 0);
    assert_eq!(m.panel.menu.current(), Some(View::Leaf("stations")));
    assert_eq!(take_action(&mut m, f), Ok(None));
}

#[test]
fn radio_pty_discards_queued_commands_if_feedback_changes_before_dispatch() {
    let (mut m, mut t) = fm_tuner();
    let f = m.focus;
    t.radio_pty_mode = 145;
    t.radio_pty_group = 2;
    push_telemetry(&mut m, f, t).unwrap();
    hit(&mut m, button("pty_search"), 120);
    assert_eq!(m.native_actions.len(), 1);
    push_telemetry(
        &mut m,
        f,
        NativeTelemetry {
            radio_pty_group: 3,
            ..t
        },
    )
    .unwrap();
    push_telemetry(&mut m, f, t).unwrap();
    assert_eq!(take_action(&mut m, f), Ok(None));
}

#[test]
fn radio_pty_reports_only_a_search_that_ended_by_itself_on_the_same_station() {
    let done = button("pty_done");
    // (cancelled, station after the search, tuner settles through an unknown poll, notice)
    for (cancel, khz, unknown, notice) in [
        (false, 93300, false, true),
        (false, 93300, true, true),
        (false, 98300, false, false),
        (true, 93300, false, false),
    ] {
        for player in [false, true] {
            let (mut m, idle) = fm_tuner();
            let f = m.focus;
            let at = |mode, group| NativeTelemetry {
                radio_pty_mode: mode,
                radio_pty_group: group,
                ..idle
            };
            push_telemetry(&mut m, f, at(145, 2)).unwrap();
            hit(&mut m, button("pty_search"), 100);
            push_telemetry(&mut m, f, at(9, 2)).unwrap();
            assert!(m.frame.as_ref().unwrap().center(done).is_none());
            if player {
                m.input(f, Input::Back, 200).unwrap();
            }
            if cancel {
                hit(&mut m, button("pty_cancel"), 300);
            }
            while take_action(&mut m, f).unwrap().is_some() {}
            if unknown {
                let gap = NativeTelemetry {
                    radio_family: 0,
                    radio_subband: 0,
                    ..idle
                };
                push_telemetry(&mut m, f, gap).unwrap();
                assert!(m.frame.as_ref().unwrap().center(done).is_none());
            }
            let now = Now {
                khz,
                ..m.panel.now.unwrap()
            };
            m.playback(f, now).unwrap();
            push_telemetry(&mut m, f, idle).unwrap();
            let frame = m.frame.as_ref().unwrap();
            assert_eq!(frame.center(done).is_some(), notice);
            if !notice {
                continue;
            }
            assert_compact_frame_clean(frame, "pty-missed");
            if player {
                // Retuning settles it for good, also on the way back.
                for khz in [98300, 93300] {
                    m.playback(f, Now { khz, ..now }).unwrap();
                    assert!(m.frame.as_ref().unwrap().center(done).is_none());
                }
            } else {
                hit(&mut m, done, 900);
                assert!(m.frame.as_ref().unwrap().center(done).is_none());
            }
            assert_eq!(take_action(&mut m, f), Ok(None));
        }
    }
}
