use super::*;
use crate::bridge::NativeTelemetry;

fn radio_player() -> Panel {
    let mut p = player(false);
    p.settings.mixer.choose_source(3);
    p.telemetry.as_mut().unwrap().front_source = 2;
    p.telemetry.as_mut().unwrap().top_window = 43;
    p.telemetry.as_mut().unwrap().cam_mode = 0;
    let n = p.now.as_mut().unwrap();
    n.source = 3;
    n.position_ms = 0;
    n.duration_ms = 0;
    n.khz = 98300;
    n.presets = [92100, 0, 94500, 0, 0, 106100];
    n.caps = media::STEP | media::SCAN | media::BAND | media::PRESETS | media::STORE_PRESET;
    p
}

#[test]
fn radio_program_type_updates_the_player_without_changing_preset_targets() {
    let mut p = radio_player();
    let n = p.now.as_mut().unwrap();
    n.title = [0; 96];
    n.title[..6].copy_from_slice(b"RED FM");
    n.artist = [0; 96];
    let before = p.render();
    let mut after = p.now.unwrap();
    after.artist[..4].copy_from_slice(b"Jazz");
    assert_eq!(radio_station(&after, "FM1"), "RED FM  ·  Jazz  ·  MHz");
    assert!(p.now.unwrap().same_controls(&after));
    p.now = Some(after);
    let frame = p.render();
    assert_ne!(before.p.pixels.data(), frame.p.pixels.data());
    assert_eq!(
        before.center(Act::Media(Recall(0))),
        frame.center(Act::Media(Recall(0)))
    );
    after.band = 3;
    assert_eq!(radio_station(&after, "AM"), "RED FM  ·  kHz");
}

#[test]
fn radio_presets_gate_recall_and_storage_independently() {
    let mut p = radio_player();
    let n = p.now.unwrap();
    assert!(n.valid());
    let frame = p.render();
    for slot in 0..6 {
        assert!(frame.center(Act::Media(Recall(slot))).is_some());
        assert_eq!(frame.center(Act::Media(Store(slot))), None);
        assert_eq!(n.command(Store(slot), 0), Some((14, slot.into())));
        assert_eq!(
            n.command(Recall(slot), 0),
            (n.presets[slot as usize] != 0).then_some((13, slot.into()))
        );
    }
    assert_eq!(n.command(Store(6), 0), None);
    assert_eq!(n.command(Store(255), 0), None);
    assert_eq!(p.now, Some(n));
    p.telemetry.as_mut().unwrap().front_source = 22;
    assert_eq!(p.render().center(Act::Media(Recall(0))), None);
    p.telemetry.as_mut().unwrap().front_source = 2;
    for change in 0..3 {
        let mut invalid = n;
        match change {
            0 => invalid.state = media::PAUSED,
            1 => invalid.caps &= !media::PRESETS,
            _ => invalid.source = 4,
        }
        assert!(!invalid.valid());
        assert_eq!(invalid.command(Store(0), 0), None);
    }
    p.now.as_mut().unwrap().caps &= !media::STORE_PRESET;
    let read_only = p.render();
    assert_eq!(p.now.unwrap().command(Store(0), 0), None);
    assert!(read_only.center(Act::Media(Recall(0))).is_some());
    assert_eq!(read_only.center(Act::Media(Recall(1))), None);
    assert_ne!(read_only.p.pixels.data(), frame.p.pixels.data());
}

