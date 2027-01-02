//! Partial repaints must leave the same pixels and controls as a whole page,
//! and report every pixel they changed.
use super::{abi::push_volume as volume, tests::*, *};
use crate::media::{Now, PAUSED, PLAYBACK, PLAYING, REPEAT, SEEK, SHUFFLE, SKIP};

const SCREEN: u32 = 840 * 480;

fn pixels(m: &Home) -> Vec<u8> {
    m.frame.as_ref().unwrap().p.pixels.data().to_vec()
}

fn expected(m: &Home) -> Frame {
    m.panel.preview(m.touch.preview())
}

/// Compare with a complete render and with the reported area. Returns the
/// percentage of the screen in that area.
fn check(m: &mut Home, before: &[u8], label: &str) -> u32 {
    let want = expected(m);
    let d = m.take_dirty(m.focus, m.generation).unwrap();
    let frame = m.frame.as_ref().unwrap();
    let now = frame.p.pixels.data();
    let at = |n: usize| (n / 4 % 840, n / 4 / 840);
    let wrong = now
        .iter()
        .zip(want.p.pixels.data())
        .position(|(a, b)| a != b);
    assert_eq!(wrong.map(at), None, "{label}: differs from a full render");
    assert_eq!(frame.hits, want.hits, "{label}");
    let missed = before.iter().zip(now).enumerate().find(|&(n, (a, b))| {
        let (x, y) = at(n);
        a != b
            && !d.rects().iter().any(|r| {
                (usize::from(r[0])..usize::from(r[2])).contains(&x)
                    && (usize::from(r[1])..usize::from(r[3])).contains(&y)
            })
    });
    assert_eq!(missed.map(|(n, _)| at(n)), None, "{label}: outside {d:?}");
    d.pixels() * 100 / SCREEN
}

fn text(s: &str) -> [u8; 96] {
    core::array::from_fn(|i| s.as_bytes().get(i).copied().unwrap_or(0))
}

fn track(m: &Home) -> Now {
    Now {
        session: m.status().session,
        source: 2,
        item: 1,
        state: PLAYING,
        caps: PLAYBACK | SKIP | SEEK | SHUFFLE | REPEAT,
        modes: 0,
        position_ms: 61_000,
        duration_ms: 175_000,
        band: 0,
        khz: 0,
        presets: [0; 6],
        title: text("Progress"),
        artist: text("Artist"),
    }
}

fn player(cover: bool) -> (Home, Now) {
    let mut m = native_opened();
    let f = m.focus;
    hit(&mut m, Act::Source(2), 10);
    m.anim_tick(f, 500).unwrap();
    let now = track(&m);
    m.playback(f, now).unwrap();
    if cover {
        let art: Vec<u8> = (0..crate::artwork::BYTES)
            .map(|i| (i * 37 + (i >> 6) * 11) as u8)
            .collect();
        m.cover(f, now.session, 1, &art).unwrap();
        for ms in (600..1000).step_by(50) {
            m.anim_tick(f, ms).unwrap();
        }
    }
    m.take_dirty(f, m.generation).unwrap();
    (m, now)
}

#[test]
fn a_new_playback_position_redraws_only_what_shows_it() {
    for cover in [false, true] {
        for contrast in [false, true] {
            // High contrast looks the same in both themes.
            for theme in 0..if contrast { 1 } else { 2 } {
                let (mut m, start) = player(cover);
                let f = m.focus;
                m.panel.settings.contrast = contrast;
                m.panel.settings.set("theme_mode", theme);
                for (state, caps, duration) in [
                    (PLAYING, start.caps, 175_000),
                    (PLAYING, start.caps & !SEEK, 175_000),
                    (PLAYING, 0, 175_000),
                    (PLAYING, start.caps & !SEEK, 0),
                    (PAUSED, start.caps, 175_000),
                    (PLAYING, start.caps, 7_500_000),
                ] {
                    let mut now = Now {
                        state,
                        caps,
                        duration_ms: duration,
                        position_ms: 0,
                        ..start
                    };
                    m.playback(f, now).unwrap();
                    m.paint();
                    m.take_dirty(f, m.generation).unwrap();
                    for position in [
                        0, 250, 1000, 2000, 3000, 59_750, 61_000, 120_000, 174_999, 175_000, 5_000,
                    ] {
                        if position > duration && duration != 0 {
                            continue;
                        }
                        let before = pixels(&m);
                        now.position_ms = position;
                        m.playback(f, now).unwrap();
                        let label = format!(
                            "cover={cover} state={state} caps={caps} {position}/{duration}"
                        );
                        let share = check(&mut m, &before, &label);
                        assert!(share <= 10, "{label}: {share}%");
                    }
                }
            }
        }
    }
}

