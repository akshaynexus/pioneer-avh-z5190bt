use super::{
    tests::{hit, native_opened},
    *,
};
use crate::{
    bridge::NativeTelemetry,
    media::{self, Now, Transport::*},
};

fn tuner() -> Home {
    let mut home = native_opened();
    hit(&mut home, Act::Source(3), 1);
    home.panel.telemetry = Some(NativeTelemetry {
        front_source: 2,
        top_window: 43,
        cam_mode: 0,
        ..Default::default()
    });
    home.front_baseline = Some(2);
    home.playback(
        home.focus,
        Now {
            session: home.session,
            source: 3,
            item: 500,
            state: media::PLAYING,
            caps: media::BAND | media::PRESETS | media::STORE_PRESET | media::BEST_STATIONS,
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
    home
}

fn open_review(home: &mut Home, time: u32) -> Act {
    let view = home.panel.radio_review().unwrap();
    let open = Act::Menu(Command::Open(view));
    assert_eq!(hit(home, open, time), FRAME);
    assert_eq!(home.panel.menu.current(), Some(view));
    assert_eq!(home.status().transport, 0);
    open
}

#[test]
fn radio_bsm_requires_a_fresh_review_for_each_start_and_stop() {
    let mut home = tuner();
    let focus = home.focus;
    let initial = home.snapshot().unwrap();
    let station = home.panel.now.unwrap();
    let start = Act::Media(BestStations);
    let stop = Act::Media(CancelBestStations);
    assert_eq!(
        hit(&mut home, Act::OpenSourceSetting("stations"), 20),
        FRAME
    );
    assert_eq!(home.apply_at(start, 0, 0, Some(40)), 0);
    assert_eq!(hit(&mut home, Act::Media(Band), 60), FRAME | TRANSPORT);
    assert_eq!(home.command, (12, 2));
    assert_eq!(home.panel.now, Some(station));
    open_review(&mut home, 100);
    assert_eq!(home.input(focus, Input::Back, 140), Ok(FRAME));
    assert_eq!(home.command, (0, 0));
    open_review(&mut home, 180);
    assert_eq!(home.frame.as_ref().unwrap().center(stop), None);
    assert_eq!(hit(&mut home, start, 220), FRAME | TRANSPORT);
    assert_eq!(home.command, (15, 0));
    assert_eq!(home.status().item, station.item);
    assert_eq!(home.panel.menu.current(), Some(View::Leaf("stations")));
    assert_eq!(home.frame.as_ref().unwrap().center(start), None);
    assert_eq!(home.panel.now, Some(station));
    let scan = Now {
        state: media::READY,
        caps: media::CANCEL_BEST_STATIONS,
        khz: 0,
        presets: [0; 6],
        item: 501,
        ..station
    };
    assert_eq!(home.playback(focus, scan), Ok(FRAME));
    assert_eq!(home.frame.as_ref().unwrap().center(Act::Media(Band)), None);
    assert_eq!(home.apply_at(stop, 0, 0, Some(260)), 0);
    open_review(&mut home, 300);
    assert_eq!(home.frame.as_ref().unwrap().center(start), None);
    assert_eq!(hit(&mut home, stop, 340), FRAME | TRANSPORT);
    assert_eq!(home.command, (16, 0));
    assert_eq!(home.panel.now, Some(scan));
    open_review(&mut home, 380);
    assert_eq!(home.playback(focus, station), Ok(FRAME));
    assert_eq!(home.panel.menu.current(), Some(View::Leaf("stations")));
    assert_eq!(home.apply_at(stop, 0, 0, Some(420)), 0);
    assert_eq!(home.command, (0, 0));
    assert_eq!(home.snapshot().unwrap(), initial);
}

#[test]
fn radio_review_drops_a_held_confirmation_when_its_station_or_route_changes() {
    let mut home = tuner();
    let focus = home.focus;
    let initial = home.panel.now.unwrap();
    let mut station = initial;
    let live = home.panel.telemetry.unwrap();
    hit(&mut home, Act::OpenSourceSetting("stations"), 20);
    let start = Act::Media(BestStations);
    for change in 0..5 {
        let time = 100 + 300 * change;
        open_review(&mut home, time);
        let (x, y) = home.frame.as_ref().unwrap().center(start).unwrap();
        let (x, y) = (x as u16, y as u16);
        home.input(focus, Input::Down(x, y), time + 60).unwrap();
        match change {
            0 => station.item += 1,
            1 => station.band += 1,
            2 => station.khz += 100,
            3 => station.presets[4] = 103100,
            _ => station.caps &= !media::BEST_STATIONS,
        }
        assert_eq!(home.playback(focus, station), Ok(FRAME));
        assert_eq!(home.input(focus, Input::Up(x, y), time + 120), Err(STATE));
        assert_eq!(home.panel.menu.current(), Some(View::Leaf("stations")));
        assert_eq!(home.command, (0, 0));
    }
    home.playback(focus, initial).unwrap();
    let stale = open_review(&mut home, 1800);
    for revoked in [
        NativeTelemetry {
            ext_mode: 2,
            ..live
        },
        NativeTelemetry {
            top_window: 17,
            ..live
        },
        NativeTelemetry {
            bt_hfp_state: 2,
            ..live
        },
        NativeTelemetry {
            cam_mode: 1,
            ..live
        },
        NativeTelemetry {
            proj_audio_focus: crate::bridge::AVH_PROJ_AA_CALL,
            ..live
        },
        NativeTelemetry {
            front_source: 22,
            ..live
        },
    ] {
        home.panel.telemetry = Some(revoked);
        home.follow_front(&revoked);
        assert_eq!(home.panel.menu.current(), Some(View::Leaf("stations")));
        assert_eq!(home.panel.radio_review(), None);
        assert_eq!(home.apply_at(stale, 0, 0, Some(1900)), 0);
        assert_eq!(home.apply_at(start, 0, 0, Some(1910)), 0);
        assert_eq!(home.command, (0, 0));
        home.panel.telemetry = Some(live);
        home.follow_front(&live);
        if revoked.front_source != 2 {
            assert_eq!(home.playback(focus, initial), Err(STALE));
            let next = Now {
                session: home.session,
                ..initial
            };
            home.playback(focus, next).unwrap();
            assert_eq!(home.apply_at(stale, 0, 0, Some(1930)), 0);
        }
        home.paint();
        open_review(&mut home, 2000);
    }
    home.release(focus).unwrap();
    assert_eq!(home.panel.menu.current(), Some(View::Leaf("stations")));
    home.acquire().unwrap();
    assert_eq!(home.apply_at(start, 0, 0, Some(2300)), 0);
    assert_eq!(home.command, (0, 0));
}

#[test]
fn radio_preset_save_requires_release_inside_the_original_target() {
    let mut home = tuner();
    let focus = home.focus;
    let live = home.panel.telemetry.unwrap();
    // Native tap tolerance reaches past the edge. A write requires release
    // strictly inside the original slot and an uninterrupted contact.
    for (down, mid, up) in [(507, 507, 513), (441, 592, 441)] {
        home.input(focus, Input::Down(down, 337), 10).unwrap();
        home.input(focus, Input::Move(mid, 337), 1010).unwrap();
        let flags = home.input(focus, Input::Up(up, 337), 2010).unwrap();
        assert_eq!(flags & TRANSPORT, 0);
        assert_eq!(home.command, (0, 0));
    }
    home.input(focus, Input::Down(441, 337), 3000).unwrap();
    home.input(focus, Input::Cancel, 5000).unwrap();
    assert_eq!(home.input(focus, Input::Up(441, 337), 5100), Err(STATE));
    home.input(focus, Input::Down(441, 337), 6000).unwrap();
    home.panel.telemetry = Some(NativeTelemetry {
        front_source: 22,
        ..live
    });
    assert_eq!(
        home.input(focus, Input::Up(441, 337), 8000).unwrap() & TRANSPORT,
        0
    );
    assert_eq!(home.command, (0, 0));
    home.panel.telemetry = Some(live);
    home.paint();
    home.input(focus, Input::Down(441, 337), 9000).unwrap();
    assert_ne!(
        home.input(focus, Input::Up(441, 337), 11000).unwrap() & TRANSPORT,
        0
    );
    assert_eq!(home.command, (14, 0));
}
