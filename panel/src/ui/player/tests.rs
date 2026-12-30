use super::*;
use crate::bridge::NativeTelemetry;

fn player(disc: bool) -> Panel {
    let mut panel = Panel {
        factory_home: true,
        receiver_build: true,
        page: Page::Player,
        disc_view: disc,
        telemetry: Some(NativeTelemetry {
            front_source: if disc { 6 } else { 16 },
            disc_avail: 1,
            disc_form: 2,
            disc_state: 3,
            media_repeat: 4,
            ..Default::default()
        }),
        now: Some(Now {
            session: 1,
            source: 4,
            item: 7,
            state: media::PLAYING,
            caps: media::PLAYBACK | media::SKIP | media::SHUFFLE | media::REPEAT,
            modes: 0,
            position_ms: if disc { 0 } else { 12_000 },
            duration_ms: if disc { 0 } else { 180_000 },
            band: 0,
            khz: 0,
            presets: [0; 6],
            title: [0; 96],
            artist: [0; 96],
        }),
        ..Default::default()
    };
    panel.settings.mixer.choose_source(4);
    panel
}

#[test]
fn disc_uses_shared_player_targets_but_never_selects_usb() {
    let mut panel = player(true);
    let frame = panel.render();
    for (act, x, y) in [
        (Act::Pioneer, 547, 39),
        (Act::OpenSourceSetting("dvd"), 721, 39),
        (Act::Media(Previous), 476, 330),
        (Act::Media(Pause), 620, 330),
        (Act::Media(Next), 764, 330),
        (Act::Media(Shuffle), 550, 437),
        (Act::Media(Repeat), 690, 437),
        (Act::FolderStep(-1), 152, 430),
        (Act::MediaList, 260, 430),
        (Act::FolderStep(1), 368, 430),
    ] {
        assert_eq!(frame.pick(x, y), Some(act));
    }
    assert_eq!(frame.center(Act::Media(Seek)), None);

    let now = panel.now.as_mut().unwrap();
    now.state = media::PAUSED;
    now.caps = media::PLAYBACK;
    let frame = panel.render();
    assert_eq!(frame.pick(620, 330), Some(Act::Media(Play)));
    for control in [Pause, Previous, Next, Shuffle, Repeat, Seek] {
        assert_eq!(frame.center(Act::Media(control)), None);
    }

    panel.now.as_mut().unwrap().caps = 0;
    let frame = panel.render();
    assert_eq!(frame.center(Act::Media(Play)), None);
    assert_eq!(frame.center(Act::OpenPioneerSource), None);
    assert_eq!(frame.center(Act::Source(4)), None);
}

#[test]
fn pending_switch_never_controls_the_other_device_in_slot_four() {
    for disc in [true, false] {
        let mut panel = player(disc);
        panel.telemetry.as_mut().unwrap().front_source = if disc { 16 } else { 6 };
        for report in [panel.now, None] {
            panel.now = report;
            let frame = panel.render();
            assert!(frame.hits.iter().all(|(_, act)| !matches!(
                act,
                Act::Media(_) | Act::FolderStep(_) | Act::MediaList | Act::OpenPioneerSource
            )));
            assert!(frame.center(Act::Pioneer).is_some());
            assert_eq!(frame.center(Act::DiscOpen).is_some(), disc);
        }
    }
}

#[test]
fn disc_eject_hides_stale_transport_and_folders() {
    let mut panel = player(true);
    for state in [8, 9, 19] {
        panel.telemetry.as_mut().unwrap().disc_state = state;
        let frame = panel.render();
        assert!(frame.hits.iter().all(|(_, act)| !matches!(
            act,
            Act::Media(_) | Act::FolderStep(_) | Act::MediaList | Act::DiscOpen
        )));
    }
}

#[test]
fn disc_and_usb_refresh_title_artist_folder_and_modes_in_place() {
    for disc in [true, false] {
        let mut panel = player(disc);
        let before = panel.render();
        let now = panel.now.as_mut().unwrap();
        now.title[..5].copy_from_slice(b"Night");
        now.artist[..4].copy_from_slice(b"Luna");
        now.modes = media::REPEAT | media::SHUFFLE;
        panel.telemetry.as_mut().unwrap().media_folder[..3].copy_from_slice(b"Mix");
        let after = panel.render();
        for Area(x, y, w, h) in [
            Area(SEEK_LEFT, 95, SEEK_WIDTH, 42),
            Area(SEEK_LEFT, 139, SEEK_WIDTH, 30),
            Area(128, 368, 264, 24),
            Area(486, 418, 128, 40),
            Area(626, 418, 128, 40),
        ] {
            assert!(
                (y..y + h).any(|row| {
                    let start = ((row * 840 + x) * 4) as usize;
                    let range = start..start + w as usize * 4;
                    before.p.pixels.data()[range.clone()] != after.p.pixels.data()[range]
                }),
                "disc={disc}, unchanged region at {x},{y}"
            );
        }
        assert_eq!(before.hits, after.hits);
        assert_eq!(after.center(Act::Media(Seek)), None);
    }
}