#[test]
fn a_position_report_with_anything_else_repaints_the_page() {
    let (mut m, now) = player(true);
    let f = m.focus;
    for (i, new) in [
        Now {
            title: text("Another title"),
            ..now
        },
        Now {
            modes: SHUFFLE,
            ..now
        },
        Now {
            state: PAUSED,
            ..now
        },
        Now {
            duration_ms: 99_000,
            ..now
        },
    ]
    .into_iter()
    .enumerate()
    {
        let before = pixels(&m);
        m.playback(
            f,
            Now {
                position_ms: 70_000 + i as u32 * 1000,
                ..new
            },
        )
        .unwrap();
        check(&mut m, &before, &format!("report {i}"));
    }
    // An incoming call covers the player. Its screen must survive.
    m.panel.telemetry = Some(crate::bridge::NativeTelemetry {
        bt_hfp_state: 2,
        ..Default::default()
    });
    m.paint();
    let before = pixels(&m);
    m.playback(
        f,
        Now {
            position_ms: 90_000,
            ..now
        },
    )
    .unwrap();
    check(&mut m, &before, "call");
    // It ended, but the page is not painted again yet.
    m.panel.telemetry = None;
    let before = pixels(&m);
    m.playback(
        f,
        Now {
            position_ms: 91_000,
            ..now
        },
    )
    .unwrap();
    check(&mut m, &before, "after the call");
}

#[test]
fn new_artwork_resolves_inside_the_cover() {
    let (mut m, now) = player(false);
    let f = m.focus;
    let art: Vec<u8> = (0..crate::artwork::BYTES)
        .map(|i| (i * 91 + (i >> 5)) as u8)
        .collect();
    m.cover(f, now.session, 1, &art).unwrap();
    m.take_dirty(f, m.generation).unwrap();
    let mut steps = 0;
    for i in 0..24 {
        let (before, old) = (pixels(&m), m.generation);
        m.anim_tick(f, 600 + i * 17).unwrap();
        if m.generation == old {
            continue;
        }
        steps += 1;
        let share = check(&mut m, &before, &format!("step {i}"));
        assert!((1..=21).contains(&share), "step {i}: {share}%");
        // The position keeps moving meanwhile.
        let before = pixels(&m);
        m.playback(
            f,
            Now {
                position_ms: 62_000 + i * 1000,
                ..now
            },
        )
        .unwrap();
        assert!(check(&mut m, &before, "position") <= 10);
    }
    assert!(steps >= 5, "{steps} steps");
    assert!(!m.panel.motion.is_active());
}

#[test]
fn the_volume_overlay_touches_only_its_own_strip() {
    type Open = fn() -> Home;
    let pages: [(&str, Open); 6] = [
        ("home", native_opened),
        ("equalizer", || {
            let mut m = native_opened();
            m.input(m.focus, Input::Eq, 0).unwrap();
            m
        }),
        ("graphic equalizer", || {
            let mut m = native_opened();
            m.input(m.focus, Input::Eq, 0).unwrap();
            hit(&mut m, Act::ExpandEq(true), 20);
            m
        }),
        ("settings", || {
            let mut m = native_opened();
            m.input(m.focus, Input::Settings, 0).unwrap();
            m
        }),
        ("record", || player(false).0),
        ("cover", || player(true).0),
    ];
    for (name, page) in pages {
        let mut m = page();
        let f = m.focus;
        m.anim_tick(f, 5000).unwrap();
        m.take_dirty(f, m.generation).unwrap();
        let clean = pixels(&m);
        for (i, (vol, mute, show)) in [
            (12, 0, 1),
            (13, 0, 1),
            (13, 1, 1),
            (0, 2, 1),
            (40, 0, 1),
            (0xff, 0, 1),
            (40, 0, 0),
        ]
        .into_iter()
        .enumerate()
        {
            let before = pixels(&m);
            assert_eq!(volume(&mut m, f, vol, mute, show), Ok(FRAME));
            let share = check(&mut m, &before, &format!("{name} volume {i}"));
            assert!(
                share <= if show == 0 { 13 } else { 8 },
                "{name} {i}: {share}%"
            );
        }
        assert!(pixels(&m) == clean, "{name}");
    }
}

