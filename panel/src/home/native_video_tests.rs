use super::{push_telemetry, take_action};
use crate::{
    bridge::*,
    home::{
        tests::{assert_compact_frame_clean, hit, native_opened},
        Home,
    },
    menu::{Command, View},
    ui::{Act, Page},
};

fn disc() -> NativeTelemetry {
    NativeTelemetry {
        front_source: 6,
        top_window: 43,
        parking_brake: 2,
        cam_mode: 0,
        autoeq_status: 1,
        disc_avail: 1,
        disc_form: 10,
        disc_state: 7,
        dvd_aspect: 1,
        dvd_angle: 1,
        dvd_auto: 2,
        dvd_lang: [0x0514, 0x0618, 0x1412],
        photo_interval: 2,
        ..Default::default()
    }
}

fn open(id: &'static str) -> Home {
    let mut m = native_opened();
    let f = m.focus;
    m.apply(Act::Show(Page::Settings), 0, 0);
    m.apply(Act::Menu(Command::Open(View::Leaf(id))), 0, 0);
    push_telemetry(&mut m, f, disc()).unwrap();
    assert_eq!(take_action(&mut m, f), Ok(None));
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), id);
    m
}

#[test]
fn screen_fit_uses_the_active_player_and_never_a_saved_preview() {
    use crate::home::{Input, STATE};
    let tap = Act::Menu(Command::Tap("zoom"));
    for (page, front, form, group, index, expected) in [
        ("screen", 6, 10, 1, 0, 2),
        ("photos", 16, 8, 2, 3, 7),
        ("screen", 16, 17, 1, 2, 3),
        ("photos", 13, 0, 1, 2, 3),
        ("screen", 14, 0, 1, 0, 2),
    ] {
        let mut m = open(page);
        let f = m.focus;
        let stamp = u32::from_le_bytes([1, group, form, front]);
        let t = NativeTelemetry {
            front_source: front,
            screen_fit: stamp,
            ..disc()
        };
        assert!(m.frame.as_ref().unwrap().center(tap).is_none());
        push_telemetry(&mut m, f, t).unwrap();
        let original = m.snapshot().unwrap();
        hit(&mut m, tap, 100);
        assert_compact_frame_clean(m.frame.as_ref().unwrap(), "screen fit");
        assert_eq!(m.status().detail, 26);
        let unsupported = Command::Choose("zoom", if group == 1 { 3 } else { 0 });
        assert!(m
            .frame
            .as_ref()
            .unwrap()
            .center(Act::Menu(unsupported))
            .is_none());
        assert_eq!(m.panel.video_request(unsupported), None);
        let target = Act::Menu(Command::Choose("zoom", index));
        let (x, y) = m.frame.as_ref().unwrap().center(target).unwrap();
        m.input(f, Input::Down(x as u16, y as u16), 200).unwrap();
        push_telemetry(&mut m, f, NativeTelemetry { screen_fit: 0, ..t }).unwrap();
        assert_eq!(m.input(f, Input::Up(x as u16, y as u16), 260), Err(STATE));
        assert_eq!(take_action(&mut m, f), Ok(None));
        push_telemetry(&mut m, f, t).unwrap();
        hit(&mut m, target, 500);
        assert_eq!(
            take_action(&mut m, f),
            Ok(Some((AVH_ACT_SCREEN_FIT, expected, stamp as i32)))
        );
        assert_eq!(take_action(&mut m, f), Ok(None));
        assert_eq!(m.panel.telemetry.as_ref(), Some(&t));
        assert_eq!(m.snapshot().unwrap(), original);
        hit(&mut m, tap, 700);
        hit(&mut m, target, 900);
        push_telemetry(
            &mut m,
            f,
            NativeTelemetry {
                parking_brake: 1,
                ..t
            },
        )
        .unwrap();
        assert_eq!(take_action(&mut m, f), Ok(None));
    }
}