#[test]
fn radio_tap_and_hold_commit_once_on_release_and_wait_for_readback() {
    use crate::home::{Home, Input, STATE, TRANSPORT};
    let mut m = Home::start(&[], 29_974_208, Some(false)).unwrap();
    m.acquire().unwrap();
    let focus = m.status().focus;
    let p = Panel {
        receiver_build: true,
        ..Default::default()
    };
    let (x, y) = p.render().center(Act::Source(3)).unwrap();
    m.input(focus, Input::Down(x as u16, y as u16), 1).unwrap();
    m.input(focus, Input::Up(x as u16, y as u16), 10).unwrap();
    let mut n = radio_player().now.unwrap();
    n.session = m.status().session;
    m.playback(focus, n).unwrap();
    let initial = m.snapshot().unwrap();
    let press = |m: &mut Home, x, start: u32, duration| {
        for (event, elapsed) in [
            (Input::Down(x, 337), 0),
            (Input::Move(x, 338), duration / 2),
        ] {
            assert_eq!(
                m.input(focus, event, start.wrapping_add(elapsed)).unwrap() & TRANSPORT,
                0
            );
        }
        let end = start.wrapping_add(duration);
        let flags = m.input(focus, Input::Up(x, 337), end).unwrap();
        let status = m.status();
        assert_eq!(m.input(focus, Input::Up(x, 337), end), Err(STATE));
        (flags & TRANSPORT, status.transport, status.argument)
    };
    assert_eq!(press(&mut m, 441, 20, 1999), (TRANSPORT, 13, 0));
    assert_eq!(press(&mut m, 592, 3000, 40), (0, 0, 0));
    assert_eq!(press(&mut m, 441, 4000, 2000), (TRANSPORT, 14, 0));
    assert_eq!(
        press(&mut m, 592, u32::MAX - 1000, 2001),
        (TRANSPORT, 14, 1)
    );
    assert_eq!(m.status().item, n.item);
    assert_eq!(m.snapshot().unwrap(), initial);

    // The held empty slot still cannot be recalled until the owner fills it.
    assert_eq!(press(&mut m, 592, 2000, 40), (0, 0, 0));
    n.presets[1] = n.khz;
    m.playback(focus, n).unwrap();
    assert_eq!(press(&mut m, 592, 3000, 40), (TRANSPORT, 13, 1));
    for change in 0..5 {
        let at = 4000 + change * 3000;
        m.input(focus, Input::Down(441, 337), at).unwrap();
        match change {
            0 => n.khz += 100,
            1 => n.band += 1,
            2 => n.presets[0] += 100,
            3 => n.caps &= !media::STORE_PRESET,
            _ => n.state = media::READY,
        }
        m.playback(focus, n).unwrap();
        assert_eq!(m.input(focus, Input::Up(441, 337), at + 2100), Err(STATE));
        assert_eq!(m.status().transport, 0);
    }
}