#[test]
fn hiding_the_overlay_catches_up_with_a_changed_page() {
    let mut m = native_opened();
    let f = m.focus;
    volume(&mut m, f, 12, 0, 1).unwrap();
    // A report that arrives while a finger is down is not painted yet.
    m.input(f, Input::Down(100, 478), 10).unwrap();
    m.panel.arranging = true;
    let before = pixels(&m);
    m.take_dirty(f, m.generation).unwrap();
    volume(&mut m, f, 12, 0, 0).unwrap();
    check(&mut m, &before, "arranging");
}

#[test]
fn taps_within_a_page_report_only_the_controls_that_changed() {
    let mut m = native_opened();
    let f = m.focus;
    m.anim_tick(f, 1).unwrap();
    m.input(f, Input::Light, 10).unwrap();
    m.anim_tick(f, 500).unwrap();
    m.take_dirty(f, m.generation).unwrap();
    for (i, act) in [Act::LightStep(25), Act::LightStep(48), Act::LightStep(25)]
        .into_iter()
        .enumerate()
    {
        let at = 1000 * (i as u32 + 1);
        let (x, y) = m.frame.as_ref().unwrap().center(act).unwrap();
        let before = pixels(&m);
        m.input(f, Input::Down(x as u16, y as u16), at).unwrap();
        let down = m.take_dirty(f, m.generation).unwrap().pixels() * 100 / SCREEN;
        m.input(f, Input::Up(x as u16, y as u16), at + 30).unwrap();
        check_motion_pixels(&m);
        let up = m.take_dirty(f, m.generation).unwrap().pixels() * 100 / SCREEN;
        assert!(down <= 10 && up <= 45, "tap {i}: {down}% and {up}%");
        let before_tick = pixels(&m);
        assert!(before != before_tick);
        m.anim_tick(f, at + 60).unwrap();
        m.take_dirty(f, m.generation).unwrap();
        m.anim_tick(f, at + 500).unwrap();
        let before = pixels(&m);
        check(&mut m, &before, "settled");
    }
}

#[test]
fn a_held_band_reports_its_neighborhood_in_both_equalizers() {
    for expanded in [false, true] {
        let mut m = native_opened();
        let f = m.focus;
        m.panel.receiver_build = true;
        m.input(f, Input::Eq, 0).unwrap();
        if expanded {
            hit(&mut m, Act::ExpandEq(true), 20);
        }
        m.anim_tick(f, 900).unwrap();
        for band in [0, 1, 6, 12] {
            let at = 1000 + band as u32 * 1000;
            let (x, y) = m.frame.as_ref().unwrap().center(Act::Band(band)).unwrap();
            m.input(f, Input::Down(x as u16, y as u16), at).unwrap();
            let moves = [-20, -40, -90, -96, -60, 0, 30, 96, 90, 8];
            for (i, dy) in moves.into_iter().enumerate() {
                let before = pixels(&m);
                m.take_dirty(f, m.generation).unwrap();
                let y = (y + dy).clamp(20, 460) as u16;
                m.input(f, Input::Move(x as u16, y), at + 40 * (i as u32 + 1))
                    .unwrap();
                let share = check(&mut m, &before, &format!("band {band} move {i} {expanded}"));
                if i > 0 {
                    assert!(share <= 25, "band {band} move {i} {expanded}: {share}%");
                }
            }
            m.input(f, Input::Cancel, at + 600).unwrap();
        }
    }
}