#[test]
fn disc_and_slideshow_changes_are_explicit_and_wait_for_feedback() {
    for (page, id, index, op, value, expected) in [
        ("dvd", "aspect", 2, AVH_ACT_DVD_ASPECT, 3, 1),
        ("dvd", "angle", -1, AVH_ACT_DVD_ANGLE, 2, 1),
        ("dvd", "auto_dvd", -1, AVH_ACT_DVD_AUTO, 1, 2),
        ("photos", "interval", 3, AVH_ACT_PHOTO_INTERVAL, 4, 2),
        (
            "languages",
            "subtitles",
            1,
            AVH_ACT_DVD_SUBTITLE,
            0x0618,
            0x0514,
        ),
        ("languages", "dub", 8, AVH_ACT_DVD_AUDIO, 0x0920, 0x0618),
        (
            "languages",
            "dvd_menu",
            12,
            AVH_ACT_DVD_MENU,
            0x0809,
            0x1412,
        ),
    ] {
        let mut m = open(page);
        let f = m.focus;
        let saved = m.snapshot().unwrap();
        hit(&mut m, Act::Menu(Command::Tap(id)), 100);
        if index >= 0 {
            assert_compact_frame_clean(m.frame.as_ref().unwrap(), id);
            assert_eq!(take_action(&mut m, f), Ok(None));
            hit(&mut m, Act::Menu(Command::Choose(id, index)), 220);
        }
        let stamp = expected | (6 << 16) | if id != "interval" { 10 << 24 } else { 0 };
        assert_eq!(take_action(&mut m, f), Ok(Some((op, value, stamp))), "{id}");
        assert_eq!(take_action(&mut m, f), Ok(None));
        assert_eq!(
            m.snapshot().unwrap(),
            saved,
            "local profile changed for {id}"
        );
        assert_eq!(m.panel.telemetry, Some(disc()));
        assert_eq!(m.panel.menu.current(), Some(View::Leaf(page)));
    }
}

#[test]
fn other_language_uses_valid_bcd_and_never_recalls_a_previous_discs_digits() {
    let mut m = open("languages");
    let f = m.focus;
    hit(&mut m, Act::Menu(Command::Tap("dub")), 80);
    hit(&mut m, Act::Menu(Command::Choose("dub", 14)), 160);
    assert_eq!(m.panel.menu.current(), Some(View::Code("code_1")));
    assert_eq!(take_action(&mut m, f), Ok(None));
    let apply = Act::Menu(Command::AcceptCode("code_1"));
    for (i, d) in [2, 7, 0, 0].into_iter().enumerate() {
        hit(&mut m, Act::Menu(Command::Digit(d)), 250 + 60 * i as u32);
    }
    assert!(m.frame.as_ref().unwrap().center(apply).is_none());
    m.apply(apply, 0, 0);
    assert_eq!(take_action(&mut m, f), Ok(None));
    push_telemetry(
        &mut m,
        f,
        NativeTelemetry {
            disc_avail: 0,
            disc_state: 8,
            ..disc()
        },
    )
    .unwrap();
    push_telemetry(&mut m, f, disc()).unwrap();
    assert!(m.frame.as_ref().unwrap().center(apply).is_none());
    for (i, d) in [0, 1, 1, 8].into_iter().enumerate() {
        hit(&mut m, Act::Menu(Command::Digit(d)), 650 + 60 * i as u32);
    }
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "DVD language entry");
    hit(&mut m, apply, 1000);
    assert_eq!(
        take_action(&mut m, f),
        Ok(Some((AVH_ACT_DVD_AUDIO, 0x0118, 0x0a06_0618)))
    );
    assert_eq!(m.panel.menu.current(), Some(View::Leaf("languages")));
}

#[test]
fn stale_video_choices_cannot_change_playback() {
    let mut m = open("dvd");
    let f = m.focus;
    hit(&mut m, Act::Menu(Command::Tap("aspect")), 100);
    for blocked in [
        NativeTelemetry {
            parking_brake: 1,
            ..disc()
        },
        NativeTelemetry {
            front_source: 16,
            ..disc()
        },
        NativeTelemetry {
            disc_state: 8,
            ..disc()
        },
        NativeTelemetry {
            disc_state: 10,
            ..disc()
        },
        NativeTelemetry {
            disc_avail: 0,
            ..disc()
        },
        NativeTelemetry {
            dvd_aspect: 4,
            ..disc()
        },
        NativeTelemetry {
            autoeq_status: 3,
            ..disc()
        },
        NativeTelemetry {
            cam_mode: 2,
            ..disc()
        },
    ] {
        push_telemetry(&mut m, f, blocked).unwrap();
        let cmd = Act::Menu(Command::Choose("aspect", 1));
        assert!(m.frame.as_ref().unwrap().center(cmd).is_none());
        m.apply(cmd, 0, 0);
        assert_eq!(take_action(&mut m, f), Ok(None));
    }
}