fn player(disc: bool) -> Panel {
    let mut panel = Panel {
        factory_home: true,
        receiver_build: true,
        page: Page::Player,
        disc_view: disc,
        telemetry: Some(NativeTelemetry {
            front_source: if disc { 6 } else { 16 },
            disc_avail: 1,
            disc_form: 3,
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
        (Act::BrowseMedia(true), 260, 430),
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
                Act::Media(_)
                    | Act::FolderStep(_)
                    | Act::BrowseMedia(_)
                    | Act::MediaList
                    | Act::OpenPioneerSource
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
            Act::Media(_)
                | Act::FolderStep(_)
                | Act::BrowseMedia(_)
                | Act::MediaList
                | Act::DiscOpen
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

#[test]
fn browse_and_back_are_local_and_steps_wait_for_receiver_metadata() {
    for disc in [false, true] {
        let mut panel = player(disc);
        let now = panel.now;
        let tel = panel.telemetry;
        let player_frame = panel.render();
        assert_eq!(
            player_frame.pick(543, 42),
            Some(if disc {
                Act::Pioneer
            } else {
                Act::OpenPioneerSource
            })
        );
        let open = player_frame.pick(260, 430).unwrap();
        assert_eq!(open, Act::BrowseMedia(true));
        panel.apply(open, 260);
        let before = panel.render();
        for (act, x, y) in [
            (Act::BrowseMedia(false), 140, 39),
            (Act::MediaList, 712, 39),
            (Act::FolderStep(-1), 172, 141),
            (Act::FolderStep(1), 748, 141),
            (Act::Media(Previous), 172, 285),
            (Act::Media(Next), 748, 285),
            (Act::Media(Pause), 712, 418),
        ] {
            assert_eq!(before.pick(x, y), Some(act));
            assert_eq!(before.center(act), Some((x, y)));
        }
        for (i, (r, _)) in before.hits.iter().enumerate() {
            assert!(r.0 >= 20 && r.1 >= 0 && r.0 + r.2 <= 820 && r.1 + r.3 <= 480);
            assert!(r.2 >= 54 && r.3 >= 56);
            for (b, _) in &before.hits[..i] {
                assert!(
                    r.0 + r.2 <= b.0 || b.0 + b.2 <= r.0 || r.1 + r.3 <= b.1 || b.1 + b.3 <= r.1
                );
            }
        }
        panel.apply(Act::FolderStep(1), 748);
        panel.apply(Act::Media(Next), 748);
        assert_eq!(panel.now, now);
        assert_eq!(panel.telemetry, tel);
        panel.telemetry.as_mut().unwrap().media_folder[..4].copy_from_slice(b"Jazz");
        let n = panel.now.as_mut().unwrap();
        n.item += 1;
        n.title[..6].copy_from_slice(b"Sunday");
        n.artist[..4].copy_from_slice(b"Luna");
        n.state = media::PAUSED;
        let after = panel.render();
        for rows in [128..176, 254..300, 303..337] {
            let span = rows.start * 840 * 4..rows.end * 840 * 4;
            assert!(before.p.pixels.data()[span.clone()] != after.p.pixels.data()[span]);
        }
        assert_eq!(after.pick(712, 418), Some(Act::Media(Play)));
        panel.apply(Act::BrowseMedia(false), 140);
        assert_eq!(panel.page, Page::Player);
        assert_eq!(panel.disc_view, disc);
        assert_eq!(panel.now.unwrap().item, now.unwrap().item + 1);
        assert_eq!(panel.render().pick(260, 430), Some(open));
        panel.apply(open, 260);
        panel.apply(Act::Show(Page::Home), 58);
        assert!(!panel.media_browser);
    }
}

#[test]
fn browser_never_retains_targets_on_mismatched_or_interrupted_routes() {
    for disc in [false, true] {
        let mut base = player(disc);
        base.apply(Act::BrowseMedia(true), 260);
        assert!(base.media_browser);
        for change in 0..9 {
            let mut p = base.clone();
            match change {
                0 => p.telemetry = None,
                1 => p.telemetry.as_mut().unwrap().front_source = if disc { 16 } else { 6 },
                2 => p.telemetry.as_mut().unwrap().front_source = 7,
                3 => p.telemetry.as_mut().unwrap().ext_mode = 4,
                4 => p.telemetry.as_mut().unwrap().bt_hfp_state = 2,
                5 if disc => p.telemetry.as_mut().unwrap().disc_state = 8,
                5 => p.telemetry.as_mut().unwrap().usb_dev_type = 5,
                6 => p.now = None,
                7 => p.now.as_mut().unwrap().state = 0,
                _ => p.now.as_mut().unwrap().caps = 0,
            }
            let frame = p.render();
            assert!(
                frame.hits.iter().all(|(_, act)| !matches!(
                    act,
                    Act::Media(_) | Act::BrowseMedia(_) | Act::FolderStep(_) | Act::MediaList
                )),
                "disc={disc}, change={change}"
            );
            p.apply(Act::BrowseMedia(true), 260);
            assert!(!p.media_browser);
        }
    }
}

#[test]
fn audio_cd_has_tracks_only_and_browsing_obeys_skip_and_playback_capabilities() {
    for form in [2, 14] {
        let mut p = player(true);
        p.telemetry.as_mut().unwrap().disc_form = form;
        p.now.as_mut().unwrap().caps = media::SKIP;
        for open in [false, true] {
            p.apply(Act::BrowseMedia(open), 260);
            let f = p.render();
            assert_eq!(p.media_browser, open);
            assert!(f.center(Act::Media(Next)).is_some());
            assert!(f.center(Act::Media(Previous)).is_some());
            assert_eq!(f.center(Act::MediaList).is_some(), open);
            assert!(f
                .hits
                .iter()
                .all(|(_, act)| !matches!(act, Act::FolderStep(_) | Act::Media(Play | Pause))));
        }
        p.now.as_mut().unwrap().caps = media::PLAYBACK;
        let f = p.render();
        assert!(f.center(Act::Media(Pause)).is_some());
        assert!(f.center(Act::BrowseMedia(true)).is_none());
    }
}

#[test]
fn loading_and_dvd_menu_states_do_not_offer_audio_browsing() {
    for (form, state) in [(3, 0), (3, 2), (3, 10), (3, 13), (10, 3), (11, 6)] {
        let mut p = player(true);
        let t = p.telemetry.as_mut().unwrap();
        t.disc_form = form;
        t.disc_state = state;
        p.apply(Act::BrowseMedia(true), 260);
        assert!(!p.media_browser);
        assert!(p.render().hits.iter().all(|(_, act)| !matches!(
            act,
            Act::BrowseMedia(_) | Act::FolderStep(_) | Act::MediaList
        )));
    }
}
