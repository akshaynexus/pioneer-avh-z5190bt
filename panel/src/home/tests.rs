use super::*;
use crate::bridge::{
    AVH_ACT_BT_AUTOANSWER, AVH_ACT_BT_AUTOCONN, AVH_ACT_BT_CLEAR_MEM, AVH_ACT_BT_CONNECT,
    AVH_ACT_BT_DELETE, AVH_ACT_BT_DISCONNECT, AVH_ACT_BT_VISIBILITY,
};
use avh_state::catalog;
const NOW: u32 = 29_974_208;

fn opened() -> Home {
    let mut m = Home::start(&[], NOW, Some(false)).unwrap();
    m.acquire().unwrap();
    m
}
pub(super) fn hit(m: &mut Home, act: Act, ms: u32) -> i32 {
    let (x, y) = m
        .frame
        .as_ref()
        .unwrap()
        .center(act)
        .expect("missing action");
    let f = m.focus;
    m.input(f, Input::Down(x as u16, y as u16), ms).unwrap();
    m.input(f, Input::Up(x as u16, y as u16), ms.wrapping_add(10))
        .unwrap()
}
#[test]
fn day_colors_touch_edits_only_the_palette_and_resets_in_place() {
    use crate::ui::{DayTone, Knob};
    let mut m = native_opened();
    let focus = m.focus;
    let original = m.snapshot().unwrap();
    let brightness = m.status().brightness;
    hit(&mut m, Act::Show(Page::Light), 10);
    let reference = m.frame.as_ref().unwrap().p.pixels.data().to_vec();
    assert_eq!(hit(&mut m, Act::DayColors(true), 40), FRAME);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "Day colors");
    let colors = m.frame.as_ref().unwrap().p.t;
    for (i, tone) in [DayTone::Midtones, DayTone::Contrast, DayTone::Warmth]
        .into_iter()
        .enumerate()
    {
        let edit = Act::Adjust(Knob::DayTone(tone), 1);
        assert_eq!(hit(&mut m, edit, 100 + i as u32 * 50), FRAME | PROFILE);
    }
    assert_ne!(m.frame.as_ref().unwrap().p.t.hint, colors.hint);
    let slider = Act::Slide(Knob::DayTone(DayTone::Warmth));
    let (x, y) = m.frame.as_ref().unwrap().center(slider).unwrap();
    m.input(focus, Input::Down(x as u16, y as u16), 300)
        .unwrap();
    m.input(focus, Input::Move(640, y as u16), 320).unwrap();
    assert_eq!(m.panel.settings.day_colors.warmth, 1);
    assert_eq!(
        m.input(focus, Input::Up(640, y as u16), 350),
        Ok(FRAME | PROFILE)
    );
    assert_eq!(m.panel.settings.day_colors.warmth, 4);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "Warmest");
    assert_eq!(m.input(focus, Input::Back, 400), Ok(FRAME));
    assert!(!m.panel.day_colors_open);
    assert_ne!(m.frame.as_ref().unwrap().p.pixels.data(), reference);
    hit(&mut m, Act::DayColors(true), 500);
    assert_eq!(hit(&mut m, Act::ResetDayColors, 550), FRAME | PROFILE);
    hit(&mut m, Act::DayColors(false), 600);
    assert_eq!(m.frame.as_ref().unwrap().p.pixels.data(), reference);
    assert_eq!(m.snapshot().unwrap(), original);
    assert_eq!(m.status().brightness, brightness);
    assert!(m.native_actions.is_empty());
}

#[test]
fn native_return_control_needs_a_matching_grant_and_does_not_edit_preferences() {
    let mut m = opened();
    assert!(m.frame.as_ref().unwrap().center(Act::Pioneer).is_none());
    m.panel.factory_home = true;
    m.paint();
    let old = m.snapshot().unwrap();
    assert_eq!(
        m.frame.as_ref().unwrap().center(Act::Pioneer),
        Some((545, 42))
    );
    assert!(m.frame.as_ref().unwrap().center(Act::Clock).is_none());
    let f = m.focus;
    m.input(f, Input::Down(545, 42), 1).unwrap();
    m.release(f).unwrap();
    m.acquire().unwrap();
    assert_eq!(m.input(f, Input::Up(545, 42), 25), Err(STALE));
    assert_eq!(hit(&mut m, Act::Pioneer, 50), FACTORY);
    assert_eq!(m.snapshot().unwrap(), old);
    assert_eq!(m.wallpaper(&[0; 1]), Err(SPACE));
}

#[test]
fn navigation_survives_an_interruption_without_committing_input() {
    let mut m = opened();
    let f = m.focus;
    let old = m.snapshot().unwrap();
    assert!(m.panel.settings.dark());
    assert_eq!(m.status().brightness, 100);
    assert_eq!(m.input(f, Input::Eq, 0), Ok(FRAME));
    m.input(f, Input::Down(128, 141), 10).unwrap();
    assert_eq!(m.input(f, Input::Move(128, 110), 25), Ok(FRAME));
    assert_eq!(m.snapshot().unwrap(), old);
    let frame = m.generation;
    m.release(f).unwrap();
    assert_eq!(m.status().frame, 0);
    assert!(m.frame.is_none());
    m.acquire().unwrap();
    assert_ne!(f, m.focus);
    assert_eq!(m.input(f, Input::Up(128, 110), 50), Err(STALE));
    assert_eq!(m.input(m.focus, Input::Up(128, 110), 50), Err(STATE));
    assert_eq!(m.copy_frame(f, frame, &mut [], 0, Format::Rgba), Err(STALE));
    assert_eq!(m.snapshot().unwrap(), old);
}
#[test]
fn sweep_is_relative_jitter_safe_and_undoable() {
    let mut m = opened();
    let f = m.focus;
    m.input(f, Input::Eq, 0).unwrap();
    m.input(f, Input::Down(240, 140), 10).unwrap();
    m.input(f, Input::Up(238, 134), 20).unwrap();
    assert_eq!(m.panel.band, 2);
    assert_eq!(m.panel.settings.mixer.gain(2), 0);
    m.input(f, Input::Down(240, 140), 30).unwrap();
    m.input(f, Input::Move(280, 116), 34).unwrap();
    m.input(f, Input::Up(240, 99), 40).unwrap();
    assert_eq!(m.panel.settings.mixer.gain(2), 0);
    for band in 0..13 {
        let x = 128 + 56 * band;
        let drag = |m: &mut Home, from, to| {
            let before = m.revision;
            m.input(f, Input::Down(x, from), u32::MAX - 16).unwrap();
            m.input(f, Input::Move(x + 4, to), 5).unwrap();
            assert_eq!(m.revision, before);
            let flags = m.input(f, Input::Up(x, to), 30).unwrap();
            assert_eq!(flags, FRAME | PROFILE | SOUND);
        };
        drag(&mut m, 141, 109);
        assert_eq!(m.panel.settings.mixer.gain(band as usize), 8);
        drag(&mut m, 110, 92);
        assert_eq!(m.panel.settings.mixer.gain(band as usize), 12);
        hit(&mut m, Act::Undo, 200);
        assert_eq!(m.panel.settings.mixer.gain(band as usize), 8);
        drag(&mut m, 112, 210);
        assert_eq!(m.panel.settings.mixer.gain(band as usize), -12);
    }
}
#[test]
fn contact_stale_timeout_and_bounce_cross_tick_wrap() {
    let mut m = opened();
    m.panel.settings.set("debounce", 3);
    let f = m.focus;
    hit(&mut m, Act::Show(Page::Eq), 1);
    let plus = Act::Adjust(crate::ui::Knob::Equalize(0, 3), 1);
    hit(&mut m, plus, u32::MAX - 60);
    hit(&mut m, plus, 45);
    assert_eq!(m.panel.settings.mixer.gain(0), 2);
    hit(&mut m, plus, 350);
    assert_eq!(m.panel.settings.mixer.gain(0), 4);
    m.input(f, Input::Down(240, 140), 520).unwrap();
    assert_eq!(m.input(f, Input::Up(240, 116), 4020), Err(STATE));
    assert_eq!(m.panel.settings.mixer.gain(2), 4);
}
#[test]
fn profile_time_and_phone_feedback_are_external() {
    assert!(matches!(Home::start(b"{", NOW, None), Err(BAD_PROFILE)));
    assert!(matches!(Home::start(&[], u32::MAX, None), Err(INVALID)));
    let mut s = Settings::default();
    s.set("trigger", 2);
    let mut m = Home::start(&s.encode().unwrap(), NOW, Some(false)).unwrap();
    assert_eq!(m.clock(NOW, Some(true)), Ok(PROFILE | LIGHT));
    assert_eq!(m.status().night, 1);
    m.acquire().unwrap();
    hit(&mut m, Act::Source(0), 1);
    assert!(m.panel.connection.is_none());
    assert_eq!(
        m.phone(Some(Status::decode([1, 1, 0, 0, 0]).unwrap())),
        FRAME
    );
    assert_eq!(
        hit(&mut m, Act::Allow(Mode::Apple, true), 200),
        FRAME | POLICY
    );
    assert_eq!(m.status().policy, 257);
    assert!(!m.panel.connection.unwrap().allowed(Mode::Apple));
    m.phone(Some(Status::decode([1, 1, 1, 0, 0]).unwrap()));
    assert_eq!(m.status().policy, 0);
    assert!(m.panel.connection.unwrap().allowed(Mode::Apple));
}
#[test]
fn every_category_and_choice_uses_actual_touch_hitboxes() {
    let mut m = opened();
    let mut choices = 0;
    let mut pages = 0;
    for (i, cat) in catalog::groups().iter().enumerate() {
        hit(&mut m, Act::Show(Page::Settings), 10);
        hit(&mut m, Act::Menu(Command::Open(View::Category(i))), 40);
        for p in cat.sections {
            hit(&mut m, Act::Menu(Command::Open(View::Leaf(p.id))), 70);
            pages += 1;
            let legacy_page = if p.id == "music_filters" {
                65
            } else if pages > 12 {
                pages - 1
            } else {
                pages
            };
            assert_eq!(m.status().detail, legacy_page);
            for r in p.rows {
                if r.kind != catalog::Kind::Choice && !matches!(r.id, "recipe" | "slot") {
                    continue;
                }
                hit(&mut m, Act::Menu(Command::Tap(r.id)), 100);
                assert_eq!(m.panel.menu.current(), Some(View::Choices(r.id)));
                choices += 1;
                assert!(m
                    .frame
                    .as_ref()
                    .unwrap()
                    .center(Act::Menu(Command::Choose(r.id, 0)))
                    .is_some());
                hit(&mut m, Act::Menu(Command::Back), 120);
            }
            hit(&mut m, Act::Menu(Command::Back), 140);
        }
    }
    assert_eq!((pages, choices), (65, 79));
}
#[test]
fn bad_input_cancels_the_visible_preview_without_changing_eq() {
    let mut m = opened();
    let f = m.focus;
    m.input(f, Input::Eq, 0).unwrap();
    let profile = m.snapshot().unwrap();
    let original = m.frame.as_ref().unwrap().p.pixels.data().to_vec();
    m.input(f, Input::Down(240, 141), 1).unwrap();
    assert_eq!(m.input(f, Input::Move(240, 109), 18), Ok(FRAME));
    assert_ne!(m.frame.as_ref().unwrap().p.pixels.data(), original);
    assert_eq!(m.input(f, Input::Move(840, 109), 30), Err(INVALID));
    assert_eq!(m.input(f, Input::Cancel, 35), Ok(FRAME));
    assert_eq!(m.frame.as_ref().unwrap().p.pixels.data(), original);
    assert_eq!(m.snapshot().unwrap(), profile);
    assert_eq!(m.input(f, Input::Cancel, 39), Ok(0));
}
#[test]
fn sunlight_is_reversible_and_never_substitutes_for_measurement() {
    let mut m = opened();
    let f = m.focus;
    m.panel.settings.set_step(17);
    let state = m.snapshot().unwrap();
    let light = m.status().brightness;
    let original = m.revision;
    hit(&mut m, Act::Show(Page::Light), 1);
    assert_eq!(hit(&mut m, Act::Sunlight, 80), FRAME | LIGHT);
    assert_eq!((m.status().brightness, m.status().dark), (100, 0));
    assert_eq!(m.display(f, 101, 20000), Err(INVALID));
    assert_eq!(m.display(f, 71, 59940), Ok(FRAME));
    assert_eq!(m.panel.reported_light, Some(71));
    assert_eq!(m.panel.refresh_millihz, Some(59940));
    assert_eq!(m.status().brightness, 100);
    assert_eq!(m.clock(NOW, Some(true)), Ok(LIGHT | FRAME));
    assert_eq!((m.status().brightness, m.status().dark), (light, 1));
    assert_eq!(m.frame.as_ref().unwrap().center(Act::Sunlight), None);
    assert_eq!(m.revision, original);
    assert_eq!(m.snapshot().unwrap(), state);
    m.release(f).unwrap();
    assert_eq!(m.display(f, 100, 0), Err(STALE));
    assert_eq!(m.panel.reported_light, None);
    assert_eq!(m.panel.refresh_millihz, None);
    m.acquire().unwrap();
    m.clock(NOW, Some(false)).unwrap();
    hit(&mut m, Act::Sunlight, 100);
    hit(&mut m, Act::Adjust(crate::ui::Knob::Light, -1), 300);
    assert_eq!(m.panel.settings.step(), 47);
    assert!(!m.panel.sunlight);
}
#[test]
fn reject_unknown_transport_and_late_metadata_but_keep_live_dragging() {
    use crate::media::*;
    let mut m = opened();
    let f = m.focus;
    assert_ne!(hit(&mut m, Act::Source(2), 20) & SOURCE, 0);
    let initial = m.snapshot().unwrap();
    let mut track = Now {
        session: m.session,
        source: 2,
        item: 3,
        state: PLAYING,
        caps: SEEK | PLAYBACK,
        modes: 0,
        position_ms: 1100,
        duration_ms: 180000,
        band: 0,
        khz: 0,
        presets: [0; 6],
        title: [0; 96],
        artist: [0; 96],
    };
    assert_eq!(
        m.playback(
            f,
            Now {
                caps: SCAN,
                ..track
            }
        ),
        Err(INVALID)
    );
    assert_eq!(
        m.playback(
            f,
            Now {
                duration_ms: 0,
                ..track
            }
        ),
        Err(INVALID)
    );
    assert_eq!(
        m.playback(
            f,
            Now {
                title: [0xff; 96],
                ..track
            }
        ),
        Err(INVALID)
    );
    assert_eq!(
        m.playback(
            f,
            Now {
                position_ms: 180100,
                ..track
            }
        ),
        Err(INVALID)
    );
    assert_eq!(m.playback(f, Now { source: 4, ..track }), Err(STALE));
    assert_eq!(m.playback(f, track), Ok(FRAME));
    assert!(m
        .frame
        .as_ref()
        .unwrap()
        .center(Act::Media(Transport::Next))
        .is_none());
    m.input(f, Input::Down(456, 224), 300).unwrap();
    m.input(f, Input::Move(658, 224), 330).unwrap();
    track.position_ms = 2400;
    m.playback(f, track).unwrap();
    assert_eq!(m.input(f, Input::Up(620, 224), 390), Ok(TRANSPORT | FRAME));
    assert_eq!(m.command, (5, 90000));
    assert_eq!(m.panel.now.unwrap().position_ms, 2400);
    assert_eq!(m.snapshot().unwrap(), initial);
    m.input(f, Input::Home, 500).unwrap();
    hit(&mut m, Act::Source(2), 600);
    assert_ne!(track.session, m.session);
    assert_eq!(m.playback(f, track), Err(STALE));
    assert_eq!(m.panel.now, None);
    m.release(f).unwrap();
    assert_ne!(m.acquire().unwrap() & QUERY, 0);
    assert_eq!(m.playback(f, track), Err(STALE));
}
#[test]
fn disabled_source_opens_its_setting_without_requesting_playback() {
    let mut m = opened();
    m.panel.settings.set("aux", 0);
    let initial = m.snapshot().unwrap();
    assert_eq!(hit(&mut m, Act::Source(5), 10), FRAME);
    assert_eq!(m.status().page, 4);
    assert_eq!(m.panel.menu.current(), Some(View::Leaf("input")));
    assert_eq!(m.snapshot().unwrap(), initial);
    hit(&mut m, Act::Menu(Command::Tap("aux")), 90);
    hit(&mut m, Act::Show(Page::Home), 160);
    assert_ne!(hit(&mut m, Act::Source(5), 200) & SOURCE, 0);
    hit(&mut m, Act::OpenSourceSetting("input"), 230);
    hit(&mut m, Act::Menu(Command::Tap("aux")), 290);
    assert_eq!(m.session, 0);
    m.input(m.focus, Input::Back, 350).unwrap();
    assert_eq!(m.panel.page, Page::Home);
}
#[test]
fn board_can_read_every_editable_catalog_value_with_one_revision() {
    use avh_state::catalog::Kind;
    let mut m = opened();
    let rev = m.revision;
    let mut seen = std::collections::BTreeSet::new();
    for row in catalog::pages().flat_map(|p| p.rows.iter()) {
        let actual = m.setting(rev, row.id);
        if matches!(row.kind, Kind::Range | Kind::Toggle | Kind::Choice) || row.id == "contrast" {
            let v = actual.unwrap_or_else(|e| panic!("{} {e}", row.id));
            assert!(row.id == "contrast" || row.valid(v), "{} {v}", row.id);
            seen.insert(row.id);
        } else {
            assert_eq!(actual, Err(INVALID), "{}", row.id);
        }
    }
    assert_eq!(seen.len(), 157);
    assert_eq!(
        m.setting(rev, "time_year"),
        Ok(avh_state::clock::Date::from_minutes(NOW).unwrap().0[0])
    );
    hit(&mut m, Act::Source(4), 1);
    hit(&mut m, Act::Level(-1), 53);
    assert_eq!(m.setting(rev, "monitor_db"), Err(STALE));
    assert_eq!(m.setting(m.revision, "monitor_db"), Ok(-1));
}

pub(super) fn native_opened() -> Home {
    let mut m = Home::start(&[], 0, None).unwrap();
    m.panel.factory_home = true;
    m.acquire().unwrap();
    m
}

#[test]
fn native_eq_steps_work_off_center_and_fine_controls_animate() {
    use crate::ui::Knob;
    let mut m = native_opened();
    let f = m.focus;
    m.input(f, Input::Eq, 0).unwrap();
    let plus = Act::Adjust(Knob::Equalize(0, 3), 1);
    let frame = m.frame.as_ref().unwrap();
    let (x, y) = frame.center(plus).unwrap();
    for dx in [-32, 32] {
        for dy in [-29, 29] {
            assert_eq!(frame.pick(x + dx, y + dy), Some(plus));
        }
    }
    m.input(f, Input::Down(650, 240), 20).unwrap();
    m.input(f, Input::Up(655, 247), 45).unwrap();
    assert_eq!(m.panel.settings.mixer.gain(0), 2);
    assert_eq!(m.panel.settings.mixer.gain(4), 0);

    m.anim_tick(f, 60).unwrap();
    hit(&mut m, Act::Detail(true), 80);
    assert!(m.panel.fine);
    assert_eq!(m.panel.motion.content_offset(), (16, 0));
    for ms in [108, 140, 210, 335] {
        m.anim_tick(f, ms).unwrap();
        check_motion_pixels(&m);
    }
    assert!(!m.panel.motion.is_active());
    hit(&mut m, Act::Adjust(Knob::Band, 1), 350);
    assert_eq!(m.panel.band, 1);
    hit(&mut m, Act::Adjust(Knob::Equalize(1, 1), 1), 600);
    assert_eq!(m.panel.settings.mixer.gain(1), 4);
    assert_eq!(m.panel.settings.mixer.gain(0), 2);
    m.panel.settings.mixer.move_group(1, 1, 12);
    hit(&mut m, Act::Detail(false), 900);
    assert_eq!(m.panel.motion.content_offset(), (-16, 0));
    assert!(m.frame.as_ref().unwrap().center(plus).is_none());
}

#[test]
fn native_drag_redraw_preserves_steep_neighbors_and_expanded_controls() {
    let mut panel = native_opened().panel;
    panel.receiver_build = true;
    panel.page = Page::Eq;
    for i in 0..13 {
        panel
            .settings
            .mixer
            .move_group(i, i, if i % 2 == 0 { -12 } else { 12 });
    }
    for expanded in [false, true] {
        panel.expanded_eq = expanded;
        for band in 0..13 {
            let preview = |travel| panel.preview(Some((Act::TuneBand(band), travel)));
            let mut actual = preview(0);
            for travel in [96, -96, 48, -48] {
                actual.repaint_band(&panel, band, travel);
                let expected = preview(travel);
                let got = actual.p.pixels.data();
                let want = expected.p.pixels.data();
                if got != want {
                    let i = got.iter().zip(want).position(|(a, b)| a != b).unwrap() / 4;
                    panic!(
                        "expanded={expanded} band={band} travel={travel} pixel ({}, {})",
                        i % 840,
                        i / 840
                    );
                }
                assert_eq!(actual.hits, expected.hits);
            }
        }
    }
}

#[test]
fn native_drag_delta_matches_full_frame_and_targets() {
    let mut m = native_opened();
    let f = m.focus;
    m.panel.receiver_build = true;
    m.input(f, Input::Eq, 0).unwrap();
    for band in 0..13 {
        let x = 128 + 54 * band;
        m.input(f, Input::Down(x, 141), 10).unwrap();
        for (i, y) in [117, 93, 157, 189, 149, 141, 109].into_iter().enumerate() {
            m.take_dirty(f, m.generation).unwrap();
            m.input(f, Input::Move(x, y), 30 + i as u32 * 30).unwrap();
            let expected = m.panel.preview(m.touch.preview());
            let frame = m.frame.as_ref().unwrap();
            let diff = frame
                .p
                .pixels
                .data()
                .iter()
                .zip(expected.p.pixels.data())
                .position(|(a, b)| a != b)
                .map(|n| (n / 4 % 840, n / 4 / 840));
            assert_eq!(diff, None, "Band {band}, y={y}");
            assert_eq!(frame.hits, expected.hits);
            if i == 1 {
                // The neighboring bands, the gain readout and its slider.
                let d = m.take_dirty(f, m.generation).unwrap().pixels();
                assert!(d < 840 * 480 * 16 / 100, "Band {band}: {d} pixels");
            }
        }
        m.input(f, Input::Cancel, 300).unwrap();
    }
}

/// The controller copies nothing outside the reported area. Replay it like the
/// two display slots do, each updated every other frame.
#[test]
fn native_dirty_area_covers_every_changed_pixel() {
    struct Slots {
        px: [Vec<u8>; 2],
        stale: [Dirty; 2],
        shown: u32,
        partial: usize,
    }
    impl Slots {
        fn show(&mut self, m: &mut Home, label: &str) {
            if m.generation == self.shown {
                return;
            }
            let d = m.take_dirty(m.focus, m.generation).unwrap();
            assert_eq!(m.take_dirty(m.focus, m.generation), Ok(Dirty::default()));
            self.shown = m.generation;
            for s in &mut self.stale {
                s.add_all(d);
            }
            self.px.swap(0, 1);
            self.stale.swap(0, 1);
            let stale = core::mem::take(&mut self.stale[0]);
            self.partial += usize::from(stale.pixels() < 840 * 480);
            let now = m.frame.as_ref().unwrap().p.pixels.data();
            for [x0, y0, x1, y1] in stale.rects().map(|r| r.map(usize::from)) {
                for y in y0..y1 {
                    let row = (y * 840 + x0) * 4..(y * 840 + x1) * 4;
                    self.px[0][row.clone()].copy_from_slice(&now[row]);
                }
            }
            let bad = self.px[0].iter().zip(now).position(|(a, b)| a != b);
            assert_eq!(
                bad.map(|n| (n / 4 % 840, n / 4 / 840)),
                None,
                "{label}: stale pixel after {stale:?}"
            );
        }
    }
    let mut m = native_opened();
    let f = m.focus;
    let mut slots = Slots {
        px: [vec![0; 840 * 480 * 4], vec![0; 840 * 480 * 4]],
        stale: [Dirty::default(); 2],
        shown: 0,
        partial: 0,
    };
    let mut ms = 100;
    m.anim_tick(f, ms).unwrap();
    slots.show(&mut m, "open");
    let mut seed = 0x2545_f491u32;
    for step in 0..240 {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        // Mostly content, and every fourth touch on the rail.
        let x = if step % 4 == 0 { 58 } else { 100 + seed % 716 } as u16;
        let y = (4 + (seed >> 12) % 472) as u16;
        if m.focus != f {
            break;
        }
        m.input(f, Input::Down(x, y), ms).unwrap();
        if seed & 1 == 0 {
            slots.show(&mut m, "down");
        }
        for i in 1..=(seed >> 28) % 4 {
            ms += 17;
            let y = (u32::from(y) + 9 * i).min(478) as u16;
            m.input(f, Input::Move(x, y), ms).unwrap();
            slots.show(&mut m, "move");
        }
        ms += 30;
        m.input(f, Input::Up(x, y), ms).unwrap();
        if seed & 2 == 0 {
            slots.show(&mut m, "up");
        }
        for i in 0..14 {
            ms += 17;
            m.anim_tick(f, ms).unwrap();
            // A slow copy misses some ticks.
            if (seed >> (i % 16)) & 3 != 0 {
                slots.show(&mut m, "animation");
            }
        }
        // Discard queued receiver work, as the controller does each drain.
        m.native_actions.clear();
    }
    assert!(slots.partial > 200, "only {} partial copies", slots.partial);
}

#[test]
fn native_rail_centers_each_destination_in_the_visible_touch_row() {
    let mut m = native_opened();
    let pages = [Page::Home, Page::Eq, Page::Sub, Page::Light, Page::Settings];
    for (slot, page) in pages.into_iter().enumerate() {
        m.panel.page = page;
        let frame = m.panel.render();
        let cy = 48 + 96 * slot as i32;
        let action = Act::Show(page);
        assert_eq!(frame.center(action), Some((58, cy)));
        assert_eq!(frame.pick(20, cy - 48), Some(action));
        assert_eq!(frame.pick(95, cy + 47), Some(action));

        // The compact LCD starts at column 20. Check the rendered highlight,
        // icon and label independently against the center of [20, 96).
        let pixel = |x, y: i32| frame.p.pixels.pixel(x, y as u32).unwrap();
        let background = pixel(20, cy);
        assert_eq!(pixel(25, cy), background);
        assert_ne!(pixel(26, cy), background);
        assert_ne!(pixel(89, cy), background);
        assert_eq!(pixel(90, cy), background);

        // In the default dark theme, only the foreground is this bright.
        for rows in [cy - 26..cy, cy + 5..cy + 28] {
            let mut columns = (20..96).filter(|&x| rows.clone().any(|y| pixel(x, y).green() > 120));
            let left = columns.next().unwrap();
            let right = columns.next_back().unwrap();
            assert!(
                (left + right).abs_diff(115) <= 1,
                "{page:?} {left}..={right}"
            );
            assert!(left >= 32 && right < 84, "{page:?} {left}..={right}");
        }
    }
}

#[test]
fn native_rail_long_jump_keeps_intermediate_rows_still() {
    let mut m = native_opened();
    let home = m.panel.render();
    m.panel.page = Page::Settings;
    m.panel.motion.start_nav(0, 4, 100);
    m.panel.motion.advance(160);
    let moving = m.panel.render();
    for y in 96..384 {
        for x in 20..96 {
            assert_eq!(moving.p.pixels.pixel(x, y), home.p.pixels.pixel(x, y));
        }
    }
}

#[test]
fn native_rail_highlight_cancels_and_animation_settles_exactly() {
    let mut m = native_opened();
    let f = m.focus;
    let before = m.frame.as_ref().unwrap().p.pixels.data().to_vec();
    assert_eq!(m.take_dirty(f, m.generation), Ok(Dirty::full()));
    assert_eq!(m.anim_tick(f, 1), Ok(0));
    assert_eq!(m.input(f, Input::Down(58, 144), 10), Ok(FRAME));
    let d = m.take_dirty(f, m.generation).unwrap();
    assert_eq!(d.rects(), [[22, 98, 94, 190], [0; 4], [0; 4]]);
    assert!(m.frame.as_ref().unwrap().p.pixels.data() != before);
    assert_eq!(m.input(f, Input::Cancel, 20), Ok(FRAME));
    assert!(m.frame.as_ref().unwrap().p.pixels.data() == before);
    hit(&mut m, Act::Show(Page::Light), 30);
    assert_eq!(m.take_dirty(f, m.generation), Ok(Dirty::full()));
    assert_eq!(m.anim_tick(f, 60), Ok(1));
    // The sliding page, then the two rail destinations that changed.
    let d = m.take_dirty(f, m.generation).unwrap();
    assert_eq!(
        d.rects(),
        [[96, 0, 820, 480], [20, 0, 96, 96], [20, 288, 96, 384]]
    );
    assert_eq!(m.anim_tick(f, 300), Ok(2));
    assert!(m.frame.as_ref().unwrap().p.pixels.data() == m.panel.render().p.pixels.data());
    let (x, y) = m.frame.as_ref().unwrap().center(Act::Contrast).unwrap();
    m.input(f, Input::Down(x as u16, (y - 16) as u16), 310)
        .unwrap();
    m.input(f, Input::Up(x as u16, (y - 16) as u16), 340)
        .unwrap();
    assert_eq!(m.anim_tick(f, 370), Ok(1));
    assert_eq!(m.anim_tick(f, 550), Ok(2));
    assert!(m.frame.as_ref().unwrap().p.pixels.data() == m.panel.render().p.pixels.data());
}

pub(super) fn check_motion_pixels(m: &Home) {
    let expected = m.panel.render();
    let actual = m.frame.as_ref().unwrap();
    let mismatch = actual
        .p
        .pixels
        .data()
        .iter()
        .zip(expected.p.pixels.data())
        .position(|(a, b)| a != b)
        .map(|i| (i / 4 % 840, i / 4 / 840));
    assert_eq!(mismatch, None, "motion {:?}", m.panel.motion);
    assert_eq!(actual.hits, expected.hits);
}

#[test]
fn native_page_motion_matches_fresh_render_in_both_directions() {
    let mut m = native_opened();
    let f = m.focus;
    m.anim_tick(f, 1).unwrap();
    for (i, (x, y, initial)) in [
        (58, 423, (0, 24)),
        (284, 104, (36, 0)),
        (284, 104, (36, 0)),
        (132, 39, (-36, 0)),
        (132, 39, (-36, 0)),
        (58, 330, (0, -24)),
        (720, 364, (28, 0)), // Display > Day colors
        (132, 41, (-28, 0)),
        (58, 237, (0, -24)),
        (58, 144, (0, -24)),
        (58, 51, (0, -24)),
    ]
    .into_iter()
    .enumerate()
    {
        let start = 40 + i as u32 * 350;
        m.input(f, Input::Down(x, y), start - 20).unwrap();
        m.input(f, Input::Up(x, y), start).unwrap();
        assert_eq!(m.panel.motion.content_offset(), initial, "tap {i}");
        if (1..=4).contains(&i) {
            assert!(m.panel.motion.settings_active);
        }
        assert!(m.motion_patch.area().is_some(), "uncached tap {i}");
        check_motion_pixels(&m);
        let mut previous = initial;
        let mut changes = 0;
        for dt in [
            16, 33, 50, 67, 83, 100, 117, 134, 150, 167, 184, 200, 217, 234, 250,
        ] {
            m.anim_tick(f, start + dt).unwrap();
            let next = m.panel.motion.content_offset();
            changes += usize::from(previous != next);
            previous = next;
            check_motion_pixels(&m);
        }
        assert!(changes >= 8, "tap {i} had only {changes} slide steps");
        assert_eq!(previous, (0, 0));
        assert!(!m.panel.motion.is_active());
    }
}

#[test]
fn settings_motion_tracks_depth_and_quick_reversals_keep_touch_targets() {
    use crate::menu::View;
    let mut m = native_opened();
    let f = m.focus;
    m.anim_tick(f, 1).unwrap();
    m.input(f, Input::Settings, 10).unwrap();
    let sound = Act::Menu(Command::Open(View::Category(0)));
    let eq = Act::Menu(Command::Open(View::Leaf("eq")));
    hit(&mut m, sound, 20);
    let initial = m.frame.as_ref().unwrap().center(eq);
    m.anim_tick(f, 80).unwrap();
    assert_eq!(initial, m.frame.as_ref().unwrap().center(eq));
    check_motion_pixels(&m);
    hit(&mut m, eq, 90);
    assert!(m.panel.motion.content_offset().0 > 0);
    m.input(f, Input::Back, 120).unwrap();
    assert!(m.panel.motion.content_offset().0 < 0);
    m.anim_tick(f, 160).unwrap();
    check_motion_pixels(&m);
    m.anim_tick(f, 380).unwrap();
    assert!(!m.panel.motion.is_active());
    assert_eq!(initial, m.frame.as_ref().unwrap().center(eq));
    check_motion_pixels(&m);
}

#[test]
fn native_wide_pill_and_switch_have_ripples_without_trails() {
    let mut m = native_opened();
    let f = m.focus;
    m.input(f, Input::Light, 1).unwrap();
    m.anim_tick(f, 2).unwrap();
    for (i, act) in [Act::LightStep(25), Act::Contrast, Act::Contrast]
        .into_iter()
        .enumerate()
    {
        let t = 40 + i as u32 * 300;
        hit(&mut m, act, t - 10);
        let area = m.panel.motion.ripple_area;
        assert!(area.2 * area.3 * 4 > 24 * 1024);
        assert!(m.panel.motion.ripple_active);
        assert_eq!(m.panel.motion.switch_active, i > 0);
        check_motion_pixels(&m);
        for dt in [17, 40, 70, 115, 167, 185, 205] {
            m.anim_tick(f, t + dt).unwrap();
            check_motion_pixels(&m);
        }
        assert!(!m.panel.motion.is_active());
    }
}

pub(super) fn assert_compact_frame_clean(frame: &Frame, label: &str) {
    // 1. Every hitbox must be reasonably sized, non-overlapping, and inside the
    //    visible 800x480 viewport (columns 20..819) except the left rail whose
    //    visible band is 20..96 with a shared visual and touch center at x=58.
    for (i, (r, act)) in frame.hits.iter().enumerate() {
        let is_rail = r.0 == 20 && r.2 == 76;
        if is_rail {
            assert!(
                r.1 >= 0 && r.1 + r.3 <= 480 && r.3 >= 56,
                "{label} {act:?} {r:?}"
            );
        } else {
            assert!(
                r.0 >= 20
                    && r.1 >= 0
                    && r.0 + r.2 <= 820
                    && r.1 + r.3 <= 480
                    && r.2 >= 54
                    && r.3 >= 56,
                "{label} {act:?} outside 800x480 visible bounds or too small: {r:?}"
            );
        }
        for (b, other) in &frame.hits[..i] {
            assert!(
                r.0 + r.2 <= b.0 || b.0 + b.2 <= r.0 || r.1 + r.3 <= b.1 || b.1 + b.3 <= r.1,
                "{label} {act:?} {r:?} overlaps {other:?} {b:?}"
            );
        }
    }
    // 2. Cropped bezel strips (columns 0..19 on the left, 820..839 on the right)
    //    must contain only uniform canvas background pixels — no clipped
    //    text, pills, icons, or controls.
    let pixels = frame.p.pixels.data();
    let canvas_px = [
        (frame.p.t.canvas >> 16) as u8,
        (frame.p.t.canvas >> 8) as u8,
        frame.p.t.canvas as u8,
        255,
    ];
    for y in 0..480usize {
        for x in 0..20usize {
            let idx = (y * 840 + x) * 4;
            assert_eq!(
                &pixels[idx..idx + 4],
                &canvas_px,
                "{label}: clipped left-bezel pixel at ({x},{y})"
            );
        }
        for x in 820..840usize {
            let idx = (y * 840 + x) * 4;
            assert_eq!(
                &pixels[idx..idx + 4],
                &canvas_px,
                "{label}: clipped right-bezel pixel at ({x},{y})"
            );
        }
    }
}

#[test]
fn native_compact_viewport_preserves_tap_centers_and_avoids_clipping_or_overlap() {
    let mut m = native_opened();
    // Preserved physical tap centers on Home
    {
        let f = m.frame.as_ref().unwrap();
        assert_eq!(f.center(Act::Show(Page::Home)), Some((58, 48)));
        assert_eq!(f.center(Act::Show(Page::Eq)), Some((58, 144)));
        assert_eq!(f.center(Act::Show(Page::Sub)), Some((58, 240)));
        assert_eq!(f.center(Act::Show(Page::Light)), Some((58, 336)));
        assert_eq!(f.center(Act::Show(Page::Settings)), Some((58, 432)));
        assert_eq!(f.center(Act::Pioneer), Some((545, 42)));
        assert_compact_frame_clean(f, "home");
    }

    // Home arrange mode keeps Pioneer escape and clean viewport
    hit(&mut m, Act::Arrange, 20);
    {
        let f = m.frame.as_ref().unwrap();
        assert_eq!(f.center(Act::Pioneer), Some((545, 42)));
        assert_compact_frame_clean(f, "home-arrange");
    }
    hit(&mut m, Act::Arrange, 40);

    // Equalizer: Band 0 stays at x=128, Band 12 stays inside columns 20..819
    let f_tok = m.focus;
    m.input(f_tok, Input::Down(44, 144), 60).unwrap();
    m.input(f_tok, Input::Up(44, 144), 70).unwrap();
    assert_eq!(m.panel.page, Page::Eq);
    {
        let f = m.frame.as_ref().unwrap();
        assert_eq!(f.center(Act::Band(0)).map(|(x, _)| x), Some(128));
        assert!(f.center(Act::Band(12)).is_some_and(|(x, _)| x < 800));
        assert_compact_frame_clean(f, "eq-quick");
    }
    // Sweep Band 0 vertically at x=128
    m.input(f_tok, Input::Down(128, 141), 100).unwrap();
    m.input(f_tok, Input::Move(128, 109), 115).unwrap();
    m.input(f_tok, Input::Up(128, 109), 130).unwrap();
    assert_eq!(m.panel.settings.mixer.gain(0), 8);
    assert!(m.panel.fine);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "eq-fine");

    // Subwoofer (off & on)
    m.input(f_tok, Input::Down(44, 237), 160).unwrap();
    m.input(f_tok, Input::Up(44, 237), 170).unwrap();
    assert_eq!(m.panel.page, Page::Sub);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "sub-off");
    hit(&mut m, Act::Sub, 200);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "sub-on");

    // Display (dark & sunlight)
    m.input(f_tok, Input::Down(44, 330), 230).unwrap();
    m.input(f_tok, Input::Up(44, 330), 240).unwrap();
    assert_eq!(m.panel.page, Page::Light);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "display-dark");
    hit(&mut m, Act::Sunlight, 270);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "display-sunlight");
    hit(&mut m, Act::Sunlight, 300);

    // Phone & Player offline screens
    for src in 0..6 {
        m.input(f_tok, Input::Down(44, 51), 320 + src as u32 * 40)
            .unwrap();
        m.input(f_tok, Input::Up(44, 51), 330 + src as u32 * 40)
            .unwrap();
        hit(&mut m, Act::Source(src), 340 + src as u32 * 40);
        let f = m.frame.as_ref().unwrap();
        assert!(
            f.center(Act::Pioneer).is_some(),
            "source {src} missing Pioneer escape"
        );
        assert_compact_frame_clean(f, &format!("source-{src}"));
    }
}

#[test]
fn native_all_settings_pages_keep_tile_centers_and_compact_bounds() {
    let mut m = native_opened();
    let f_tok = m.focus;
    let mut visited = 0usize;
    let tap_xy = |m: &mut Home, x: u16, y: u16, ms: u32| {
        m.input(f_tok, Input::Down(x, y), ms).unwrap();
        m.input(f_tok, Input::Up(x, y), ms + 10).unwrap()
    };
    let tile_xy = |i: usize, n: usize, dense: bool| -> (u16, u16) {
        let cols = if dense { 3 } else { 2 };
        let pitch = if dense { 236 } else { 360 };
        let w = if dense { 226 } else { 344 };
        let h = (388 / n.div_ceil(cols) as i32).min(if dense { 126 } else { 96 });
        (
            (112 + pitch * (i % cols) as i32 + w / 2) as u16,
            (78 + h * (i / cols) as i32 + h / 2) as u16,
        )
    };
    let mut ms = 10;
    for (group_idx, group) in catalog::groups().iter().enumerate() {
        tap_xy(&mut m, 44, 423, ms);
        ms += 30;
        assert_eq!(m.panel.page, Page::Settings);
        assert_compact_frame_clean(m.frame.as_ref().unwrap(), "settings-root");
        let (gx, gy) = tile_xy(group_idx, catalog::groups().len() + 1, false);
        tap_xy(&mut m, gx, gy, ms);
        ms += 30;
        assert_eq!(m.panel.menu.current(), Some(View::Category(group_idx)));
        assert_compact_frame_clean(m.frame.as_ref().unwrap(), &format!("cat-{}", group.id));
        for (page_idx, section) in group.sections.iter().enumerate() {
            let (px, py) = tile_xy(page_idx, group.sections.len(), group.sections.len() > 8);
            tap_xy(&mut m, px, py, ms);
            ms += 30;
            visited += 1;
            assert_eq!(m.panel.menu.current(), Some(View::Leaf(section.id)));
            assert_compact_frame_clean(m.frame.as_ref().unwrap(), &format!("leaf-{}", section.id));
            hit(&mut m, Act::Menu(Command::Back), ms);
            ms += 30;
        }
    }
    assert_eq!(visited, 65);
    // Favorites tile at its existing center
    tap_xy(&mut m, 44, 423, ms);
    ms += 30;
    let (fx, fy) = tile_xy(9, 10, false);
    tap_xy(&mut m, fx, fy, ms);
    assert_eq!(m.panel.menu.current(), Some(View::Favorites));
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "favorites-empty");

    // Calibration view, Code view, and Reset confirmation stay clean in compact viewport
    let open_leaf = |m: &mut Home, cat_id: &str, leaf_id: &'static str, ms: &mut u32| {
        let cat_idx = catalog::groups()
            .iter()
            .position(|g| g.id == cat_id)
            .unwrap();
        hit(m, Act::Show(Page::Settings), *ms);
        *ms += 30;
        hit(m, Act::Menu(Command::Open(View::Category(cat_idx))), *ms);
        *ms += 30;
        hit(m, Act::Menu(Command::Open(View::Leaf(leaf_id))), *ms);
        *ms += 30;
    };
    open_leaf(&mut m, "visual", "touch", &mut ms);
    hit(&mut m, Act::Menu(Command::Tap("calibrate")), ms);
    ms += 30;
    for step in 0..4 {
        assert_compact_frame_clean(m.frame.as_ref().unwrap(), &format!("cal-{step}"));
        let (tx, ty) = m
            .frame
            .as_ref()
            .unwrap()
            .center(Act::Menu(Command::Target))
            .unwrap();
        tap_xy(&mut m, tx as u16, ty as u16, ms);
        ms += 30;
    }
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "cal-done");

    open_leaf(&mut m, "video", "codes", &mut ms);
    assert!(m
        .frame
        .as_ref()
        .unwrap()
        .center(Act::Menu(Command::Tap("code_0")))
        .is_none());
    m.panel.telemetry = Some(crate::bridge::NativeTelemetry {
        front_source: 6,
        disc_form: 10,
        disc_state: 7,
        disc_avail: 1,
        dvd_lang: [0x0514, 0x0618, 0x1412],
        parking_brake: 2,
        top_window: 43,
        cam_mode: 0,
        autoeq_status: 1,
        ..Default::default()
    });
    m.paint();
    hit(&mut m, Act::Menu(Command::Tap("code_0")), ms);
    ms += 30;
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "code-entry");

    open_leaf(&mut m, "system", "reset", &mut ms);
    hit(&mut m, Act::Menu(Command::Tap("reset_all")), ms);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "reset-confirm");
}

#[test]
fn stale_zero_time_blocks_1970_clock_and_false_schedule_until_rtc_arrives() {
    let mut m = native_opened();
    assert!(m.panel.time_unset);
    assert!(!m.panel.settings.mixer.night());

    // Setting dimmer trigger to Schedule while local == 0 must NOT flip to Night
    // (1970-01-01 00:00 would otherwise fall inside 18:00..07:00).
    m.panel.settings.set("trigger", 1);
    m.environment();
    assert!(!m.panel.settings.mixer.night());

    let cat_index = |id: &str| catalog::groups().iter().position(|g| g.id == id).unwrap();
    let open_leaf = |m: &mut Home, cat_id: &str, leaf_id: &'static str, ms: &mut u32| {
        hit(m, Act::Show(Page::Settings), *ms);
        *ms += 30;
        hit(
            m,
            Act::Menu(Command::Open(View::Category(cat_index(cat_id)))),
            *ms,
        );
        *ms += 30;
        hit(m, Act::Menu(Command::Open(View::Leaf(leaf_id))), *ms);
        *ms += 30;
    };

    // Date & time and Set date and time must not expose active 1970 controls.
    let mut ms = 10;
    open_leaf(&mut m, "system", "date_time", &mut ms);
    {
        let f = m.frame.as_ref().unwrap();
        assert!(f.center(Act::Menu(Command::Tap("clock"))).is_none());
        assert!(f.center(Act::Menu(Command::Tap("date_order"))).is_none());
        assert!(f.center(Act::Menu(Command::Tap("sync_clock"))).is_none());
        assert_compact_frame_clean(f, "date-time-unset");
    }
    hit(&mut m, Act::Menu(Command::Tap("set_clock")), ms);
    ms += 30;
    {
        let f = m.frame.as_ref().unwrap();
        for field in [
            "time_year",
            "time_month",
            "time_day",
            "time_hour",
            "time_min",
        ] {
            assert!(
                f.center(Act::Menu(Command::Slide(field))).is_none(),
                "{field} should be blocked when RTC time is 0"
            );
        }
        assert_compact_frame_clean(f, "set-clock-unset");
    }

    // Brightness blocks RTC-only sunset/sunrise and disables Schedule choice while
    // keeping Manual and Headlights selectable for stock illumination readback.
    open_leaf(&mut m, "visual", "brightness", &mut ms);
    {
        let f = m.frame.as_ref().unwrap();
        assert!(f.center(Act::Menu(Command::Tap("trigger"))).is_some());
        assert!(f.center(Act::Menu(Command::Slide("sunset"))).is_none());
        assert!(f.center(Act::Menu(Command::Slide("sunrise"))).is_none());
        assert_compact_frame_clean(f, "brightness-unset");
    }
    hit(&mut m, Act::Menu(Command::Tap("trigger")), ms);
    ms += 30;
    {
        let f = m.frame.as_ref().unwrap();
        assert!(f.center(Act::Menu(Command::Choose("trigger", 0))).is_some());
        assert!(f.center(Act::Menu(Command::Choose("trigger", 1))).is_none());
        assert!(f.center(Act::Menu(Command::Choose("trigger", 2))).is_some());
        assert_compact_frame_clean(f, "trigger-choices-unset");
    }
    // Selecting Headlights works with stock illumination even while time_unset == true.
    hit(&mut m, Act::Menu(Command::Choose("trigger", 2)), ms);
    ms += 30;
    assert_eq!(
        m.clock(0, Some(true)).unwrap() & (PROFILE | LIGHT),
        PROFILE | LIGHT
    );
    assert!(m.panel.time_unset);
    assert!(m.panel.settings.mixer.night());

    // Once a real board RTC time arrives, time controls recover cleanly.
    m.panel.settings.set("trigger", 0);
    assert_ne!(m.clock(NOW, Some(false)).unwrap() & FRAME, 0);
    assert!(!m.panel.time_unset);
    open_leaf(&mut m, "system", "set_clock", &mut ms);
    assert!(m
        .frame
        .as_ref()
        .unwrap()
        .center(Act::Menu(Command::Slide("time_year")))
        .is_some());
}

#[test]
fn native_pioneer_escape_is_stable_across_modes_and_rejects_drifted_or_stale_touches() {
    let mut m = native_opened();
    let initial = m.snapshot().unwrap();
    let f = m.focus;

    // Drifted touch off Pioneer button must cancel without returning FACTORY.
    m.input(f, Input::Down(545, 42), 10).unwrap();
    m.input(f, Input::Move(610, 42), 25).unwrap();
    assert_eq!(m.input(f, Input::Up(610, 42), 40).unwrap(), 0);
    assert_eq!(m.snapshot().unwrap(), initial);

    // Pioneer escape stays at (545, 42) even while arranging tiles.
    hit(&mut m, Act::Arrange, 60);
    assert_eq!(
        m.frame.as_ref().unwrap().center(Act::Pioneer),
        Some((545, 42))
    );
    assert_eq!(hit(&mut m, Act::Pioneer, 90), FACTORY);
    assert_eq!(m.snapshot().unwrap(), initial);

    // Pioneer escape works from CarPlay offline, Radio offline, and Settings root
    // without changing profile state.
    hit(&mut m, Act::Arrange, 120);
    hit(&mut m, Act::Source(0), 150);
    assert_eq!(m.panel.page, Page::Phone(Mode::Apple));
    let before = m.snapshot().unwrap();
    assert_eq!(hit(&mut m, Act::Pioneer, 180), FACTORY);
    assert_eq!(m.snapshot().unwrap(), before);

    hit(&mut m, Act::Show(Page::Home), 210);
    hit(&mut m, Act::Source(3), 240);
    assert_eq!(m.panel.page, Page::Player);
    let before = m.snapshot().unwrap();
    assert_eq!(hit(&mut m, Act::Pioneer, 270), FACTORY);
    assert_eq!(m.snapshot().unwrap(), before);

    hit(&mut m, Act::Show(Page::Settings), 300);
    assert_eq!(hit(&mut m, Act::Pioneer, 330), FACTORY);
    assert_eq!(m.snapshot().unwrap(), before);
}

#[test]
fn native_background_choices_omit_unsupported_image_import() {
    let mut m = native_opened();
    let visual = catalog::groups()
        .iter()
        .position(|g| g.id == "visual")
        .unwrap();
    hit(&mut m, Act::Show(Page::Settings), 10);
    hit(&mut m, Act::Menu(Command::Open(View::Category(visual))), 40);
    hit(&mut m, Act::Menu(Command::Open(View::Leaf("theme"))), 70);
    hit(&mut m, Act::Menu(Command::Tap("home_background")), 100);
    let f = m.frame.as_ref().unwrap();
    assert!(f
        .center(Act::Menu(Command::Choose("home_background", 2)))
        .is_some());
    assert!(f
        .center(Act::Menu(Command::Choose("home_background", 3)))
        .is_none());
    assert_compact_frame_clean(f, "choices-home-bg");
}

#[test]
fn native_stereo_presets_replace_the_local_mix_and_keep_stable_page_ids() {
    let mut m = native_opened();
    let spatial = catalog::groups()
        .iter()
        .position(|g| g.id == "spatial")
        .unwrap();
    hit(&mut m, Act::Show(Page::Settings), 10);
    hit(
        &mut m,
        Act::Menu(Command::Open(View::Category(spatial))),
        40,
    );
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "cat-spatial");
    hit(&mut m, Act::Menu(Command::Open(View::Leaf("atmos"))), 70);
    assert_eq!(m.status().detail, 8);
    {
        let f = m.frame.as_ref().unwrap();
        // The original page ID now names the stereo effects.
        assert!(f.center(Act::Menu(Command::Tap("dolby_enable"))).is_some());
        assert!(f.center(Act::Menu(Command::Tap("dolby_profile"))).is_some());
        assert!(f.center(Act::Menu(Command::Tap("dolby_ieq"))).is_some());
        assert!(f
            .center(Act::Menu(Command::Tap("dolby_dialogue")))
            .is_some());
        assert!(f.center(Act::Menu(Command::Tap("dolby_bass"))).is_some());
        assert!(f.center(Act::Menu(Command::Tap("dolby_leveler"))).is_some());
        assert_compact_frame_clean(f, "native-atmos");
    }
    hit(&mut m, Act::Menu(Command::Back), 100);
    hit(
        &mut m,
        Act::Menu(Command::Open(View::Leaf("joc_render"))),
        130,
    );
    {
        let f = m.frame.as_ref().unwrap();
        for id in [
            "atmos_mode",
            "joc_layout",
            "center_db",
            "height_db",
            "surround_db",
        ] {
            assert!(f.center(Act::Menu(Command::Tap(id))).is_none());
            assert!(f.center(Act::Menu(Command::Slide(id))).is_none());
        }
        for i in 0..6 {
            assert!(f
                .center(Act::Menu(Command::Choose("dolby_profile", i)))
                .is_some());
        }
        assert_compact_frame_clean(f, "native-stereo-presets");
    }
    let flags = hit(&mut m, Act::Menu(Command::Choose("dolby_profile", 4)), 160);
    assert_ne!(flags & SOUND, 0);
    assert_eq!(m.panel.settings.value("dolby_enable"), 1);
    assert_eq!(m.panel.settings.value("dolby_dialogue"), 3);
    assert_eq!(m.panel.menu.current(), Some(View::Leaf("joc_render")));
    hit(&mut m, Act::Menu(Command::Choose("dolby_profile", 0)), 190);
    assert_eq!(m.panel.settings.value("dolby_enable"), 0);
    hit(&mut m, Act::Menu(Command::Back), 220);
    hit(&mut m, Act::Menu(Command::Open(View::Leaf("formats"))), 250);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "native-formats");
}

#[test]
fn native_explicit_brightness_confirmations_emit_light_even_at_default_step_48() {
    // Native mode: default session requests step 48 (100), while factory duty may be lower.
    let mut m = native_opened();
    let f = m.focus;
    assert_eq!(m.panel.settings.step(), 48);
    assert_eq!(m.status().brightness, 100);

    // Navigation to Display never arms hardware brightness.
    assert_eq!(hit(&mut m, Act::Show(Page::Light), 10), FRAME);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "display-no-readback");

    // Reporting a lower factory duty repaints without emitting LIGHT or claiming luminance rose.
    assert_eq!(m.display(f, 52, 0), Ok(FRAME));
    assert_eq!(m.panel.reported_light, Some(52));
    assert_eq!(m.status().brightness, 100);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "display-reported-52");

    // Unrelated settings (Contrast, Palette) do not emit LIGHT.
    assert_eq!(hit(&mut m, Act::Contrast, 40) & LIGHT, 0);
    assert_eq!(hit(&mut m, Act::Contrast, 70) & LIGHT, 0);

    // Drifted/cancelled light-slider gesture does not emit LIGHT.
    let rev = m.revision;
    m.input(f, Input::Down(746, 247), 100).unwrap();
    m.input(f, Input::Move(746, 320), 115).unwrap();
    assert_eq!(m.input(f, Input::Up(746, 320), 130).unwrap() & LIGHT, 0);
    assert_eq!(m.revision, rev);

    // Explicit Daylight preset (Act::Max) at default step 48 emits LIGHT without bumping revision.
    let flags = hit(&mut m, Act::Max, 160);
    assert_eq!(flags, FRAME | LIGHT);
    assert_eq!(m.revision, rev);
    assert_eq!(m.status().brightness, 100);
    assert_eq!(m.panel.reported_light, Some(52));

    // Deliberate direct light-slider confirmation at step 48 also emits LIGHT without bumping revision.
    m.input(f, Input::Down(746, 247), 200).unwrap();
    let slide_flags = m.input(f, Input::Up(746, 247), 220).unwrap();
    assert_eq!(slide_flags, FRAME | LIGHT);
    assert_eq!(m.revision, rev);
    assert_eq!(m.status().brightness, 100);
    assert_eq!(m.panel.reported_light, Some(52));

    // A settled clamp changes only the daylight row, even at unchanged live duty.
    assert_eq!(m.display(f, 60, 0), Ok(FRAME));
    let plain = m.frame.as_ref().unwrap().p.pixels.data().to_vec();
    let hits = m.frame.as_ref().unwrap().hits.clone();
    assert_eq!(m.display_report(f, 60, 0, 60), Ok(FRAME));
    assert_eq!(m.display_report(f, 60, 0, 60), Ok(0));
    assert_eq!(m.panel.thermal_limit, Some(60));
    assert_eq!(m.panel.refresh_millihz, None);
    assert_eq!(
        (m.revision, m.status().brightness, m.status().dark),
        (rev, 100, 1)
    );
    let capped = m.frame.as_ref().unwrap();
    assert_eq!(capped.hits, hits);
    assert_compact_frame_clean(capped, "display-capped");
    let pixels = capped.p.pixels.data();
    let row = 394 * 840 * 4..458 * 840 * 4;
    assert!(pixels[row.clone()] != plain[row.clone()]);
    assert!(pixels[..row.start] == plain[..row.start] && pixels[row.end..] == plain[row.end..]);
    assert_eq!(m.display_report(f, 60, 0, 0), Ok(FRAME));
    assert!(m.frame.as_ref().unwrap().p.pixels.data() == plain);
    assert_eq!(m.display_report(f, 60, 0, 60), Ok(FRAME));
    assert_eq!(m.display_report(f, 60, 0, 59), Ok(FRAME));
    assert_eq!(m.panel.thermal_limit, None);
    assert_eq!(m.display_report(f, 60, 0, 60), Ok(FRAME));
    assert_eq!(m.display_report(f, u32::MAX, 0, 0), Ok(FRAME));
    assert_eq!(
        (m.panel.reported_light, m.panel.thermal_limit),
        (None, None)
    );
    assert_eq!(m.display_report(f, 60, 0, 60), Ok(FRAME));
    assert_eq!(hit(&mut m, Act::Max, 240), FRAME | LIGHT);
    assert_eq!(hit(&mut m, Act::Sunlight, 270), FRAME | LIGHT);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "display-sunlight-capped");
    assert_eq!(
        (m.revision, m.status().brightness, m.status().dark),
        (rev, 100, 0)
    );
    assert_eq!(hit(&mut m, Act::Sunlight, 300), FRAME | LIGHT);
    m.release(f).unwrap();
    assert_eq!(m.panel.thermal_limit, None);
    assert_eq!(m.display_report(f, 60, 0, 60), Err(STALE));

    // Portable mode (factory_home = false) keeps unchanged behavior: no extra LIGHT when unchanged.
    let mut p = opened();
    let prev = p.revision;
    hit(&mut p, Act::Show(Page::Light), 10);
    assert_eq!(hit(&mut p, Act::Max, 40), FRAME);
    assert_eq!(p.revision, prev);
}

#[test]
fn native_all_six_sources_emit_select_source_query_and_honest_readonly_feedback() {
    use crate::media::{Now, PAUSED, PLAYING, READY};

    let mut m = native_opened();
    // Exact tap centers on native Home for all six sources.
    let expected = [
        (0u32, (222, 176), 5u32),
        (1, (458, 176), 6),
        (2, (694, 176), 7),
        (3, (222, 372), 7),
        (4, (458, 372), 7),
        (5, (694, 372), 7),
    ];
    let mut ms = 10;
    for (src, (tx, ty), expected_page) in expected {
        {
            let f = m.frame.as_ref().unwrap();
            assert_eq!(f.center(Act::Source(src as usize)), Some((tx, ty)));
        }
        let focus = m.focus;
        m.input(focus, Input::Down(tx as u16, ty as u16), ms)
            .unwrap();
        let flags = m
            .input(focus, Input::Up(tx as u16, ty as u16), ms + 10)
            .unwrap();
        ms += 40;
        assert_eq!(
            flags & (FRAME | SOURCE | QUERY),
            FRAME | SOURCE | QUERY,
            "source {src}"
        );
        assert_eq!(
            flags & POLICY,
            0,
            "source {src} must never emit wireless policy"
        );
        let st = m.status();
        assert_eq!((st.source, st.page, st.policy), (src, expected_page, 0));
        if src >= 2 {
            assert_ne!(st.session, 0, "source {src} needs live query session");
            assert_eq!(st.item, 0);
            assert_compact_frame_clean(m.frame.as_ref().unwrap(), &format!("pending-src-{src}"));

            // Fail-closed unavailable snapshot (state == 0) repaints honestly.
            let unavail = Now {
                session: st.session,
                source: src,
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
            assert_eq!(m.playback(focus, unavail), Ok(FRAME));
            assert_compact_frame_clean(m.frame.as_ref().unwrap(), &format!("unavail-src-{src}"));

            // Read-only live snapshot (caps == 0) never fabricates transport controls.
            let mut live = Now {
                item: 100 + src,
                state: match src {
                    3 => PLAYING,
                    2 => PAUSED,
                    4 => PLAYING,
                    _ => READY,
                },
                ..unavail
            };
            if src == 3 {
                live.band = 0;
                live.khz = 96300;
                live.title[..9].copy_from_slice(b"Studio FM");
            } else if src == 2 {
                live.title[..10].copy_from_slice(b"Night Road");
                live.artist[..8].copy_from_slice(b"Test Art");
            }
            assert_eq!(m.playback(focus, live), Ok(FRAME));
            let f = m.frame.as_ref().unwrap();
            assert!(f.center(Act::Pioneer).is_some());
            assert!(f.center(Act::Source(src as usize)).is_some());
            assert!(f
                .center(Act::Media(crate::media::Transport::Play))
                .is_none());
            assert!(f
                .center(Act::Media(crate::media::Transport::ScanUp))
                .is_none());
            assert_compact_frame_clean(f, &format!("readonly-src-{src}"));

            // Tapping Open/Retry re-emits MATERIAL_SELECT_SOURCE and rotates session.
            let retry_flags = hit(&mut m, Act::Source(src as usize), ms);
            ms += 40;
            assert_eq!(
                retry_flags & (FRAME | SOURCE | QUERY),
                FRAME | SOURCE | QUERY
            );
            assert_ne!(m.status().session, st.session);
        }

        // Suspending after Pioneer takes over and resuming must return to native Home.
        m.release(focus).unwrap();
        let resume_flags = m.acquire().unwrap();
        assert_eq!(resume_flags, FRAME | LIGHT | QUERY);
        assert_eq!(m.status().page, 0);
        assert_compact_frame_clean(m.frame.as_ref().unwrap(), &format!("resumed-home-{src}"));
    }
}

fn native_tone_page() -> Home {
    let mut m = native_opened();
    hit(&mut m, Act::Show(Page::Settings), 10);
    let sound = catalog::groups()
        .iter()
        .position(|g| g.id == "sound")
        .unwrap();
    hit(&mut m, Act::Menu(Command::Open(View::Category(sound))), 40);
    hit(&mut m, Act::Menu(Command::Open(View::Leaf("tone"))), 70);
    m
}

#[test]
fn native_tone_requires_both_masks_per_row_and_keeps_preamp_local() {
    let mut m = native_tone_page();
    let rows = [
        Command::Slide("boost"),
        Command::Tap("loudness"),
        Command::Tap("leveler"),
        Command::Tap("retriever"),
    ];
    for (valid, editable) in [(0, 0), (0, 15), (15, 0), (15, 5), (10, 15), (15, 15)] {
        m.panel.native_tone_valid = valid;
        m.panel.native_tone_editable = editable;
        m.paint();
        let frame = m.frame.as_ref().unwrap();
        assert_compact_frame_clean(frame, "tone");
        for (index, row) in rows.iter().enumerate() {
            assert_eq!(
                frame.center(Act::Menu(*row)).is_some(),
                valid & editable & (1 << index) != 0,
                "{row:?} valid={valid} editable={editable}"
            );
        }
        assert!(frame.center(Act::Menu(Command::Slide("preamp"))).is_some());
    }

    m.panel.native_tone_editable = 0;
    m.paint();
    hit(&mut m, Act::Menu(Command::Delta("preamp", -1)), 100);
    assert_eq!(m.panel.settings.value("preamp"), -1);
    let before = m.snapshot().unwrap();
    for cmd in [
        Command::Delta("boost", 1),
        Command::Slide("boost"),
        Command::Tap("loudness"),
        Command::Open(View::Choices("leveler")),
        Command::Choose("retriever", 1),
    ] {
        m.panel.menu_action(cmd, 672);
        assert_eq!(m.panel.menu.current(), Some(View::Leaf("tone")));
    }
    assert_eq!(m.snapshot().unwrap(), before);
}

#[test]
fn native_tone_rechecks_locks_during_drag_and_open_choices() {
    let mut m = native_tone_page();
    let focus = m.focus;
    m.panel.native_tone_valid = 15;
    m.panel.native_tone_editable = 15;
    m.paint();
    let (x, y) = m
        .frame
        .as_ref()
        .unwrap()
        .center(Act::Menu(Command::Slide("boost")))
        .unwrap();
    m.input(focus, Input::Down(x as u16, y as u16), 100)
        .unwrap();
    m.panel.native_tone_editable &= !1;
    // The old hitbox may still exist when the release is delivered.
    let flags = m.input(focus, Input::Up(x as u16, y as u16), 120).unwrap();
    assert_eq!(flags & (PROFILE | SOUND), 0);
    assert_eq!(m.panel.settings.value("boost"), 0);
    m.panel.native_tone_editable |= 1;
    m.paint();
    hit(&mut m, Act::Menu(Command::Delta("boost", 1)), 160);
    assert_eq!(m.panel.settings.value("boost"), 1);

    for (i, id) in ["loudness", "leveler", "retriever"].into_iter().enumerate() {
        let ms = 300 + i as u32 * 300;
        let bit = 2 << i;
        hit(&mut m, Act::Menu(Command::Tap(id)), ms);
        let choice = Act::Menu(Command::Choose(id, 1));
        let (x, y) = m.frame.as_ref().unwrap().center(choice).unwrap();
        m.input(focus, Input::Down(x as u16, y as u16), ms + 40)
            .unwrap();
        m.panel.native_tone_valid &= !bit;
        let flags = m
            .input(focus, Input::Up(x as u16, y as u16), ms + 60)
            .unwrap();
        assert_eq!(flags & (PROFILE | SOUND), 0);
        assert_eq!(m.panel.menu.current(), Some(View::Choices(id)));
        assert_eq!(m.panel.settings.value(id), 0);
        m.panel.native_tone_valid |= bit;
        m.panel.native_tone_editable &= !bit;
        m.paint();
        let frame = m.frame.as_ref().unwrap();
        assert_compact_frame_clean(frame, id);
        assert!(!frame
            .hits
            .iter()
            .any(|(_, act)| matches!(act, Act::Menu(Command::Choose(..)))));
        assert_eq!(m.apply(choice, 0, 0) & (PROFILE | SOUND), 0);
        m.panel.native_tone_editable |= bit;
        m.paint();
        hit(&mut m, choice, ms + 200);
        assert_eq!(m.panel.settings.value(id), 1);
        assert_eq!(m.panel.menu.current(), Some(View::Leaf("tone")));
    }
}

#[test]
fn native_profiles_and_resets_preserve_pioneer_tone_readback() {
    let mut p = native_opened().panel;
    p.native_tone_valid = 15;
    p.native_tone_editable = 5;
    let values = [
        ("boost", 5),
        ("loudness", 3),
        ("leveler", 1),
        ("retriever", 2),
    ];
    p.settings.save_sound();
    for (key, value) in values {
        p.settings.set(key, value);
    }
    for action in ["load_audio", "reset_audio", "reset_all"] {
        p.settings.set("preamp", -3);
        p.menu_action(Command::Confirm(action), 0);
        assert_eq!(p.settings.value("preamp"), 0);
        for (key, value) in values {
            assert_eq!(p.settings.value(key), value, "{action} changed {key}");
        }
    }
}

#[test]
fn native_picture_dimmer_and_reset_can_request_light_without_selecting_a_source() {
    let mut m = native_opened();
    let edit = |m: &mut Home, cmd| m.apply(Act::Menu(cmd), 0, 0) & (LIGHT | SOURCE);
    assert_eq!(edit(&mut m, Command::Delta("black", 1)), 0);
    assert_eq!(edit(&mut m, Command::Delta("picture_step", -12)), LIGHT);
    assert_eq!(edit(&mut m, Command::Confirm("reset_picture")), LIGHT);
    m.panel.settings.set("picture_source", 7);
    assert_eq!(edit(&mut m, Command::Delta("picture_step", -12)), 0);
    assert_eq!(edit(&mut m, Command::Confirm("reset_picture")), 0);
}

#[test]
fn native_menu_distinguishes_usb_sessions_from_unmeasured_status() {
    let mut m = native_opened();
    let read =
        |p: &Panel, id: &str| p.menu_readout(catalog::item(id).unwrap(), p.settings.value(id));
    assert_eq!(read(&m.panel, "picture_source"), "Local · Apple CarPlay");
    m.panel.settings.mixer.choose_source(3);
    assert_eq!(read(&m.panel, "picture_source"), "Local · Radio");
    m.panel.settings.set("picture_source", 2);
    assert_eq!(read(&m.panel, "picture_source"), "Android Auto");

    for (status, carplay, android) in [
        (None, "Wi-Fi unknown", "Wi-Fi unknown"),
        (Some([1, 1, 1, 1, 3]), "Session ready", "Wi-Fi unknown"),
        (Some([1, 1, 0, 1, 3]), "Session blocked", "Wi-Fi unknown"),
        (Some([1, 2, 2, 2, 3]), "Wi-Fi unknown", "Session ready"),
        (Some([1, 2, 0, 2, 3]), "Wi-Fi unknown", "Session blocked"),
        (Some([1, 1, 1, 1, 4]), "Wi-Fi unknown", "Wi-Fi unknown"),
    ] {
        m.phone(status.map(|bytes| Status::decode(bytes).unwrap()));
        assert_eq!(read(&m.panel, "carplay"), carplay);
        assert_eq!(read(&m.panel, "android"), android);
        for id in ["wifi", "wifi_status"] {
            assert_eq!(read(&m.panel, id), "Wi-Fi status unknown");
        }
        for id in ["frame_rate", "resolution"] {
            assert_eq!(read(&m.panel, id), "Not measured");
        }
    }
    assert_eq!(read(&m.panel, "version"), "Waiting for telemetry");
    assert_eq!(read(&m.panel, "custom_ready"), "Waiting for receiver");
    assert_eq!(read(&m.panel, "bt_store"), "Waiting for BT");
    assert_eq!(read(&m.panel, "run_measure"), "Parked + Pioneer mic");
}

#[test]
fn native_firmware_update_reviews_once_and_returns_to_status() {
    use crate::bridge::{NativeTelemetry, AVH_ACT_SYSTEM_INFO};
    let mut m = native_opened();
    let review = Act::Menu(Command::Tap("updater"));
    let open = Act::Menu(Command::Confirm("updater"));
    let status = Some(View::Leaf("update"));
    m.apply(Act::Show(Page::Settings), 0, 0);
    m.apply(Act::Menu(Command::Open(View::Leaf("info"))), 0, 0);
    hit(&mut m, Act::Menu(Command::Tap("update")), 10);
    assert_eq!(m.panel.menu.current(), status);
    assert!(m.frame.as_ref().unwrap().center(review).is_none());

    let mut ready = NativeTelemetry {
        top_window: 43,
        cam_mode: 0,
        parking_brake: 2,
        front_source: 1,
        ..Default::default()
    };
    ready.fw_main[..5].copy_from_slice(b"08.13");
    m.panel.telemetry = Some(NativeTelemetry {
        front_source: 16,
        ..ready
    });
    m.paint();
    assert_eq!(
        m.panel.menu_readout(catalog::item("version").unwrap(), 0),
        "08.13"
    );
    assert!(m.frame.as_ref().unwrap().center(review).is_none());
    m.apply(Act::SourceOff(6), 0, 0);
    assert!(m.native_actions.is_empty());
    hit(&mut m, Act::SourceOff(16), 40);
    assert_eq!(
        m.native_actions.pop_front(),
        Some((AVH_ACT_SOURCE_OFF, 16, 56))
    );
    assert!(m.frame.as_ref().unwrap().center(review).is_none());
    m.panel.telemetry = Some(ready);
    m.paint();
    m.apply(open, 0, 0);
    assert!(m.native_actions.is_empty());
    hit(&mut m, review, 70);
    assert_eq!(m.panel.menu.current(), Some(View::UpdateReview));
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "update-review");
    hit(&mut m, Act::Menu(Command::Back), 100);
    assert_eq!(m.panel.menu.current(), status);
    assert!(m.native_actions.is_empty());

    for blocked in [
        NativeTelemetry {
            parking_brake: 1,
            ..ready
        },
        NativeTelemetry {
            parking_brake: 0,
            ..ready
        },
        NativeTelemetry {
            front_source: 0,
            ..ready
        },
        NativeTelemetry {
            front_source: 7,
            ..ready
        },
        NativeTelemetry {
            front_source: 16,
            ..ready
        },
        NativeTelemetry {
            top_window: 17,
            ..ready
        },
        NativeTelemetry {
            cam_mode: 2,
            ..ready
        },
        NativeTelemetry {
            vol_osd_active: 1,
            ..ready
        },
        NativeTelemetry {
            bt_hfp_state: 2,
            ..ready
        },
        NativeTelemetry {
            carplay_raw: 1,
            ..ready
        },
        NativeTelemetry {
            aap_connected: 1,
            ..ready
        },
        NativeTelemetry {
            ext_mode: 3,
            ..ready
        },
    ] {
        m.panel.telemetry = Some(ready);
        m.apply(review, 0, 0);
        assert_eq!(m.panel.menu.current(), Some(View::UpdateReview));
        m.panel.telemetry = Some(blocked);
        m.paint();
        assert!(m.frame.as_ref().unwrap().center(open).is_none());
        m.apply(open, 0, 0);
        assert!(m.native_actions.is_empty());
        assert_eq!(m.panel.menu.current(), status);
    }
    m.panel.telemetry = Some(ready);
    m.paint();
    hit(&mut m, review, 130);
    m.release(m.focus).unwrap();
    m.acquire().unwrap();
    assert_eq!(m.panel.menu.current(), status);
    assert!(m.native_actions.is_empty());
    m.panel.telemetry = Some(ready);
    m.paint();
    hit(&mut m, review, 160);
    hit(&mut m, open, 190);
    m.apply(open, 0, 0);
    assert_eq!(
        m.native_actions.pop_front(),
        Some((AVH_ACT_SYSTEM_INFO, 0, 0))
    );
    assert!(m.native_actions.is_empty());
    m.release(m.focus).unwrap();
    m.acquire().unwrap();
    assert_eq!(m.panel.menu.current(), status);
    assert!(m.frame.as_ref().unwrap().center(review).is_none());
}

#[test]
fn native_slope_choices_start_unselected_and_both_send_explicit_edits() {
    let selected = |m: &Home| {
        let frame = m.frame.as_ref().unwrap();
        [0, 1].map(|index| {
            let (x, y) = frame
                .center(Act::Menu(Command::Choose("lp_order", index)))
                .unwrap();
            // Sample the selected tile's background, clear of the label and check.
            let px = frame.p.pixels.pixel(x as u32, y as u32).unwrap();
            u32::from_be_bytes([0, px.red(), px.green(), px.blue()]) == frame.p.t.shade
        })
    };
    let mut m = native_opened();
    m.panel.settings.mixer.set_sub(1);
    m.apply(Act::Show(Page::Settings), 0, 0);
    m.apply(Act::Menu(Command::Open(View::Leaf("filters"))), 0, 0);
    hit(&mut m, Act::Menu(Command::Tap("lp_order")), 20);
    assert_eq!(selected(&m), [false, false]);
    for (index, ms) in [(1, 200), (0, 500)] {
        let flags = hit(&mut m, Act::Menu(Command::Choose("lp_order", index)), ms);
        assert_ne!(flags & SOUND, 0);
        assert_eq!(m.sound_intent.flags, INTENT_SUB_SLOPE);
        assert_eq!(m.panel.settings.value("lp_order"), index);
        hit(&mut m, Act::Menu(Command::Tap("lp_order")), ms + 150);
        assert_eq!(selected(&m), [index == 0, index == 1]);
    }
}

#[test]
fn native_subwoofer_shortcuts_show_the_quantity_for_each_page() {
    let mut p = native_opened().panel;
    p.settings.mixer.set_trim(-4);
    p.settings.mixer.set_delay(20);
    p.settings.mixer.set_cutoff(1);
    for (leaf, expected) in [
        ("speakers", "-4 dB"),
        ("timing", "1.46 ms"),
        ("filters", "31.5 Hz"),
    ] {
        p.menu_action(Command::Open(View::Leaf(leaf)), 0);
        let row = catalog::page(leaf)
            .unwrap()
            .rows
            .iter()
            .find(|r| r.id == "subwoofer")
            .unwrap();
        p.settings.mixer.set_sub(1);
        assert_eq!(p.menu_readout(row, 0), expected);
        p.settings.mixer.set_sub(0);
        assert_eq!(p.menu_readout(row, 0), "Off");
    }
}

#[test]
fn native_wireless_setup_opens_pairing_without_authorizing_or_opening_a_session() {
    use avh_state::wireless::{ACTIVE, AP, INVALID_REPORT, LINK, PAIR, USB_ONLY};
    let mut m = native_opened();
    hit(&mut m, Act::Source(1), 20);
    let pair = Act::OpenSourceSetting("bt_scan");
    let open = Act::Menu(Command::Tap("android"));
    assert_eq!(hit(&mut m, pair, 60) & (POLICY | SOURCE), 0);
    assert_eq!(m.panel.menu.current(), Some(View::PairPhone));
    assert!(m.native_actions.is_empty());
    m.apply(Act::Menu(Command::Back), 0, 0);
    assert_eq!(m.panel.page, Page::Phone(Mode::Android));

    for (state, configured, platform, can_pair) in [
        (USB_ONLY, 0, 0, false),
        (PAIR, 1, 0, false),
        (PAIR, 2, 0, true),
        (AP, 2, 2, false),
        (LINK, 2, 2, false),
        (ACTIVE, 2, 2, false),
        (ACTIVE, 1, 2, false),
    ] {
        m.panel.telemetry = Some(crate::bridge::NativeTelemetry {
            wifi_state: state,
            wifi_configured: configured,
            wifi_platform: platform,
            ..Default::default()
        });
        let frame = m.panel.render();
        assert_eq!(frame.center(pair).is_some(), can_pair);
        assert!(frame.center(open).is_none());
        assert_compact_frame_clean(&frame, "projection pairing");
    }
    assert_eq!(m.panel.wireless_report().state, INVALID_REPORT);
}

#[test]
fn native_usb_projection_discovery_never_exposes_wireless_policy_controls() {
    let mut m = native_opened();
    let cp_usb = Status::decode([1, 1, 1, 1, 3]).unwrap();
    let aa_usb = Status::decode([1, 2, 2, 2, 3]).unwrap();
    let aa_blocked = Status::decode([1, 2, 0, 2, 3]).unwrap();

    // Discovery on Home repaints to show USB status cleanly without clipping.
    assert_eq!(m.phone(Some(cp_usb)), FRAME);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "home-cp-usb");
    assert_eq!(m.phone(Some(aa_blocked)), FRAME);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "home-aa-blocked");

    // Active allowed USB CarPlay page exposes Open USB session + Pioneer, never Allow/Pause.
    m.phone(Some(cp_usb));
    let flags = hit(&mut m, Act::Source(0), 20);
    assert_eq!(flags & (FRAME | SOURCE | QUERY), FRAME | SOURCE | QUERY);
    assert_eq!(flags & POLICY, 0);
    {
        let f = m.frame.as_ref().unwrap();
        assert!(f.center(Act::Allow(Mode::Apple, true)).is_none());
        assert!(f.center(Act::Allow(Mode::Apple, false)).is_none());
        assert!(f.center(Act::Menu(Command::Tap("carplay"))).is_some());
        assert!(f.center(Act::Pioneer).is_some());
        assert_compact_frame_clean(f, "phone-cp-usb-connected");
    }
    // Re-opening USB session from Page::Phone emits SOURCE | QUERY and never POLICY.
    let reopen = hit(&mut m, Act::Menu(Command::Tap("carplay")), 60);
    assert_eq!(reopen & (FRAME | SOURCE | QUERY), FRAME | SOURCE | QUERY);
    assert_eq!(reopen & POLICY, 0);

    // Direct Allow action in factory_home must fail closed with zero POLICY emission.
    let allow_flags = m.apply(Act::Allow(Mode::Apple, false), 0, 0);
    assert_eq!(allow_flags & POLICY, 0);
    assert_eq!(m.status().policy, 0);

    // Switching projection to Android Auto blocked / allowed / disconnected stays clean.
    assert_eq!(m.phone(Some(aa_usb)), FRAME);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "phone-cp-while-aa-active");
    hit(&mut m, Act::Show(Page::Home), 100);
    hit(&mut m, Act::Source(1), 130);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "phone-aa-usb-connected");
    let before = m.panel.render();
    let mut tel = crate::bridge::NativeTelemetry::default();
    tel.proj_phone_name[..5].copy_from_slice(b"Track");
    m.panel.telemetry = Some(tel);
    assert!(
        before.p.pixels.data() == m.panel.render().p.pixels.data(),
        "media titles must not replace the USB status"
    );
    m.panel.telemetry = None;
    assert_eq!(m.phone(Some(aa_blocked)), FRAME);
    assert!(m
        .frame
        .as_ref()
        .unwrap()
        .center(Act::Menu(Command::Tap("android")))
        .is_none());
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "phone-aa-usb-blocked");
    assert_eq!(m.phone(None), FRAME);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "phone-aa-usb-none");

    // Settings -> Phone & Bluetooth -> Projection & Device stay clean on USB projection updates.
    let phones = catalog::groups()
        .iter()
        .position(|g| g.id == "phones")
        .unwrap();
    hit(&mut m, Act::Show(Page::Settings), 170);
    hit(
        &mut m,
        Act::Menu(Command::Open(View::Category(phones))),
        200,
    );
    hit(
        &mut m,
        Act::Menu(Command::Open(View::Leaf("projection"))),
        230,
    );
    assert_eq!(m.phone(Some(cp_usb)), FRAME);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "settings-projection-usb");
    hit(&mut m, Act::Menu(Command::Back), 260);
    hit(&mut m, Act::Menu(Command::Open(View::Leaf("device"))), 290);
    assert_eq!(m.phone(Some(aa_usb)), FRAME);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "settings-device-usb");
}

#[test]
fn native_home_selection_requires_confirmed_state_and_preserves_arrangement() {
    let badge_drawn = |frame: &Frame, slot: usize| -> bool {
        let cx = 222 + 236 * (slot % 3);
        let cy = 176 + 196 * (slot / 3);
        let y = cy - 22;
        let pixels = frame.p.pixels.data();
        let badge = [
            (frame.p.t.key >> 16) as u8,
            (frame.p.t.key >> 8) as u8,
            frame.p.t.key as u8,
            255,
        ];
        // Sample the outer edge of the checkmark badge (outside main radius 36, above label).
        (y + 23..=y + 29).any(|py| {
            (cx + 29..=cx + 35).any(|px| {
                let idx = (py * 840 + px) * 4;
                pixels[idx..idx + 4] == badge
            })
        })
    };

    // 1. Default boot (active_source == 0, connection == None, now == None):
    //    no tile shows a checked/active badge without confirmed evidence.
    let mut m = native_opened();
    let default_home = m.frame.as_ref().unwrap().p.pixels.data().to_vec();
    for slot in 0..6 {
        assert!(
            !badge_drawn(m.frame.as_ref().unwrap(), slot),
            "slot {slot} unexpectedly checked at boot"
        );
    }
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "home-default-unconfirmed");

    // 2. Previously tapped source (Radio = 3) after suspend/resume without confirmed playback
    //    must still show no checked tile on native Home.
    hit(&mut m, Act::Source(3), 20);
    let f = m.focus;
    m.release(f).unwrap();
    m.acquire().unwrap();
    assert_eq!(m.panel.page, Page::Home);
    assert_eq!(
        m.frame.as_ref().unwrap().p.pixels.data(),
        default_home.as_slice()
    );

    // 3. Blocked wired Android Auto (step = Transport, allowed = 0) shows subtitle only, no check.
    let aa_blocked = Status::decode([1, 2, 0, 2, 3]).unwrap();
    assert_eq!(m.phone(Some(aa_blocked)), FRAME);
    assert_ne!(
        m.frame.as_ref().unwrap().p.pixels.data(),
        default_home.as_slice()
    );
    assert!(!badge_drawn(m.frame.as_ref().unwrap(), 0));
    assert!(!badge_drawn(m.frame.as_ref().unwrap(), 1));
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "home-aa-blocked-no-check");

    // 4. Confirmed active & allowed wired CarPlay / Android Auto marks only the confirmed tile.
    let cp_usb = Status::decode([1, 1, 1, 1, 3]).unwrap();
    assert_eq!(m.phone(Some(cp_usb)), FRAME);
    assert!(badge_drawn(m.frame.as_ref().unwrap(), 0));
    assert!(!badge_drawn(m.frame.as_ref().unwrap(), 1));
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "home-cp-active-checked");

    let aa_usb = Status::decode([1, 2, 2, 2, 3]).unwrap();
    assert_eq!(m.phone(Some(aa_usb)), FRAME);
    assert!(!badge_drawn(m.frame.as_ref().unwrap(), 0));
    assert!(badge_drawn(m.frame.as_ref().unwrap(), 1));
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "home-aa-active-checked");

    // Clearing projection clears the active check again.
    assert_eq!(m.phone(None), FRAME);
    assert!(!badge_drawn(m.frame.as_ref().unwrap(), 0));
    assert!(!badge_drawn(m.frame.as_ref().unwrap(), 1));

    // 5. Arrangement mode still highlights the selected tile to swap and exits cleanly.
    hit(&mut m, Act::Arrange, 60);
    hit(&mut m, Act::Source(0), 90);
    assert_eq!(m.panel.first, Some(0));
    assert!(badge_drawn(m.frame.as_ref().unwrap(), 0));
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "home-arrange-selected");
    hit(&mut m, Act::Source(1), 120);
    assert_eq!(m.panel.settings.mixer.source_at(0), 1);
    assert_eq!(m.panel.settings.mixer.source_at(1), 0);
    hit(&mut m, Act::Arrange, 150);
    assert!(!m.panel.arranging);
    assert!(!badge_drawn(m.frame.as_ref().unwrap(), 0));
    assert!(!badge_drawn(m.frame.as_ref().unwrap(), 1));

    // Portable mode (factory_home = false) still marks active_source on Home as before.
    let p = opened();
    assert!(p.frame.as_ref().unwrap().center(Act::Pioneer).is_none());
}

#[test]
fn native_home_av_badge_repaints_only_on_availability_toggle() {
    let badge_drawn = |frame: &Frame, slot: usize| -> bool {
        let cx = 222 + 236 * (slot % 3);
        let cy = 176 + 196 * (slot / 3);
        let y = cy - 22;
        let pixels = frame.p.pixels.data();
        let badge = [
            (frame.p.t.key >> 16) as u8,
            (frame.p.t.key >> 8) as u8,
            frame.p.t.key as u8,
            255,
        ];
        (y + 23..=y + 29).any(|py| {
            (cx + 29..=cx + 35).any(|px| {
                let idx = (py * 840 + px) * 4;
                pixels[idx..idx + 4] == badge
            })
        })
    };

    // Select Radio (source 3), suspend, and resume onto native Home with a live Radio session.
    let mut m = native_opened();
    hit(&mut m, Act::Source(3), 20);
    let old_focus = m.focus;
    m.release(old_focus).unwrap();
    m.acquire().unwrap();
    assert_eq!(m.panel.page, Page::Home);
    let focus = m.focus;
    let session = m.status().session;
    assert_ne!(session, 0);
    assert!(!badge_drawn(m.frame.as_ref().unwrap(), 3));

    // Confirmed availability (state 0 -> PLAYING) repaints native Home and draws Radio badge.
    let mut r = crate::media::Now {
        session,
        source: 3,
        item: 1,
        state: crate::media::PLAYING,
        caps: 0,
        modes: 0,
        position_ms: 0,
        duration_ms: 0,
        band: 0,
        khz: 98300,
        presets: [0; 6],
        title: [0; 96],
        artist: [0; 96],
    };
    assert_eq!(m.playback(focus, r), Ok(FRAME));
    assert!(badge_drawn(m.frame.as_ref().unwrap(), 3));

    // Exact duplicate and metadata-only updates (state stays non-zero) do not repaint.
    assert_eq!(m.playback(focus, r), Ok(0));
    r.item = 2;
    r.khz = 101100;
    r.state = crate::media::READY;
    assert_eq!(m.playback(focus, r), Ok(0));
    assert!(badge_drawn(m.frame.as_ref().unwrap(), 3));

    // Availability toggle back to unavailable repaints, clears badge, and preserves active contact.
    m.input(focus, Input::Down(100, 100), 40).unwrap();
    assert!(m.pressed.is_some());
    r.item = 0;
    r.state = 0;
    r.khz = 0;
    assert_eq!(m.playback(focus, r), Ok(FRAME));
    assert!(!badge_drawn(m.frame.as_ref().unwrap(), 3));
    assert_eq!(m.focus, focus);
    assert!(m.pressed.is_some());

    // Duplicate unavailable update does not repaint.
    assert_eq!(m.playback(focus, r), Ok(0));

    // Portable path (factory_home = false) remains unchanged (no Home repaint on playback).
    let mut p = opened();
    hit(&mut p, Act::Source(3), 20);
    hit(&mut p, Act::Show(Page::Home), 50);
    let pf = p.focus;
    let ps = p.status().session;
    assert_eq!(p.panel.page, Page::Home);
    let pr = crate::media::Now {
        session: ps,
        source: 3,
        item: 1,
        state: crate::media::PLAYING,
        caps: 0,
        modes: 0,
        position_ms: 0,
        duration_ms: 0,
        band: 0,
        khz: 98300,
        presets: [0; 6],
        title: [0; 96],
        artist: [0; 96],
    };
    assert_eq!(p.playback(pf, pr), Ok(0));
}

#[test]
fn native_clock_home_pill_offsets_and_valid_lost_transitions() {
    // 1. Saved profile with Schedule trigger must NOT trigger scheduled dimming at local == 0.
    let mut preset = Settings::default();
    preset.set("trigger", 1);
    let mut start_zero = Home::start(&preset.encode().unwrap(), 0, None).unwrap();
    start_zero.panel.factory_home = true;
    start_zero.acquire().unwrap();
    assert!(start_zero.panel.time_unset);
    assert!(!start_zero.panel.settings.mixer.night());
    assert!(start_zero
        .frame
        .as_ref()
        .unwrap()
        .center(Act::Clock)
        .is_none());

    // 2. Native start with valid RTC time (10:08 daytime), default clock = Off.
    let mut m = native_opened();
    assert_eq!(m.clock(NOW, Some(false)).unwrap(), 0);
    assert!(!m.panel.time_unset);
    assert!(m.frame.as_ref().unwrap().center(Act::Clock).is_none());

    let cat_index = |id: &str| catalog::groups().iter().position(|g| g.id == id).unwrap();
    let open_leaf = |m: &mut Home, cat_id: &str, leaf_id: &'static str, ms: &mut u32| {
        hit(m, Act::Show(Page::Settings), *ms);
        *ms += 30;
        hit(
            m,
            Act::Menu(Command::Open(View::Category(cat_index(cat_id)))),
            *ms,
        );
        *ms += 30;
        hit(m, Act::Menu(Command::Open(View::Leaf(leaf_id))), *ms);
        *ms += 30;
    };

    // With clock = Off, clock_style is blocked (no inert control).
    let mut ms = 10;
    open_leaf(&mut m, "visual", "wallpaper", &mut ms);
    assert!(m
        .frame
        .as_ref()
        .unwrap()
        .center(Act::Menu(Command::Tap("clock_style")))
        .is_none());

    // Enable 12-hour clock + date order + dial style.
    open_leaf(&mut m, "system", "date_time", &mut ms);
    hit(&mut m, Act::Menu(Command::Tap("clock")), ms);
    ms += 30;
    hit(&mut m, Act::Menu(Command::Choose("clock", 1)), ms);
    ms += 30;
    hit(&mut m, Act::Menu(Command::Tap("date_order")), ms);
    ms += 30;
    hit(&mut m, Act::Menu(Command::Choose("date_order", 1)), ms);
    ms += 30;
    open_leaf(&mut m, "visual", "wallpaper", &mut ms);
    hit(&mut m, Act::Menu(Command::Tap("clock_style")), ms);
    ms += 30;
    hit(&mut m, Act::Menu(Command::Choose("clock_style", 1)), ms);
    ms += 30;

    // Return to Home: compact clock appears before Pioneer; existing controls stay exact.
    hit(&mut m, Act::Show(Page::Home), ms);
    ms += 30;
    {
        let f = m.frame.as_ref().unwrap();
        assert_eq!(f.center(Act::Clock), Some((394, 42)));
        assert_eq!(f.center(Act::Pioneer), Some((545, 42)));
        assert_eq!(f.center(Act::Palette), Some((662, 42)));
        assert_eq!(f.center(Act::Arrange), Some((758, 42)));
        assert_compact_frame_clean(f, "home-native-clock-dial");
    }

    // Minute advance repaints native Home clock.
    assert_eq!(m.clock(NOW + 1, Some(false)).unwrap(), FRAME);

    // Arrange mode hides extra clock text and preserves Pioneer.
    hit(&mut m, Act::Arrange, ms);
    ms += 30;
    {
        let f = m.frame.as_ref().unwrap();
        assert!(f.center(Act::Clock).is_none());
        assert_eq!(f.center(Act::Pioneer), Some((545, 42)));
        assert_compact_frame_clean(f, "home-native-arrange-no-clock");
    }
    hit(&mut m, Act::Arrange, ms);
    ms += 30;

    // Tapping compact clock opens date_time; Material offset edits and sync_clock resets it.
    hit(&mut m, Act::Clock, ms);
    ms += 30;
    assert_eq!(m.panel.page, Page::Settings);
    assert_eq!(m.panel.menu.current(), Some(View::Leaf("date_time")));
    hit(&mut m, Act::Menu(Command::Tap("set_clock")), ms);
    ms += 30;
    let base_hour = m.setting(m.revision, "time_hour").unwrap();
    hit(&mut m, Act::Menu(Command::Delta("time_hour", 1)), ms);
    ms += 30;
    assert_eq!(m.setting(m.revision, "time_hour").unwrap(), base_hour + 1);
    hit(&mut m, Act::Menu(Command::Back), ms);
    ms += 30;
    hit(&mut m, Act::Menu(Command::Tap("sync_clock")), ms);
    ms += 30;
    assert_eq!(m.setting(m.revision, "time_hour").unwrap(), base_hour);

    // Valid -> lost transition on Home repaints and removes the compact clock.
    hit(&mut m, Act::Show(Page::Home), ms);
    ms += 30;
    assert_eq!(
        m.frame.as_ref().unwrap().center(Act::Clock),
        Some((394, 42))
    );
    assert_eq!(m.clock(0, Some(false)).unwrap(), FRAME);
    assert!(m.panel.time_unset);
    assert!(m.frame.as_ref().unwrap().center(Act::Clock).is_none());

    // Lost -> valid transition on Home repaints and restores the compact clock.
    assert_eq!(m.clock(NOW, Some(false)).unwrap(), FRAME);
    assert_eq!(
        m.frame.as_ref().unwrap().center(Act::Clock),
        Some((394, 42))
    );
    // Valid -> lost transition while inside Dimmer trigger chooser repaints and disables Schedule.
    open_leaf(&mut m, "visual", "brightness", &mut ms);
    hit(&mut m, Act::Menu(Command::Tap("trigger")), ms);
    ms += 30;
    assert!(m
        .frame
        .as_ref()
        .unwrap()
        .center(Act::Menu(Command::Choose("trigger", 1)))
        .is_some());
    assert_eq!(m.clock(0, Some(false)).unwrap(), FRAME);
    assert!(m
        .frame
        .as_ref()
        .unwrap()
        .center(Act::Menu(Command::Choose("trigger", 1)))
        .is_none());
    // Direct Choose("trigger", 1) while invalid must fail closed without changing trigger or LIGHT.
    let before_rev = m.revision;
    let choose_flags = m.apply(Act::Menu(Command::Choose("trigger", 1)), 0, 0);
    assert_eq!(choose_flags & (PROFILE | LIGHT), 0);
    assert_eq!(m.revision, before_rev);
    assert_eq!(m.panel.settings.value("trigger"), 0);

    // Valid -> lost transition while inside Home clock chooser repaints and disables all choices.
    assert_eq!(m.clock(NOW, Some(false)).unwrap(), FRAME);
    open_leaf(&mut m, "system", "date_time", &mut ms);
    hit(&mut m, Act::Menu(Command::Tap("clock")), ms);
    assert!(m
        .frame
        .as_ref()
        .unwrap()
        .center(Act::Menu(Command::Choose("clock", 2)))
        .is_some());
    assert_eq!(m.clock(0, Some(false)).unwrap(), FRAME);
    for idx in 0..3 {
        assert!(m
            .frame
            .as_ref()
            .unwrap()
            .center(Act::Menu(Command::Choose("clock", idx)))
            .is_none());
    }
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "choices-clock-lost");
}

#[test]
fn native_trigger_switch_arms_light_even_when_brightness_unchanged() {
    let mut m = Home::start(&[], NOW, Some(false)).unwrap();
    m.panel.factory_home = true;
    m.acquire().unwrap();
    assert_eq!((m.status().brightness, m.status().night), (100, 0));

    let visual = catalog::groups()
        .iter()
        .position(|g| g.id == "visual")
        .unwrap();
    hit(&mut m, Act::Show(Page::Settings), 10);
    hit(&mut m, Act::Menu(Command::Open(View::Category(visual))), 40);
    hit(
        &mut m,
        Act::Menu(Command::Open(View::Leaf("brightness"))),
        70,
    );

    // Switching to Schedule during daytime keeps night=0 & brightness=100, yet emits LIGHT.
    hit(&mut m, Act::Menu(Command::Tap("trigger")), 100);
    let sched_flags = hit(&mut m, Act::Menu(Command::Choose("trigger", 1)), 130);
    assert_eq!(
        sched_flags & (FRAME | PROFILE | LIGHT),
        FRAME | PROFILE | LIGHT
    );
    assert_eq!((m.status().brightness, m.status().night), (100, 0));

    // Switching to Headlights while lights=Some(false) keeps night=0 & brightness=100, yet emits LIGHT.
    hit(&mut m, Act::Menu(Command::Tap("trigger")), 160);
    let head_flags = hit(&mut m, Act::Menu(Command::Choose("trigger", 2)), 190);
    assert_eq!(
        head_flags & (FRAME | PROFILE | LIGHT),
        FRAME | PROFILE | LIGHT
    );
    assert_eq!((m.status().brightness, m.status().night), (100, 0));
}

#[test]
fn native_brightness_slider_lateral_drift_tolerance_and_cancellation() {
    let mut m = native_opened();
    let f = m.focus;
    hit(&mut m, Act::Show(Page::Light), 10);
    assert_eq!(m.panel.settings.step(), 48);

    // 1. Deliberate long lateral swipe with 42 px vertical drift succeeds at default 32 px tolerance.
    m.input(f, Input::Down(650, 247), 40).unwrap();
    m.input(f, Input::Move(520, 265), 60).unwrap();
    m.input(f, Input::Move(350, 289), 80).unwrap();
    let flags = m.input(f, Input::Up(350, 289), 100).unwrap();
    assert_eq!(flags & (FRAME | PROFILE | LIGHT), FRAME | PROFILE | LIGHT);
    let after_step = m.panel.settings.step();
    assert!(after_step < 25, "expected lower step, got {after_step}");

    // 2. Excessive vertical drift (52 px > 44 px limit) still cancels cleanly.
    let rev = m.revision;
    m.input(f, Input::Down(350, 247), 140).unwrap();
    m.input(f, Input::Move(550, 299), 160).unwrap();
    assert_eq!(
        m.input(f, Input::Up(600, 299), 180).unwrap() & (PROFILE | LIGHT),
        0
    );
    assert_eq!((m.revision, m.panel.settings.step()), (rev, after_step));

    // 3. Short non-lateral vertical slip (dx = 10, dy = 38 > 32) still cancels.
    m.input(f, Input::Down(500, 247), 220).unwrap();
    m.input(f, Input::Move(510, 285), 240).unwrap();
    assert_eq!(
        m.input(f, Input::Up(510, 285), 260).unwrap() & (PROFILE | LIGHT),
        0
    );
    assert_eq!((m.revision, m.panel.settings.step()), (rev, after_step));

    // 4. Strict tolerance (24 px, setting 1) is respected: 30 px drift cancels even on long swipe.
    m.panel.settings.set("tolerance", 1);
    let rev2 = m.revision;
    m.input(f, Input::Down(650, 247), 300).unwrap();
    m.input(f, Input::Move(350, 277), 320).unwrap();
    assert_eq!(
        m.input(f, Input::Up(350, 277), 340).unwrap() & (PROFILE | LIGHT),
        0
    );
    assert_eq!((m.revision, m.panel.settings.step()), (rev2, after_step));

    // 5. EQ sliders remain at strict 32 px tolerance (38 px drift cancels).
    m.panel.settings.set("tolerance", 2);
    hit(&mut m, Act::Show(Page::Eq), 380);
    let eq_rev = m.revision;
    m.input(f, Input::Down(468, 264), 410).unwrap();
    m.input(f, Input::Move(618, 302), 430).unwrap();
    assert_eq!(
        m.input(f, Input::Up(618, 302), 450).unwrap() & (PROFILE | SOUND),
        0
    );
    assert_eq!(m.revision, eq_rev);

    // 6. Portable mode brightness slider keeps strict 32 px tolerance (38 px drift cancels).
    let mut p = opened();
    let pf = p.focus;
    hit(&mut p, Act::Show(Page::Light), 10);
    let p_rev = p.revision;
    p.input(pf, Input::Down(650, 247), 40).unwrap();
    p.input(pf, Input::Move(350, 285), 60).unwrap();
    assert_eq!(
        p.input(pf, Input::Up(350, 285), 80).unwrap() & (PROFILE | LIGHT),
        0
    );
    assert_eq!(p.revision, p_rev);
}

#[test]
fn expanded_eq_uses_all_lanes_and_only_commits_one_edit_on_release() {
    use crate::ui::Knob;
    let mut m = native_opened();
    let f = m.focus;
    hit(&mut m, Act::Show(Page::Eq), 10);
    hit(&mut m, Act::ExpandEq(true), 50);
    let frame = m.frame.as_ref().unwrap();
    assert_compact_frame_clean(frame, "full eq");
    assert!(frame.center(Act::Show(Page::Home)).is_none());
    for i in 0..13 {
        let (x, _) = frame.center(Act::Band(i)).unwrap();
        for y in [90, 208, 368] {
            assert_eq!(frame.pick(x, y), Some(Act::Band(i)));
        }
    }
    let baseline = m.sound_revision;
    // Tap near a label. A small vertical wobble must never adjust the sound.
    m.input(f, Input::Down(781, 350), 100).unwrap();
    m.input(f, Input::Up(779, 343), 125).unwrap();
    assert_eq!((m.panel.band, m.sound_revision), (12, baseline));
    m.input(f, Input::Down(85, 290), 200).unwrap();
    m.input(f, Input::Move(85, 254), 225).unwrap();
    m.input(f, Input::Move(85, 236), 250).unwrap();
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "full eq preview");
    assert_eq!(
        (m.panel.settings.mixer.gain(0), m.sound_revision),
        (0, baseline)
    );
    assert_eq!(
        m.input(f, Input::Up(85, 236), 280),
        Ok(FRAME | PROFILE | SOUND)
    );
    assert_eq!(m.panel.settings.mixer.gain(0), 6);
    hit(&mut m, Act::Undo, 320);
    assert_eq!(m.panel.settings.mixer.gain(0), 0);
    hit(&mut m, Act::Adjust(Knob::Equalize(0, 0), 1), 400);
    assert_eq!(m.panel.settings.mixer.gain(0), 2);
    hit(&mut m, Act::Adjust(Knob::Band, 1), 440);
    assert_eq!(m.panel.band, 1);
    m.input(f, Input::Down(143, 230), 510).unwrap();
    m.input(f, Input::Move(210, 190), 530).unwrap();
    m.input(f, Input::Up(210, 190), 550).unwrap();
    assert_eq!(m.panel.settings.mixer.gain(1), 0);
    m.input(f, Input::Back, 600).unwrap();
    assert!(!m.panel.expanded_eq && m.panel.fine);
    hit(&mut m, Act::ExpandEq(true), 650);
    hit(&mut m, Act::ExpandEq(false), 700);
    assert!(m
        .frame
        .as_ref()
        .unwrap()
        .center(Act::Show(Page::Home))
        .is_some());
}
#[test]
fn native_eq_band_down_gives_immediate_feedback_without_mutating_state_or_rerendering_duplicates() {
    let mut m = native_opened();
    let f = m.focus;
    hit(&mut m, Act::Show(Page::Eq), 10);
    assert!(!m.panel.fine);
    let baseline = m.frame.as_ref().unwrap().p.pixels.data().to_vec();
    let base_rev = m.revision;
    let base_sound_rev = m.sound_revision;
    let base_profile = m.snapshot().unwrap();

    // 1. Left compact edge (Band 0 at x=128): immediate visual feedback on DOWN, zero state edits.
    assert_eq!(m.input(f, Input::Down(128, 141), 40), Ok(FRAME));
    let held_band0 = m.frame.as_ref().unwrap().p.pixels.data().to_vec();
    assert_ne!(held_band0, baseline);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "eq-band0-down");
    assert_eq!(
        (m.revision, m.sound_revision, m.panel.fine),
        (base_rev, base_sound_rev, false)
    );
    assert_eq!(m.snapshot().unwrap(), base_profile);

    // Repeated identical / tiny-jitter samples while held do NOT re-render.
    assert_eq!(m.input(f, Input::Move(128, 141), 165), Ok(0));
    assert_eq!(m.input(f, Input::Move(130, 144), 290), Ok(0));

    // Cancel returns cleanly to the exact prior frame with zero state changes.
    assert_eq!(m.input(f, Input::Cancel, 310), Ok(FRAME));
    assert_eq!(
        m.frame.as_ref().unwrap().p.pixels.data(),
        baseline.as_slice()
    );
    assert_eq!(m.input(f, Input::Cancel, 320), Ok(0));
    assert_eq!((m.revision, m.sound_revision), (base_rev, base_sound_rev));

    // 2. Right compact edge (Band 12 at x=776): DOWN highlights cleanly; sideways drift cancels.
    assert_eq!(m.input(f, Input::Down(776, 141), 350), Ok(FRAME));
    assert_ne!(
        m.frame.as_ref().unwrap().p.pixels.data(),
        baseline.as_slice()
    );
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "eq-band12-down");
    assert_eq!(m.input(f, Input::Move(730, 141), 475), Ok(FRAME));
    assert_eq!(
        m.frame.as_ref().unwrap().p.pixels.data(),
        baseline.as_slice()
    );
    assert_eq!(m.input(f, Input::Up(730, 141), 500), Ok(0));
    assert_eq!(
        (m.revision, m.sound_revision, m.panel.fine),
        (base_rev, base_sound_rev, false)
    );
    assert_eq!(m.snapshot().unwrap(), base_profile);

    // 3. Clean tap on Band 12 selects it with zero gain or revision change.
    assert_eq!(m.input(f, Input::Down(776, 141), 540), Ok(FRAME));
    assert_eq!(m.input(f, Input::Up(776, 141), 560), Ok(FRAME));
    assert_eq!(
        (m.panel.band, m.panel.fine, m.panel.settings.mixer.gain(12)),
        (12, true, 0)
    );
    assert_eq!((m.revision, m.sound_revision), (base_rev, base_sound_rev));

    // 4. Vertical drag on Band 0 previews quantized steps without duplicate renders and commits on UP.
    assert_eq!(m.input(f, Input::Down(128, 141), 600), Ok(FRAME));
    assert_eq!(m.input(f, Input::Move(128, 109), 725), Ok(FRAME));
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "eq-band0-drag-preview");
    // Same quantized +8 dB step (dy 32 -> 33) avoids redundant repaint; state still uncommitted.
    assert_eq!(m.input(f, Input::Move(128, 108), 850), Ok(0));
    assert_eq!(
        (m.revision, m.sound_revision, m.panel.settings.mixer.gain(0)),
        (base_rev, base_sound_rev, 0)
    );
    let commit = m.input(f, Input::Up(128, 108), 900).unwrap();
    assert_eq!(commit, FRAME | PROFILE | SOUND);
    assert_eq!(m.panel.settings.mixer.gain(0), 8);
    assert_ne!(m.revision, base_rev);
    assert_ne!(m.sound_revision, base_sound_rev);

    // 5. Portable mode (factory_home = false) remains unchanged: DOWN does not preview.
    let mut p = opened();
    let pf = p.focus;
    hit(&mut p, Act::Show(Page::Eq), 10);
    assert_eq!(p.input(pf, Input::Down(128, 141), 40), Ok(0));
}

#[test]
fn native_display_slider_has_64px_touch_height_without_overlap() {
    let mut m = native_opened();
    let f = m.focus;
    hit(&mut m, Act::Show(Page::Light), 10);
    {
        let frame = m.frame.as_ref().unwrap();
        let rect = frame
            .hits
            .iter()
            .find(|(_, a)| *a == Act::Slide(crate::ui::Knob::Light))
            .map(|(r, _)| *r)
            .unwrap();
        assert_eq!(rect, crate::draw::Area(176, 215, 576, 64));
        assert_compact_frame_clean(frame, "display-64px-slider");
    }
    // Tap on expanded top (y=216) and bottom (y=278) edges both commit cleanly.
    m.input(f, Input::Down(300, 216), 40).unwrap();
    let top_flags = m.input(f, Input::Up(300, 216), 60).unwrap();
    assert_eq!(
        top_flags & (FRAME | PROFILE | LIGHT),
        FRAME | PROFILE | LIGHT
    );
    let step_low = m.panel.settings.step();
    assert!(step_low < 20);

    m.input(f, Input::Down(650, 278), 100).unwrap();
    let bot_flags = m.input(f, Input::Up(650, 278), 120).unwrap();
    assert_eq!(
        bot_flags & (FRAME | PROFILE | LIGHT),
        FRAME | PROFILE | LIGHT
    );
    assert!(m.panel.settings.step() > 35);

    // Portable mode preserves 56 px slider hitbox height.
    let mut p = opened();
    hit(&mut p, Act::Show(Page::Light), 10);
    let p_rect = p
        .frame
        .as_ref()
        .unwrap()
        .hits
        .iter()
        .find(|(_, a)| *a == Act::Slide(crate::ui::Knob::Light))
        .map(|(r, _)| *r)
        .unwrap();
    assert_eq!(p_rect, crate::draw::Area(176, 219, 576, 56));
}

#[test]
fn intelligent_eq_sends_the_linux_processor_id_and_preserves_menu_indices() {
    let mut m = native_opened();
    for (menu, processor) in [(0, 0), (1, 5), (2, 1), (3, 2)] {
        m.panel.settings.set("dolby_ieq", menu);
        m.queue_dap_sync();
        let (op, payload, width) = m.native_actions.pop_front().unwrap();
        assert_eq!(
            (op, (payload >> 4) & 7, width),
            (AVH_ACT_DAP_SYNC, processor, 100)
        );
        assert_eq!(m.panel.settings.value("dolby_ieq"), menu);
    }
}

#[test]
fn evolution_x_dolby_atmos_generates_hardware_eq_and_tone_intents() {
    let mut m = native_opened();
    // Grant all 4 tone fields valid & editable (boost, loudness, leveler, retriever).
    m.panel.native_tone_valid = 0x0f;
    m.panel.native_tone_editable = 0x0f;

    let spatial = catalog::groups()
        .iter()
        .position(|g| g.id == "spatial")
        .unwrap();
    hit(&mut m, Act::Show(Page::Settings), 10);
    hit(
        &mut m,
        Act::Menu(Command::Open(View::Category(spatial))),
        40,
    );
    hit(&mut m, Act::Menu(Command::Open(View::Leaf("atmos"))), 70);
    hit(&mut m, Act::Menu(Command::Tap("dolby_profile")), 100);

    // Choose Movie profile (index 2) -> enables Dolby, composes hardware 13-band GEQ + tone.
    let flags = hit(&mut m, Act::Menu(Command::Choose("dolby_profile", 2)), 130);
    assert_ne!(flags & SOUND, 0);
    assert_eq!(m.panel.settings.value("dolby_enable"), 1);
    assert_eq!(m.panel.settings.value("dolby_profile"), 2);

    let cfg = audio::dolby_config(&m.panel.settings);
    let expected = avh_controls::compose_hardware_dsp(cfg, [0; 13]);
    assert!(expected.apply_bands);
    assert_eq!(m.panel.settings.mixer.curve(), expected.bands);
    assert_eq!(m.sound_intent.eq_mask, 0x1fff);
    assert_ne!(m.sound_intent.flags & INTENT_EQ_BULK, 0);
    assert_eq!(
        m.panel.settings.value("boost"),
        i16::from(expected.bass_boost)
    );
    assert_eq!(
        m.panel.settings.value("loudness"),
        i16::from(expected.loudness)
    );
    assert_eq!(
        m.panel.settings.value("leveler"),
        i16::from(expected.leveler)
    );
    assert_eq!(
        m.panel.settings.value("retriever"),
        i16::from(expected.retriever)
    );
    assert_ne!(m.tone_intent, 0);
    assert_eq!(m.tone_edit_revision, m.sound_revision);

    // MixerState prepares cleanly with Dolby active.
    let mut pcm_engine =
        audio::MixerState::prepare(&m.panel.settings, m.sound_revision, 48000, 2, 2).unwrap();
    let input = [4000i16; 64];
    let mut output = [0i16; 64];
    assert_eq!(pcm_engine.process(&input, &mut output).unwrap(), 64);
}

#[test]
fn oneshot_brightness_preset_pills_emit_light_immediately() {
    let mut m = native_opened();
    hit(&mut m, Act::Show(Page::Light), 10);
    let mut ms = 40;
    for step in [6u8, 13, 25, 37, 48] {
        let flags = hit(&mut m, Act::LightStep(step), ms);
        ms += 40;
        assert_eq!(flags & (FRAME | LIGHT), FRAME | LIGHT, "step {step}");
        assert_eq!(m.panel.settings.step(), step);
        assert_eq!(
            m.native_actions.pop_front(),
            Some((AVH_ACT_DIMMER_PERSIST, 0, i32::from(step)))
        );
        assert_compact_frame_clean(m.frame.as_ref().unwrap(), &format!("light-step-{step}"));
    }
    // Re-tapping already-active 100% (step 48) still emits one-shot LIGHT and persists Day step 48.
    let repeat_flags = hit(&mut m, Act::LightStep(48), ms);
    assert_eq!(repeat_flags & (FRAME | LIGHT), FRAME | LIGHT);
    assert_eq!(
        m.native_actions.pop_front(),
        Some((AVH_ACT_DIMMER_PERSIST, 0, 48))
    );

    // Night mode persists with arg0 = 1.
    hit(&mut m, Act::Night(true), ms + 20);
    hit(&mut m, Act::LightStep(13), ms + 40);
    assert_eq!(
        m.native_actions.pop_front(),
        Some((AVH_ACT_DIMMER_PERSIST, 1, 13))
    );
    hit(&mut m, Act::Night(false), ms + 60);

    // Sunlight MUST NEVER emit AVH_ACT_DIMMER_PERSIST!
    m.native_actions.clear();
    hit(&mut m, Act::Sunlight, ms + 80);
    assert!(m.panel.sunlight);
    assert!(m.native_actions.is_empty());
    hit(&mut m, Act::Sunlight, ms + 100);
    assert!(!m.panel.sunlight);
    assert!(m.native_actions.is_empty());

    // Screen off button queues AVH_ACT_DISPLAY_OFF.
    hit(&mut m, Act::DisplayOff, ms + 120);
    assert_eq!(
        m.native_actions.pop_front(),
        Some((AVH_ACT_DISPLAY_OFF, 0, 0))
    );
}

#[test]
fn native_player_uses_hardware_volume_hud_and_resumes_after_interruption() {
    use crate::bridge::{AVH_MUTE_ATT, AVH_MUTE_CLEAR, AVH_MUTE_MUTED};
    use crate::media::{Now, PLAYBACK, PLAYING, REPEAT, SEEK, SHUFFLE, SKIP};

    let mut m = native_opened();
    let focus = m.focus;
    hit(&mut m, Act::Source(2), 10);
    let mut live = Now {
        session: m.status().session,
        source: 2,
        item: 7,
        state: PLAYING,
        caps: PLAYBACK | SKIP | SEEK | SHUFFLE | REPEAT,
        modes: SHUFFLE,
        position_ms: 42_000,
        duration_ms: 210_000,
        band: 0,
        khz: 0,
        presets: [0; 6],
        title: [0; 96],
        artist: [0; 96],
    };
    live.title[..10].copy_from_slice(b"Atmos Demo");
    live.artist[..7].copy_from_slice(b"Pioneer");
    assert_eq!(m.playback(focus, live), Ok(FRAME));
    {
        let f = m.frame.as_ref().unwrap();
        assert!(f
            .center(Act::Media(crate::media::Transport::Pause))
            .is_some());
        assert!(f
            .center(Act::Media(crate::media::Transport::Next))
            .is_some());
        assert!(f.center(Act::OpenPioneerSource).is_some());
        assert!(f.center(Act::MasterVol(-1)).is_none());
        assert!(f.center(Act::MasterVol(1)).is_none());
        assert!(!f.hits.iter().any(|(_, a)| matches!(a, Act::MasterMute(_))));
        assert_compact_frame_clean(f, "native-live-player");
    }

    // The only stock action on the player is the top-bar shortcut.
    for x in [154, 234, 314] {
        assert!(m.frame.as_ref().unwrap().pick(x, 438).is_none());
    }
    hit(&mut m, Act::OpenPioneerSource, 170);
    assert_eq!(
        m.native_actions.pop_front(),
        Some((AVH_ACT_OPEN_PIONEER_SRC, 2, 0))
    );

    // Floating Volume HUD draws cleanly over any page and changes top-center pixels.
    let without_hud = m.frame.as_ref().unwrap().p.pixels.data().to_vec();
    m.panel.master_vol = Some(22);
    m.panel.mute_mode = AVH_MUTE_CLEAR;
    m.panel.vol_hud_active = true;
    m.paint();
    assert_ne!(
        m.frame.as_ref().unwrap().p.pixels.data(),
        without_hud.as_slice()
    );
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "player-vol-hud");

    for mute in [AVH_MUTE_MUTED, AVH_MUTE_ATT] {
        m.panel.mute_mode = mute;
        m.paint();
        assert_compact_frame_clean(
            m.frame.as_ref().unwrap(),
            &format!("player-hud-mute-{mute}"),
        );
    }
    m.release(focus).unwrap();
    assert_ne!(m.acquire().unwrap() & QUERY, 0);
    assert_eq!(m.panel.page, Page::Player);
    assert!(m.panel.now.is_none());
    assert!(m.native_actions.is_empty());
    assert_eq!(m.playback(m.focus, live), Err(STALE));
    live.session = m.session;
    assert_eq!(m.playback(m.focus, live), Ok(FRAME));
    assert_eq!(m.panel.page, Page::Player);

    // The last slow telemetry sample predates the confirmed playback reply.
    // Changing pages must leave the player subscribed to cover/track updates.
    m.panel.telemetry = Some(crate::bridge::NativeTelemetry {
        front_source: 1,
        ..Default::default()
    });
    m.apply(Act::Show(Page::Eq), 0, 0);
    assert_eq!(m.session, live.session);
    assert_eq!(m.panel.now.as_ref().map(|n| n.item), Some(live.item));
}

#[test]
fn receiver_pairing_and_phone_controls_stay_in_material() {
    let mut m = native_opened();
    let f = m.focus;
    let mut tel = crate::bridge::NativeTelemetry {
        bt_visibility: 0,
        bt_autoanswer: 1,
        bt_hfp_state: 1,
        bt_hfp_slot: 2,
        bt_paired_count: 1,
        ..Default::default()
    };
    tel.bt_names[1][..5].copy_from_slice(b"Phone");
    m.panel.telemetry = Some(tel);
    m.panel.settings.set("visible", 0);
    m.panel.settings.set("answer", 0);
    m.input(f, Input::Settings, 1).unwrap();
    let menu = |v| Act::Menu(Command::Open(v));
    let back = Act::Menu(Command::Back);
    hit(&mut m, menu(View::Category(4)), 30);
    hit(&mut m, menu(View::Leaf("paired")), 60);
    m.anim_tick(f, 80).unwrap();
    hit(&mut m, menu(View::HandsFree), 100);
    assert_eq!(m.panel.menu.current(), Some(View::HandsFree));
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "hands-free");
    hit(&mut m, Act::Menu(Command::Tap("answer")), 170);
    assert_eq!(
        m.native_actions.pop_front(),
        Some((AVH_ACT_BT_AUTOANSWER, 1, 0))
    );
    hit(&mut m, back, 200);
    hit(&mut m, menu(View::Leaf("pairing")), 240);
    for (i, row) in ["bt_pin", "ssp"].into_iter().enumerate() {
        let start = 300 + i as u32 * 100;
        hit(&mut m, Act::Menu(Command::Tap(row)), start);
        assert_eq!(m.panel.menu.current(), Some(View::PairPhone));
        assert_compact_frame_clean(m.frame.as_ref().unwrap(), "pair-with-phone");
        hit(&mut m, back, start + 50);
        assert_eq!(m.panel.menu.current(), Some(View::Leaf("pairing")));
    }
    hit(&mut m, back, 510);
    hit(&mut m, menu(View::PairPhone), 550);
    hit(&mut m, Act::Menu(Command::Tap("visible")), 600);
    assert_eq!(
        m.native_actions.pop_front(),
        Some((AVH_ACT_BT_VISIBILITY, 1, 0))
    );
    assert!(m.native_actions.is_empty());
    m.release(f).unwrap();
    m.acquire().unwrap();
    assert_eq!(m.panel.menu.current(), Some(View::PairPhone));
    assert!(m
        .frame
        .as_ref()
        .unwrap()
        .center(Act::Menu(Command::Tap("visible")))
        .is_none());
    assert!(m.native_actions.is_empty());
}

#[test]
fn diagnostics_debug_log_paired_bt_and_hardware_settings_bridge() {
    use crate::bridge::{NativeTelemetry, AVH_WIFI_AP_READY};

    let mut m = native_opened();
    let mut tel = NativeTelemetry::default();
    tel.fw_main[..4].copy_from_slice(b"8.11");
    tel.fw_bt[..5].copy_from_slice(b"01.20");
    tel.fw_mecha[..4].copy_from_slice(b"03.0");
    tel.bt_device[..8].copy_from_slice(b"Pixel 9P");
    tel.bt_connected = 1;
    tel.bt_audio_en = 2;
    tel.bt_active_slot = 1;
    tel.bt_paired_count = 2;
    tel.bt_generation = 9;
    tel.bt_names[0][..8].copy_from_slice(b"Pixel 9P");
    tel.bt_names[1][..9].copy_from_slice(b"iPhone 16");
    tel.wifi_state = AVH_WIFI_AP_READY;
    tel.master_vol = 18;
    tel.thermal_zone = 2;
    tel.thermal_cap = 100;
    tel.stock_heap_free = 131_072;
    tel.speaker_mode = 1;
    tel.sla_db = 0;
    tel.spk_levels = [0; 4];
    tel.rear_out = 1;
    tel.front_source = 1;
    tel.ext_mode = 0;
    m.panel.telemetry = Some(tel);

    // 1. Diagnostics page displays live telemetry and queues AVH_ACT_EXPORT_LOGS.
    let system = catalog::groups()
        .iter()
        .position(|g| g.id == "system")
        .unwrap();
    let phones = catalog::groups()
        .iter()
        .position(|g| g.id == "phones")
        .unwrap();
    let camera = catalog::groups()
        .iter()
        .position(|g| g.id == "camera")
        .unwrap();
    hit(&mut m, Act::Show(Page::Settings), 10);
    hit(&mut m, Act::Menu(Command::Open(View::Category(system))), 25);
    hit(
        &mut m,
        Act::Menu(Command::Open(View::Leaf("diagnostics"))),
        40,
    );
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "diagnostics-live");
    assert_eq!(
        m.panel.menu_readout(catalog::item("diag_wifi").unwrap(), 0),
        "5 GHz AP ready"
    );
    assert!(m
        .panel
        .menu_readout(catalog::item("diag_fw").unwrap(), 0)
        .contains("M:8.11"));
    assert!(m
        .panel
        .menu_readout(catalog::item("diag_bt").unwrap(), 0)
        .contains("Pixel 9P"));
    hit(&mut m, Act::Menu(Command::Tap("export_logs")), 70);
    assert_eq!(
        m.native_actions.pop_front(),
        Some((AVH_ACT_EXPORT_LOGS, 0, 0))
    );

    // 2. Debug Log viewer renders entries, scrolls, exports, and clears cleanly.
    for i in 0..15 {
        m.panel
            .debug_log
            .push_back(format!("[00:{i:02}.0] DIAG a={i} b=0 v=1"));
    }
    hit(&mut m, Act::Menu(Command::Back), 100);
    hit(
        &mut m,
        Act::Menu(Command::Open(View::Leaf("debug_log"))),
        130,
    );
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "debug-log-live");
    hit(&mut m, Act::LogScroll(4), 160);
    assert_eq!(m.panel.log_scroll, 4);
    hit(&mut m, Act::Menu(Command::Tap("log_clear")), 190);
    assert!(m.panel.debug_log.is_empty());
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "debug-log-empty");

    // 3. Paired BT devices page renders clickable paired slots without leaving Material.
    hit(&mut m, Act::Show(Page::Settings), 210);
    hit(
        &mut m,
        Act::Menu(Command::Open(View::Category(phones))),
        230,
    );
    hit(&mut m, Act::Menu(Command::Open(View::Leaf("paired"))), 250);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "paired-bt-live");
    hit(&mut m, Act::BtConnect(2), 280);
    hit(&mut m, Act::Menu(Command::Open(View::PairPhone)), 310);
    assert_eq!(
        m.native_actions.pop_front(),
        Some((crate::bridge::AVH_ACT_BT_CONNECT, 2, 9))
    );
    assert_eq!(m.panel.menu.current(), Some(View::PairPhone));
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "pair-phone");
    assert!(m.native_actions.is_empty());

    // 4. Camera view exposes Live view button (AVH_ACT_OPEN_CAMERA) + settings bridge actions.
    let camera_status = m.panel.telemetry.as_mut().unwrap();
    camera_status.cam_en = 2;
    camera_status.cam_mode = 0;
    camera_status.cam_allowed = 1;
    hit(&mut m, Act::Show(Page::Settings), 330);
    hit(
        &mut m,
        Act::Menu(Command::Open(View::Category(camera))),
        350,
    );
    hit(
        &mut m,
        Act::Menu(Command::Open(View::Leaf("camera_view"))),
        370,
    );
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "camera-view-live");
    hit(&mut m, Act::OpenCamera, 400);
    assert_eq!(
        m.native_actions.pop_front(),
        Some((AVH_ACT_OPEN_CAMERA, 0, 0))
    );

    // 5. Settings bridge queues actions for gain, seat, TA, HPF, SLA, rear_out, picture, toggles.
    m.apply(Act::Menu(Command::Delta("gain0", 1)), 0, 0);
    m.apply(Act::Menu(Command::Choose("seat", 2)), 0, 0);
    m.apply(Act::Menu(Command::Tap("time_align")), 0, 0);
    m.apply(Act::Menu(Command::Choose("front_hp", 5)), 0, 0);
    m.panel.telemetry.as_mut().unwrap().front_source = 22;
    m.apply(Act::Menu(Command::Delta("src2", 1)), 0, 0);
    m.panel.telemetry.as_mut().unwrap().front_source = 1;
    m.apply(Act::Menu(Command::Choose("rear_output", 1)), 0, 0);
    m.apply(Act::Menu(Command::Delta("temp", 1)), 0, 0);
    m.apply(Act::Menu(Command::Tap("bt_audio")), 0, 0);
    m.apply(Act::Menu(Command::Tap("aux")), 0, 0);

    let drained: Vec<_> = m.native_actions.drain(..).collect();
    assert_eq!(
        drained,
        vec![
            (AVH_ACT_SPK_LEVEL, 0, 1),
            (AVH_ACT_LISTEN_POS, 2, 0),
            (AVH_ACT_CROSSOVER_HP, 0, (1 << 8) | (1 << 5) | 5),
            (AVH_ACT_SLA, 1, 22),
            (AVH_ACT_REAR_OUT, 1, 0),
            (AVH_ACT_PIC_ADJUST, 5, 1),
            (AVH_ACT_BT_AUDIO_EN, 0, 0),
            (AVH_ACT_AUX_EN, 0, 0),
        ]
    );
}

#[test]
fn v2_items_bt_projection_usb_disc_autoeq_safety_and_persistence() {
    use crate::bridge::{
        NativeTelemetry, AVH_BT_CAP_AUDIO, AVH_BT_CAP_HFP, AVH_PROJ_AA_MEDIA, AVH_PROJ_AA_NAV,
    };
    use crate::media::{Now, PLAYBACK, PLAYING, SKIP};

    let mut m = native_opened();
    let mut tel = NativeTelemetry::default();
    tel.bt_local_mac[..17].copy_from_slice(b"AA:BB:CC:DD:EE:FF");
    tel.bt_connected = 1;
    tel.bt_active_slot = 1;
    tel.bt_paired_count = 2;
    tel.bt_generation = 9;
    tel.bt_names[0][..8].copy_from_slice(b"Pixel 9P");
    tel.bt_names[1][..9].copy_from_slice(b"iPhone 16");
    tel.bt_slot_caps[0] = AVH_BT_CAP_AUDIO | AVH_BT_CAP_HFP;
    tel.bt_slot_caps[1] = AVH_BT_CAP_AUDIO;
    tel.bt_hfp_state = 1;
    tel.bt_hfp_slot = 1;
    tel.bt_autoconn = 1;
    tel.bt_autoanswer = 1;
    tel.bt_visibility = 0;
    tel.smartphone_mode = 3;
    tel.usb_mtp_mode = 2;
    tel.proj_audio_focus = AVH_PROJ_AA_MEDIA | AVH_PROJ_AA_NAV;
    tel.proj_phone_name[..8].copy_from_slice(b"Pixel 9P");
    tel.media_folder[..11].copy_from_slice(b"Roadtrip 99");
    tel.media_repeat = 4;
    tel.media_shuffle = 2;
    tel.disc_avail = 1;
    tel.disc_form = 2; // CD-DA
    tel.disc_state = 3; // Playing
    tel.speaker_mode = 1; // Standard
    tel.front_source = 16; // USB active (NOT Source OFF)
    tel.autoeq_mic = 2; // Connected
    tel.autoeq_status = 1; // Idle
    tel.autoeq_measured = 2; // Measured
    tel.autoeq_en = 1; // Off
    tel.parking_brake = 2; // Applied
    m.panel.telemetry = Some(tel);
    m.panel.smartphone_mode = 3;
    m.panel.autoeq_en = 1;
    m.paint();

    let open_leaf = |m: &mut Home, cat_id: &str, leaf_id: &'static str, ms: &mut u32| {
        let cat_idx = catalog::groups()
            .iter()
            .position(|g| g.id == cat_id)
            .unwrap();
        hit(m, Act::Show(Page::Settings), *ms);
        *ms += 30;
        hit(m, Act::Menu(Command::Open(View::Category(cat_idx))), *ms);
        *ms += 30;
        hit(m, Act::Menu(Command::Open(View::Leaf(leaf_id))), *ms);
        *ms += 30;
    };
    let mut ms = 10u32;

    // Item 2: Real BT local MAC on device & diagnostics; direct Connect/Disconnect/Delete on paired;
    // Clear BT memory; Auto-Connect / Visibility / Auto-Answer toggles.
    open_leaf(&mut m, "phones", "device", &mut ms);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "device-v2");
    assert_eq!(
        m.panel
            .menu_readout(catalog::item("bt_address").unwrap(), 0),
        "AA:BB:CC:DD:EE:FF"
    );
    open_leaf(&mut m, "phones", "paired", &mut ms);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "paired-v2");
    hit(&mut m, Act::BtDisconnect(1), ms);
    ms += 30;
    hit(&mut m, Act::BtConnect(2), ms);
    ms += 30;
    hit(
        &mut m,
        Act::Menu(Command::Open(View::ForgetPhone(Some(2)))),
        ms,
    );
    ms += 30;
    assert_eq!(m.panel.menu.current(), Some(View::ForgetPhone(Some(2))));
    hit(&mut m, Act::BtDelete(2), ms);
    ms += 30;
    open_leaf(&mut m, "phones", "bt_clear", &mut ms);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "bt-clear-v2");
    hit(&mut m, Act::Menu(Command::Tap("bt_purge")), ms);
    ms += 30;
    assert_eq!(m.panel.menu.current(), Some(View::ForgetPhone(None)));
    hit(&mut m, Act::BtClearMem, ms);
    ms += 30;
    open_leaf(&mut m, "phones", "bluetooth", &mut ms);
    hit(&mut m, Act::Menu(Command::Tap("auto_connect")), ms);
    ms += 30;
    hit(&mut m, Act::Menu(Command::Tap("visible")), ms);
    ms += 30;
    open_leaf(&mut m, "phones", "calls", &mut ms);
    hit(&mut m, Act::Menu(Command::Tap("answer")), ms);
    ms += 30;
    let bt_acts: Vec<_> = m.native_actions.drain(..).collect();
    assert_eq!(
        bt_acts,
        vec![
            (AVH_ACT_BT_DISCONNECT, 1, 9),
            (AVH_ACT_BT_CONNECT, 2, 9),
            (AVH_ACT_BT_DELETE, 2, 9),
            (AVH_ACT_BT_CLEAR_MEM, 0, 9),
            (AVH_ACT_BT_AUTOCONN, 0, 0),
            (AVH_ACT_BT_VISIBILITY, 1, 0),
            (AVH_ACT_BT_AUTOANSWER, 1, 0),
        ]
    );

    // Item 3: Projection view smartphone setup + USB MTP + live phone/focus display.
    open_leaf(&mut m, "phones", "projection", &mut ms);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "projection-v2");
    hit(&mut m, Act::SmartphoneMode(2), ms);
    ms += 30;
    hit(&mut m, Act::Menu(Command::Tap("usb_mtp")), ms);
    ms += 30;
    assert_eq!(
        m.native_actions.drain(..).collect::<Vec<_>>(),
        vec![(AVH_ACT_SMARTPHONE_MODE, 2, 0), (AVH_ACT_USB_MTP, 1, 0)]
    );

    // Item 8: Speaker Mode strictly read-only; Rear Output blocked unless Standard + Source OFF;
    // TA stays in Material. Auto EQ measurement requires brake, Source OFF and mic.
    open_leaf(&mut m, "tuning", "speaker_output", &mut ms);
    {
        let f = m.frame.as_ref().unwrap();
        assert_compact_frame_clean(f, "speaker-output-locked");
        assert!(f.center(Act::Menu(Command::Tap("speaker_mode"))).is_none());
        assert!(f.center(Act::Menu(Command::Tap("rear_output"))).is_none());
        assert!(f.center(Act::SourceOff(16)).is_some());
    }
    // Programmatic attempt to change speaker_mode or rear_output while source != OFF must fail closed.
    m.apply(Act::Menu(Command::Choose("speaker_mode", 1)), 0, 0);
    m.apply(Act::Menu(Command::Choose("rear_output", 1)), 0, 0);
    assert_eq!(m.panel.settings.value("speaker_mode"), 0);
    assert_eq!(m.panel.settings.value("rear_output"), 0);
    assert!(m.native_actions.is_empty());

    // Measure blocked while front_source != 1 (Source OFF).
    open_leaf(&mut m, "tuning", "measure", &mut ms);
    assert!(m
        .frame
        .as_ref()
        .unwrap()
        .center(Act::Menu(Command::Tap("run_measure")))
        .is_none());
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "measure-src-on");

    // Turn Source OFF (front_source = 1) -> Rear Output & Auto EQ measurement unlock!
    m.panel.telemetry.as_mut().unwrap().front_source = 1;
    m.paint();
    assert!(m
        .frame
        .as_ref()
        .unwrap()
        .center(Act::Menu(Command::Tap("run_measure")))
        .is_some());
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "measure-ready");
    hit(&mut m, Act::Menu(Command::Tap("run_measure")), ms);
    ms += 30;
    assert_eq!(m.panel.menu.current(), Some(View::AutoEqReview));
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "measure-review");
    assert!(m.native_actions.is_empty());
    hit(&mut m, Act::AutoEqMeasure, ms);
    ms += 30;
    hit(&mut m, Act::Menu(Command::Tap("autoeq_load")), ms);
    ms += 30;
    open_leaf(&mut m, "tuning", "autoeq", &mut ms);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "autoeq-v2");
    hit(&mut m, Act::Menu(Command::Tap("automatic")), ms);
    ms += 30;
    open_leaf(&mut m, "tuning", "timing", &mut ms);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "timing-v2");
    // Unknown TA feedback must neither open a stock window nor issue a toggle.
    assert!(m
        .frame
        .as_ref()
        .unwrap()
        .center(Act::Menu(Command::Tap("time_align")))
        .is_none());
    assert_eq!(
        m.native_actions.drain(..).collect::<Vec<_>>(),
        vec![
            (AVH_ACT_AUTOEQ_MEASURE, 0, 0),
            (AVH_ACT_LOAD_SOUND, 1, 0),
            (AVH_ACT_AUTOEQ, 1, 0),
        ]
    );

    // Item 10: Save & Load sound settings emit AVH_ACT_SAVE_SOUND and AVH_ACT_LOAD_SOUND(0).
    open_leaf(&mut m, "sound", "profiles", &mut ms);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "profiles-v2");
    hit(&mut m, Act::Menu(Command::Tap("save_audio")), ms);
    ms += 30;
    hit(&mut m, Act::Menu(Command::Tap("load_audio")), ms);
    ms += 30;
    hit(&mut m, Act::Menu(Command::Confirm("load_audio")), ms);
    ms += 30;
    assert_eq!(
        m.native_actions.drain(..).collect::<Vec<_>>(),
        vec![
            (AVH_ACT_SAVE_SOUND, 0, 0),
            (AVH_ACT_DAP_SYNC, 0, 100),
            (AVH_ACT_LOAD_SOUND, 0, 0),
        ]
    );

    // Item 6: USB Player Folder - / Browse / Folder + and Disc Now Playing launch & view.
    hit(&mut m, Act::Show(Page::Home), ms);
    ms += 30;
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "home-disc-ready");
    assert!(m.frame.as_ref().unwrap().center(Act::DiscOpen).is_some());
    hit(&mut m, Act::Source(4), ms);
    m.panel.telemetry.as_mut().unwrap().front_source = 16;
    ms += 30;
    let usb_live = Now {
        session: m.status().session,
        source: 4,
        item: 11,
        state: PLAYING,
        caps: PLAYBACK | SKIP,
        modes: 0,
        position_ms: 12_000,
        duration_ms: 180_000,
        band: 0,
        khz: 0,
        presets: [0; 6],
        title: [0; 96],
        artist: [0; 96],
    };
    let focus = m.focus;
    assert_eq!(m.playback(focus, usb_live), Ok(FRAME));
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "usb-player-v2");
    hit(&mut m, Act::FolderStep(-1), ms);
    ms += 30;
    hit(&mut m, Act::BrowseMedia(true), ms);
    ms += 30;
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "usb-browser");
    m.panel.telemetry.as_mut().unwrap().top_window = 43;
    m.panel.telemetry.as_mut().unwrap().cam_mode = 0;
    hit(&mut m, Act::MediaList, ms);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "usb-list-loading");
    let session = m.status().session;
    assert_eq!(
        m.native_actions.pop_back(),
        Some((AVH_ACT_MEDIA_LIST, session as i32, 16))
    );
    use crate::bridge::{
        FileRow, MediaPage, AVH_ACT_LIST_PLAY, AVH_ACT_LIST_SCROLL, AVH_ACT_LIST_UP,
    };
    assert!(m.frame.as_ref().unwrap().center(Act::MediaList).is_none());
    let mut page = MediaPage {
        session,
        ticket: 37,
        front: 16,
        status: 2,
        next: 1,
        first: 1,
        total: 5,
        folder: 2,
        parent: 1,
        rows: [
            FileRow {
                kind: 1,
                folder: 7,
                ..FileRow::default()
            },
            FileRow {
                kind: 3,
                folder: 2,
                number: 1,
                current: 1,
                ..FileRow::default()
            },
            FileRow {
                kind: 1,
                ..FileRow::default()
            },
            FileRow {
                kind: 3,
                folder: 2,
                number: 2,
                ..FileRow::default()
            },
        ],
        ..MediaPage::default()
    };
    assert_eq!(m.receive_files(MediaPage { front: 6, ..page }), 0);
    assert_eq!(
        m.receive_files(MediaPage {
            session: session + 1,
            ..page
        }),
        0
    );
    assert_eq!(m.receive_files(page), FRAME);
    let f = m.frame.as_ref().unwrap();
    assert_compact_frame_clean(f, "usb-folder");
    for slot in [1, 2] {
        assert!(f.center(Act::FilePlay(slot, 37)).is_none());
    }
    assert!(f.center(Act::FilePage(-1, 37)).is_none());
    let (x, y) = f.center(Act::FilePlay(3, 37)).unwrap();
    ms += 30;
    m.input(focus, Input::Down(x as u16, y as u16), ms).unwrap();
    page.ticket = 38;
    assert_eq!(m.receive_files(page), FRAME);
    assert_eq!(
        m.input(focus, Input::Up(x as u16, y as u16), ms + 10),
        Err(STATE)
    );
    assert_eq!(m.file_action(Act::FilePlay(3, 37)), 0);
    assert_eq!(m.native_actions.len(), 1);
    for (action, op, arg) in [
        (Act::FilePlay(0, 38), AVH_ACT_LIST_PLAY, 0),
        (Act::FilePage(1, 38), AVH_ACT_LIST_SCROLL, 1),
        (Act::FileUp(38), AVH_ACT_LIST_UP, 0),
        (Act::FilePlay(3, 38), AVH_ACT_LIST_PLAY, 3),
    ] {
        ms += 30;
        hit(&mut m, action, ms);
        assert_eq!(m.native_actions.pop_back(), Some((op, arg, 38)));
        assert_eq!(m.receive_files(page), FRAME);
    }
    // A packet containing a valid index for the wrong folder must not
    // leave an old hit target or send anything through the receiver.
    page.rows[3].folder = 3;
    assert_eq!(m.receive_files(page), FRAME);
    assert!(m
        .frame
        .as_ref()
        .unwrap()
        .center(Act::FilePlay(3, 38))
        .is_none());
    ms += 30;
    hit(&mut m, Act::FileBack, ms);
    assert_eq!(m.receive_files(page), 0);
    ms += 30;
    hit(&mut m, Act::FolderStep(1), ms);
    ms += 30;
    assert_eq!(
        m.native_actions.drain(..).collect::<Vec<_>>(),
        vec![
            (AVH_ACT_FOLDER_STEP, -1, 16),
            (crate::bridge::AVH_ACT_LIST_BACK, session as i32, 16),
            (AVH_ACT_FOLDER_STEP, 1, 16),
        ]
    );

    // Launch Disc from Home pill -> queues AVH_ACT_DISC_OPEN and shows Disc Now Playing view.
    hit(&mut m, Act::Show(Page::Home), ms);
    ms += 30;
    hit(&mut m, Act::DiscOpen, ms);
    assert_eq!(m.panel.page, Page::Player);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "disc-player-v2");
    assert_eq!(
        m.native_actions.pop_front(),
        Some((AVH_ACT_DISC_OPEN, 0, 0))
    );
    assert!(m
        .frame
        .as_ref()
        .unwrap()
        .center(Act::FolderStep(1))
        .is_none());
    assert!(m.frame.as_ref().unwrap().center(Act::MediaList).is_none());
    assert_eq!(m.playback(focus, usb_live), Err(STALE));
    assert!(m.native_actions.is_empty());
}

#[test]
fn bass_enhancer_syncs_pcm_only_and_preserves_existing_hardware_tuning() {
    let mut m = native_opened();
    m.panel.native_tone_valid = 0x0f;
    m.panel.native_tone_editable = 0x0f;
    // Old Movie presets wrote 3/2. These are also legitimate manual choices.
    // Existing values have no provenance, so loading them must not reset them.
    for (id, value) in [
        ("dolby_enable", 1),
        ("dolby_profile", 2),
        ("dolby_bass", 1),
        ("boost", 3),
        ("loudness", 2),
        ("leveler", 0),
        ("retriever", 0),
    ] {
        m.panel.settings.set(id, value);
    }
    let mut tuning = m.panel.settings.mixer.tuning();
    tuning.gains = [4, -2, -4, 0, 0, 2, 4, 2, 0, 2, 0, -2, 4];
    m.panel.settings.mixer.apply(tuning);
    m.native_actions.clear();
    for expected in [0, 1] {
        m.sound_captured_rev = m.sound_revision;
        let flags = m.apply(Act::Menu(Command::Tap("dolby_bass")), 0, 0);
        assert_ne!(flags & SOUND, 0);
        assert_eq!(m.panel.settings.mixer.curve(), tuning.gains);
        assert_eq!(m.panel.settings.value("boost"), 3);
        assert_eq!(m.panel.settings.value("loudness"), 2);
        assert_eq!(
            (m.tone_intent, m.sound_intent.eq_mask, m.sound_intent.flags),
            (0, 0, 0)
        );
        let (op, payload, _) = m.native_actions.pop_front().unwrap();
        assert_eq!((op, (payload >> 9) & 1), (AVH_ACT_DAP_SYNC, expected));
        assert!(m.native_actions.is_empty());
    }

    // A manual Bass Boost edit while the preset is active survives disable,
    // and must not discard the original leveler/retriever restore point.
    m.apply(Act::Menu(Command::Choose("dolby_profile", 3)), 0, 0);
    assert_eq!(m.tone_intent & 3, 0);
    m.apply(Act::Menu(Command::Delta("boost", 1)), 0, 0);
    assert_eq!(m.tone_intent, 1);
    // Simulate a more recent Pioneer Loudness readback.
    m.panel.settings.set("loudness", 1);
    m.apply(Act::Menu(Command::Tap("dolby_enable")), 0, 0);
    assert_eq!(m.panel.settings.value("boost"), 4);
    assert_eq!(m.panel.settings.value("loudness"), 1);
    assert_eq!(m.panel.settings.value("leveler"), 0);
    assert_eq!(m.panel.settings.value("retriever"), 0);
    assert_eq!(m.panel.settings.mixer.curve(), tuning.gains);
    assert_eq!(m.tone_intent & 3, 0);
}

#[test]
fn dolby_preserves_bass_enhancer_toggle_and_stereo_soundstage_bridges_pioneer_dsp() {
    let mut m = native_opened();
    m.panel.native_tone_valid = 0x0f;
    m.panel.native_tone_editable = 0x0f;

    let spatial = catalog::groups()
        .iter()
        .position(|g| g.id == "spatial")
        .unwrap();
    let sound = catalog::groups()
        .iter()
        .position(|g| g.id == "sound")
        .unwrap();

    // 1. Enabling Dolby Atmos and cycling profiles NEVER force-enables Bass Enhancer or Bass Boost.
    hit(&mut m, Act::Show(Page::Settings), 10);
    hit(
        &mut m,
        Act::Menu(Command::Open(View::Category(spatial))),
        30,
    );
    hit(&mut m, Act::Menu(Command::Open(View::Leaf("atmos"))), 50);
    hit(&mut m, Act::Menu(Command::Tap("dolby_enable")), 70);
    assert_eq!(m.panel.settings.value("dolby_enable"), 1);
    assert_eq!(m.panel.settings.value("dolby_bass"), 0);
    assert_eq!(m.panel.settings.value("boost"), 0);

    for (idx, ms) in [(2, 100), (3, 140), (1, 180), (4, 220)] {
        hit(&mut m, Act::Menu(Command::Tap("dolby_profile")), ms);
        hit(
            &mut m,
            Act::Menu(Command::Choose("dolby_profile", idx)),
            ms + 20,
        );
        assert_eq!(
            m.panel.settings.value("dolby_bass"),
            0,
            "profile {idx} forced bass on"
        );
        assert_eq!(
            m.panel.settings.value("boost"),
            0,
            "profile {idx} forced hardware boost"
        );
    }

    // The PCM toggle persists across profile switches without any tone boost.
    hit(&mut m, Act::Menu(Command::Tap("dolby_bass")), 260);
    assert_eq!(m.panel.settings.value("dolby_bass"), 1);
    hit(&mut m, Act::Menu(Command::Tap("dolby_profile")), 290);
    hit(&mut m, Act::Menu(Command::Choose("dolby_profile", 2)), 310); // Movie
    assert_eq!(m.panel.settings.value("dolby_bass"), 1);
    assert_eq!(m.panel.settings.value("boost"), 0);
    assert_eq!(m.panel.settings.value("loudness"), 0);
    assert_eq!(m.tone_intent & 3, 0);
    hit(&mut m, Act::Menu(Command::Tap("dolby_profile")), 340);
    hit(&mut m, Act::Menu(Command::Choose("dolby_profile", 3)), 360); // Music
    assert_eq!(m.panel.settings.value("dolby_bass"), 1);
    assert_eq!(m.panel.settings.value("boost"), 0);
    assert_eq!(m.panel.settings.value("loudness"), 0);
    assert_eq!(m.tone_intent & 3, 0);

    // Disable Dolby Atmos & flatten so we test Stereo soundstage cleanly from flat EQ.
    hit(&mut m, Act::Menu(Command::Tap("dolby_bass")), 390);
    hit(&mut m, Act::Menu(Command::Tap("dolby_enable")), 420);
    assert_eq!(m.panel.settings.value("dolby_enable"), 0);
    m.apply(Act::Flat, 0, 0);
    assert_eq!(m.panel.settings.mixer.curve(), [0; 13]);
    m.native_actions.clear();

    // 2. The shortcut stays in Material even before the first TA reading.
    hit(&mut m, Act::Menu(Command::Back), 450);
    hit(&mut m, Act::Menu(Command::Open(View::Leaf("stereo"))), 480);
    {
        let f = m.frame.as_ref().unwrap();
        assert!(f
            .center(Act::Menu(Command::Open(View::Leaf("timing"))))
            .is_some());
        assert_compact_frame_clean(f, "native-stereo-soundstage");
    }
    hit(&mut m, Act::Menu(Command::Open(View::Leaf("timing"))), 510);
    assert_eq!(m.panel.menu.current(), Some(View::Leaf("timing")));
    assert!(m.native_actions.is_empty());
    hit(&mut m, Act::Menu(Command::Back), 525);

    // 3. Stereo ambience (Studio -> Mode1, Wide cabin -> Mode2) drives 13-band GEQ + Sound Retriever.
    hit(&mut m, Act::Menu(Command::Tap("space")), 540);
    let flags = hit(&mut m, Act::Menu(Command::Choose("space", 1)), 570);
    assert_ne!(flags & SOUND, 0);
    assert_eq!(m.sound_intent.eq_mask, 0x1fff);
    assert_ne!(m.sound_intent.flags & INTENT_EQ_BULK, 0);
    assert!(m.panel.settings.mixer.gain(11) > 0 && m.panel.settings.mixer.gain(12) > 0);
    assert_eq!(m.panel.settings.value("retriever"), 1);
    assert_ne!(m.tone_intent & 8, 0);

    hit(&mut m, Act::Menu(Command::Tap("space")), 600);
    hit(&mut m, Act::Menu(Command::Choose("space", 2)), 630);
    assert_eq!(m.panel.settings.value("retriever"), 2);
    assert!(m.panel.settings.mixer.gain(12) >= 2);

    // 4. Stereo width narrowing (< 100%) and widening (> 105%, >= 130%) update GEQ & Retriever cleanly.
    hit(&mut m, Act::Menu(Command::Tap("space")), 660);
    hit(&mut m, Act::Menu(Command::Choose("space", 0)), 690);
    assert_eq!(m.panel.settings.mixer.curve(), [0; 13]);
    assert_eq!(m.panel.settings.value("retriever"), 0);

    // Narrow to 50% -> negative HF air contour, Retriever Off.
    m.apply(Act::Menu(Command::Delta("stereo_width", -10)), 0, 0);
    assert_eq!(m.panel.settings.value("stereo_width"), 50);
    assert!(m.panel.settings.mixer.gain(11) < 0 && m.panel.settings.mixer.gain(12) < 0);
    assert_eq!(m.panel.settings.value("retriever"), 0);

    // Widen to 140% -> positive HF air contour, Retriever Mode 2.
    m.apply(Act::Menu(Command::Delta("stereo_width", 18)), 0, 0);
    assert_eq!(m.panel.settings.value("stereo_width"), 140);
    assert!(m.panel.settings.mixer.gain(11) > 0 && m.panel.settings.mixer.gain(12) > 0);
    assert_eq!(m.panel.settings.value("retriever"), 2);

    // Surround virtualizer Studio/Wide while Dolby is Off also drives GEQ + Retriever.
    m.apply(Act::Menu(Command::Delta("stereo_width", -8)), 0, 0); // back to 100%
    assert_eq!(m.panel.settings.mixer.curve(), [0; 13]);
    hit(&mut m, Act::Menu(Command::Tap("dolby_virtualizer")), 720);
    hit(
        &mut m,
        Act::Menu(Command::Choose("dolby_virtualizer", 2)),
        750,
    );
    assert!(m.panel.settings.mixer.gain(11) > 0 && m.panel.settings.mixer.gain(12) > 0);
    assert_eq!(m.panel.settings.value("retriever"), 2);

    // 5. Rear delay is local-only (must NEVER mutate speaker gain in Standard or Network mode).
    m.native_actions.clear();
    m.apply(Act::Menu(Command::Delta("rear_lag", 3)), 0, 0);
    assert_eq!(m.panel.settings.value("rear_lag"), 3);
    assert!(m.native_actions.is_empty());

    // 6. Listening position emits AVH_ACT_LISTEN_POS from both stereo and stage pages.
    hit(&mut m, Act::Menu(Command::Tap("seat")), 780);
    hit(&mut m, Act::Menu(Command::Choose("seat", 1)), 810);
    assert_eq!(
        m.native_actions.pop_front(),
        Some((AVH_ACT_LISTEN_POS, 1, 0))
    );

    // 7. Reset soundstage resets space/seat/rear_lag/stereo_width/dolby_virtualizer & restores Pioneer DSP.
    m.apply(Act::Menu(Command::Delta("stereo_width", 6)), 0, 0); // 130%
                                                                 // Verify standalone virtualizer survives subsequent width edits without disappearing.
    assert_eq!(m.panel.settings.value("retriever"), 2);
    m.native_actions.clear();
    let reset_flags = hit(&mut m, Act::Menu(Command::Tap("restore_space")), 840);
    assert_ne!(reset_flags & SOUND, 0);
    assert_eq!(m.panel.settings.value("space"), 0);
    assert_eq!(m.panel.settings.value("seat"), 0);
    assert_eq!(m.panel.settings.value("rear_lag"), 0);
    assert_eq!(m.panel.settings.value("stereo_width"), 100);
    assert_eq!(m.panel.settings.value("dolby_virtualizer"), 0);
    assert_eq!(m.panel.settings.mixer.curve(), [0; 13]);
    assert_eq!(m.panel.settings.value("retriever"), 0);
    let reset_acts: Vec<_> = m.native_actions.drain(..).collect();
    assert!(reset_acts.contains(&(AVH_ACT_LISTEN_POS, 0, 0)));
    assert!(
        reset_acts
            .iter()
            .any(|&(op, _, w)| op == AVH_ACT_DAP_SYNC && w == 100),
        "expected coalesced AVH_ACT_DAP_SYNC on soundstage reset: {reset_acts:?}"
    );

    // 8. Custom EQ does NOT accumulate on repeated edits, and Dolby Off restores exact base EQ & tone.
    hit(&mut m, Act::Menu(Command::Back), 850);
    hit(&mut m, Act::Menu(Command::Open(View::Leaf("atmos"))), 855);
    m.panel.settings.set("boost", 2);
    let mut base_t = m.panel.settings.mixer.tuning();
    base_t.gains[6] = 12; // test +12 dB clamp-safe restoration
    m.panel.settings.mixer.apply(base_t);
    m.dsp_base_eq = [None; 2];
    m.dsp_base_tone = None;
    m.dsp_active = false;
    hit(&mut m, Act::Menu(Command::Tap("dolby_enable")), 860);
    hit(&mut m, Act::Menu(Command::Tap("dolby_profile")), 862);
    hit(&mut m, Act::Menu(Command::Choose("dolby_profile", 5)), 864); // Custom
    hit(&mut m, Act::Menu(Command::Tap("dolby_dialogue")), 865);
    hit(&mut m, Act::Menu(Command::Choose("dolby_dialogue", 3)), 866); // High
    let after_dialog = m.panel.settings.mixer.curve();
    hit(&mut m, Act::Menu(Command::Tap("dolby_leveler")), 867);
    assert_eq!(
        m.panel.settings.mixer.curve(),
        after_dialog,
        "Custom EQ accumulated on Leveler toggle"
    );
    assert_eq!(
        m.panel.settings.value("boost"),
        2,
        "Existing Bass Boost was clobbered"
    );
    hit(&mut m, Act::Menu(Command::Tap("dolby_enable")), 868); // Dolby Off -> restores exact base
    assert_eq!(m.panel.settings.mixer.curve(), base_t.gains);
    assert_eq!(m.panel.settings.value("boost"), 2);
    assert_eq!(m.panel.settings.value("leveler"), 0);
    m.native_actions.clear();

    // Also verify seat emits cleanly from Sound -> Fader & balance (stage) page.
    hit(&mut m, Act::Show(Page::Settings), 870);
    hit(&mut m, Act::Menu(Command::Open(View::Category(sound))), 900);
    hit(&mut m, Act::Menu(Command::Open(View::Leaf("stage"))), 930);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "native-stage-page");
    hit(&mut m, Act::Menu(Command::Tap("seat")), 960);
    hit(&mut m, Act::Menu(Command::Choose("seat", 3)), 990);
    assert_eq!(
        m.native_actions.pop_front(),
        Some((AVH_ACT_LISTEN_POS, 3, 0))
    );
}

#[test]
fn material_you_now_playing_dynamic_album_art_and_clean_hitboxes_across_sources() {
    use crate::media::{
        Now, BAND, PAUSED, PLAYBACK, PLAYING, PRESETS, REPEAT, SCAN, SEEK, SHUFFLE, SKIP, STEP,
    };

    let mut m = native_opened();
    let focus = m.focus;
    hit(&mut m, Act::Source(2), 10);

    let mut track_a = Now {
        session: m.status().session,
        source: 2,
        item: 1,
        state: PLAYING,
        caps: PLAYBACK | SKIP | SEEK | SHUFFLE | REPEAT,
        modes: SHUFFLE | REPEAT,
        position_ms: 45_000,
        duration_ms: 240_000,
        band: 0,
        khz: 0,
        presets: [0; 6],
        title: [0; 96],
        artist: [0; 96],
    };
    track_a.title[..12].copy_from_slice(b"Midnight Run");
    track_a.artist[..10].copy_from_slice(b"Synth Wave");
    assert_eq!(m.playback(focus, track_a), Ok(FRAME));
    let red = [0, 0xf8].repeat(crate::artwork::BYTES / 2);
    assert_eq!(
        m.cover(focus, track_a.session, track_a.item + 1, &red),
        Err(STALE)
    );
    assert_eq!(
        m.cover(focus, track_a.session, track_a.item, &red[1..]),
        Err(INVALID)
    );
    assert_eq!(
        m.cover(focus, track_a.session, track_a.item, &red),
        Ok(FRAME)
    );
    let frame_a_art = {
        let f = m.frame.as_ref().unwrap();
        assert_compact_frame_clean(f, "player-bt-playing-a");
        assert_eq!(
            f.center(Act::Media(crate::media::Transport::Previous)),
            Some((476, 358))
        );
        assert_eq!(
            f.center(Act::Media(crate::media::Transport::Pause)),
            Some((620, 358))
        );
        assert_eq!(
            f.center(Act::Media(crate::media::Transport::Next)),
            Some((764, 358))
        );
        assert_eq!(
            f.center(Act::Media(crate::media::Transport::Shuffle)),
            Some((550, 437))
        );
        assert_eq!(
            f.center(Act::Media(crate::media::Transport::Repeat)),
            Some((690, 437))
        );
        assert_eq!(
            f.center(Act::Media(crate::media::Transport::Seek)),
            Some((620, 224))
        );
        // Align the title with the cover and preserve the full tap area around each chip.
        let active = f.p.t.shade;
        let title_top = (90..164u32)
            .find(|&y| (436..804).any(|x| f.p.pixels.pixel(x, y).unwrap().green() > 150))
            .unwrap();
        assert!(title_top.abs_diff(108) <= 2, "title starts at {title_top}");
        for (x, control) in [
            (550, crate::media::Transport::Shuffle),
            (690, crate::media::Transport::Repeat),
        ] {
            assert_eq!(f.pick(x - 66, 410), Some(Act::Media(control)));
            let pixel = |y| {
                let p = f.p.pixels.pixel(x as u32, y).unwrap();
                u32::from_be_bytes([0, p.red(), p.green(), p.blue()])
            };
            assert_ne!(pixel(417), active);
            assert_eq!(pixel(418), active);
            assert_eq!(pixel(457), active);
            assert_ne!(pixel(458), active);
        }
        assert!(f.center(Act::MasterVol(-1)).is_none());
        assert!(!f.hits.iter().any(|(_, a)| matches!(a, Act::MasterMute(_))));
        assert!(f.center(Act::MasterVol(1)).is_none());
        assert_eq!(f.center(Act::OpenPioneerSource), Some((547, 39)));
        (f.p.pixels.pixel(260, 270).unwrap(), f.p.t.key)
    };

    // A new item retires the cover. A late callback cannot recolor the new track.
    let mut track_b = Now {
        item: 2,
        state: PAUSED,
        title: [0; 96],
        artist: [0; 96],
        ..track_a
    };
    track_b.title[..14].copy_from_slice(b"Golden Horizon");
    track_b.artist[..11].copy_from_slice(b"Solar Drift");
    assert_eq!(m.playback(focus, track_b), Ok(FRAME));
    assert!(m.panel.cover.is_none());
    assert_eq!(
        m.cover(focus, track_a.session, track_a.item, &red),
        Err(STALE)
    );
    let blue = [0x1f, 0].repeat(crate::artwork::BYTES / 2);
    assert_eq!(
        m.cover(focus, track_b.session, track_b.item, &blue),
        Ok(FRAME)
    );
    let frame_b_art = {
        let f = m.frame.as_ref().unwrap();
        assert_compact_frame_clean(f, "player-bt-paused-b");
        assert_eq!(
            f.center(Act::Media(crate::media::Transport::Play)),
            Some((620, 358))
        );
        (f.p.pixels.pixel(260, 270).unwrap(), f.p.t.key)
    };
    assert_eq!(frame_a_art.0.red(), 255);
    assert_eq!(frame_b_art.0.blue(), 255);
    assert_ne!(frame_a_art.1, frame_b_art.1);
    m.panel.sunlight = true;
    let day = m.panel.render();
    assert_eq!(day.p.t.canvas, 0xffffff);
    assert_eq!(day.p.pixels.pixel(260, 270).unwrap(), frame_b_art.0);
    m.panel.sunlight = false;

    // Native USB with ALL capabilities (PLAYBACK | SKIP | SEEK | SHUFFLE | REPEAT) + Folder/Browse.
    hit(&mut m, Act::Show(Page::Home), 30);
    hit(&mut m, Act::Source(4), 40);
    m.panel.telemetry = Some(crate::bridge::NativeTelemetry {
        front_source: 16,
        ..Default::default()
    });
    let mut usb_full = Now {
        session: m.status().session,
        source: 4,
        item: 3,
        state: PLAYING,
        caps: PLAYBACK | SKIP | SEEK | SHUFFLE | REPEAT,
        modes: SHUFFLE | REPEAT,
        position_ms: 97_000,
        duration_ms: 244_000,
        band: 0,
        khz: 0,
        presets: [0; 6],
        title: [0; 96],
        artist: [0; 96],
    };
    usb_full.title[..18].copy_from_slice(b"Light on the Water");
    assert_eq!(m.playback(focus, usb_full), Ok(FRAME));
    assert_eq!(usb_full.position(crate::ui::map_seek_x(712)), 183_000);
    {
        let f = m.frame.as_ref().unwrap();
        assert_compact_frame_clean(f, "player-usb-full-modes");
        assert_eq!(
            f.center(Act::Media(crate::media::Transport::Next)),
            Some((764, 330))
        );
        assert!(f
            .center(Act::Media(crate::media::Transport::Shuffle))
            .is_some());
        assert!(f
            .center(Act::Media(crate::media::Transport::Repeat))
            .is_some());
        assert!(f.center(Act::FolderStep(-1)).is_some());
        assert!(f.center(Act::BrowseMedia(true)).is_some());
        assert!(f.center(Act::FolderStep(1)).is_some());
        assert!(f.center(Act::MasterVol(-1)).is_none());
        assert!(!f.hits.iter().any(|(_, a)| matches!(a, Act::MasterMute(_))));
        assert!(f.center(Act::MasterVol(1)).is_none());
    }

    // Interactive Radio Tuner with all 6 presets, Seek-/Band/Seek+, Step-/Step+.
    hit(&mut m, Act::Show(Page::Home), 50);
    hit(&mut m, Act::Source(3), 80);
    let mut radio = Now {
        session: m.status().session,
        source: 3,
        item: 5,
        state: PLAYING,
        caps: STEP | SCAN | BAND | PRESETS,
        modes: 0,
        position_ms: 0,
        duration_ms: 0,
        band: 0,
        khz: 98300,
        presets: [88300, 91100, 94300, 98300, 101900, 106700],
        title: [0; 96],
        artist: [0; 96],
    };
    radio.title[..10].copy_from_slice(b"Radio City");
    assert_eq!(m.playback(focus, radio), Ok(FRAME));
    {
        let f = m.frame.as_ref().unwrap();
        assert_compact_frame_clean(f, "player-radio-interactive");
        assert_eq!(
            f.center(Act::Media(crate::media::Transport::Down)),
            Some((410, 152))
        );
        assert_eq!(
            f.center(Act::Media(crate::media::Transport::Up)),
            Some((774, 152))
        );
        assert_eq!(
            f.center(Act::Media(crate::media::Transport::ScanDown)),
            Some((441, 244))
        );
        assert_eq!(
            f.center(Act::Media(crate::media::Transport::Band)),
            Some((592, 244))
        );
        assert_eq!(
            f.center(Act::Media(crate::media::Transport::ScanUp)),
            Some((743, 244))
        );
        assert_eq!(
            f.center(Act::Media(crate::media::Transport::Recall(0))),
            Some((441, 337))
        );
        assert_eq!(
            f.center(Act::Media(crate::media::Transport::Recall(5))),
            Some((743, 429))
        );
    }

    // Portable AUX compact volume pod hitboxes match receiver_capture.
    let mut p = opened();
    hit(&mut p, Act::Source(5), 10);
    {
        let f = p.frame.as_ref().unwrap();
        assert_eq!(f.center(Act::Level(-1)), Some((154, 438)));
        assert_eq!(
            f.center(Act::Menu(Command::Tap("monitor_mute"))),
            Some((234, 438))
        );
    }
    hit(&mut p, Act::Level(-1), 30);
    {
        let f = p.frame.as_ref().unwrap();
        assert_eq!(f.center(Act::Level(1)), Some((314, 438)));
    }
}

#[test]
fn tactile_touch_down_feedback_and_4hz_now_playing_motion() {
    use crate::media::{Now, PLAYBACK, PLAYING, SEEK, SKIP};

    // 1. Touch-down press feedback highlights cleanly on native controls and clears
    //    completely on cancel, drift-off, or release without mutating profile state.
    let mut m = native_opened();
    let f = m.focus;
    let baseline = m.frame.as_ref().unwrap().p.pixels.data().to_vec();
    let base_rev = m.revision;
    let base_profile = m.snapshot().unwrap();

    // Press Home Bluetooth tile (index 2) -> immediate Material 3 pressed ring (FRAME).
    let (bx, by) = m.frame.as_ref().unwrap().center(Act::Source(2)).unwrap();
    assert_eq!(m.input(f, Input::Down(bx as u16, by as u16), 40), Ok(FRAME));
    assert!(m.panel.pressed_area.is_some());
    assert_ne!(
        m.frame.as_ref().unwrap().p.pixels.data(),
        baseline.as_slice()
    );
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "home-tile-down");
    assert_eq!(
        (m.revision, m.snapshot().unwrap()),
        (base_rev, base_profile.clone())
    );

    // Small in-bounds jitter does not trigger redundant repaints.
    assert_eq!(
        m.input(f, Input::Move((bx + 4) as u16, (by + 3) as u16), 90),
        Ok(0)
    );

    // Cancel clears pressed_area and restores exact resting frame pixels.
    assert_eq!(m.input(f, Input::Cancel, 120), Ok(FRAME));
    assert!(m.panel.pressed_area.is_none());
    assert_eq!(
        m.frame.as_ref().unwrap().p.pixels.data(),
        baseline.as_slice()
    );
    assert_eq!(m.input(f, Input::Cancel, 140), Ok(0));

    // Drift off Pioneer button clears the pressed highlight on Move and leaves Up a no-op.
    assert_eq!(m.input(f, Input::Down(545, 42), 180), Ok(FRAME));
    assert!(m.panel.pressed_area.is_some());
    assert_eq!(m.input(f, Input::Move(615, 42), 210), Ok(FRAME));
    assert!(m.panel.pressed_area.is_none());
    assert_eq!(
        m.frame.as_ref().unwrap().p.pixels.data(),
        baseline.as_slice()
    );
    assert_eq!(m.input(f, Input::Up(615, 42), 240), Ok(0));

    // Releasing a valid tap clears pressed_area and transitions cleanly into Bluetooth Player.
    assert_eq!(
        m.input(f, Input::Down(bx as u16, by as u16), 300),
        Ok(FRAME)
    );
    assert!(m.panel.pressed_area.is_some());
    let up_flags = m.input(f, Input::Up(bx as u16, by as u16), 330).unwrap();
    assert_ne!(up_flags & FRAME, 0);
    assert!(m.panel.pressed_area.is_none());
    assert_eq!(m.panel.page, Page::Player);

    // 2. Now Playing 250 ms phase ticks visibly animate album art visualizer, orbiting
    //    vinyl specular highlight, and active Pause FAB breathing halo.
    let mut track = Now {
        session: m.status().session,
        source: 2,
        item: 1,
        state: PLAYING,
        caps: PLAYBACK | SKIP | SEEK,
        modes: 0,
        position_ms: 10_000,
        duration_ms: 200_000,
        band: 0,
        khz: 0,
        presets: [0; 6],
        title: [0; 96],
        artist: [0; 96],
    };
    track.title[..11].copy_from_slice(b"Night Drive");
    track.artist[..9].copy_from_slice(b"Neon Echo");
    assert_eq!(m.playback(f, track), Ok(FRAME));
    let frame_t0 = m.frame.as_ref().unwrap().p.pixels.data().to_vec();
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "player-4hz-t0");

    // Advance by 250 ms (same whole second 0:10, next 4 Hz phase tick!).
    track.position_ms = 10_250;
    assert_eq!(m.playback(f, track), Ok(FRAME));
    let frame_t1 = m.frame.as_ref().unwrap().p.pixels.data().to_vec();
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "player-4hz-t1");

    // Verify album-art region (x=124..344, y=96..308) visibly animated between 250 ms ticks.
    let art_differs = (96..308usize).any(|y| {
        (124..344usize).any(|x| {
            let idx = (y * 840 + x) * 4;
            frame_t0[idx..idx + 4] != frame_t1[idx..idx + 4]
        })
    });
    assert!(
        art_differs,
        "expected 250 ms tick to animate album art visualizer/vinyl highlight"
    );

    // Verify Pause FAB breathing halo ring (x=540..700, y=310..404) also visibly changed.
    let fab_differs = (310..404usize).any(|y| {
        (540..700usize).any(|x| {
            let idx = (y * 840 + x) * 4;
            frame_t0[idx..idx + 4] != frame_t1[idx..idx + 4]
        })
    });
    assert!(
        fab_differs,
        "expected 250 ms tick to breathe Pause FAB halo"
    );

    // 3. Home source live 3-bar playing indicator renders cleanly when returning to Home.
    hit(&mut m, Act::Show(Page::Home), 400);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "home-live-playing-bars");
    let home_live = m.frame.as_ref().unwrap().p.pixels.data().to_vec();
    assert_ne!(home_live, baseline);

    // 4. Polished Volume HUD stays strictly inside rows y < 66.
    m.panel.master_vol = Some(18);
    m.panel.mute_mode = crate::bridge::AVH_MUTE_CLEAR;
    m.panel.vol_hud_active = true;
    m.paint();
    let hud_px = m.frame.as_ref().unwrap().p.pixels.data();
    assert_eq!(&hud_px[66 * 840 * 4..], &home_live[66 * 840 * 4..]);
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "home-polished-vol-hud");
}

#[test]
fn cover_focus_settles_and_theme_follows_the_current_item_off_player() {
    use crate::media::{Now, PLAYBACK, PLAYING};
    let mut m = native_opened();
    let f = m.focus;
    let original = m.frame.as_ref().unwrap().p.t.key;
    hit(&mut m, Act::Source(2), 10);
    m.anim_tick(f, 100).unwrap();
    let now = Now {
        session: m.status().session,
        source: 2,
        item: 1,
        state: PLAYING,
        caps: PLAYBACK,
        modes: 0,
        position_ms: 0,
        duration_ms: 60_000,
        band: 0,
        khz: 0,
        presets: [0; 6],
        title: [0; 96],
        artist: [0; 96],
    };
    assert_eq!(m.playback(f, now), Ok(FRAME));
    // Checkerboard blocks make it possible to see the cover through its veil.
    let checker =
        [0x00, 0xf8, 0x00, 0x00, 0x44, 0x11, 0x44, 0x11].repeat(crate::artwork::BYTES / 8);
    assert_eq!(m.cover(f, now.session, 1, &checker), Ok(FRAME));
    let pixel = |m: &Home, x, y| m.frame.as_ref().unwrap().p.pixels.pixel(x, y).unwrap();
    let soft = pixel(&m, 203, 201);
    let ambient = pixel(&m, 383, 98);
    assert_eq!(m.anim_tick(f, 200), Ok(1));
    m.playback(
        f,
        Now {
            position_ms: 250,
            ..now
        },
    )
    .unwrap();
    assert_eq!(m.anim_tick(f, 254), Ok(1));
    assert_eq!(m.anim_tick(f, 545), Ok(2));
    assert_eq!(m.anim_tick(f, 560), Ok(0));
    assert_ne!(pixel(&m, 203, 201), soft);
    // The colors around the cover are final from the first frame.
    assert_eq!(pixel(&m, 383, 98), ambient);
    check_motion_pixels(&m);
    let primary = m.frame.as_ref().unwrap().p.t.key;
    assert_ne!(primary, original);

    // Album colors reach Home, but the six glyphs and their backgrounds
    // keep their source colors, including the currently playing source.
    for mode in [0, 1] {
        let mut home = m.panel.clone();
        home.page = Page::Home;
        home.settings.set("theme_mode", mode);
        let themed = home.render();
        home.cover = None;
        let plain = home.render();
        assert_ne!(themed.p.t.key, plain.p.t.key);
        for slot in 0..6 {
            let (x, y) = plain.center(Act::Source(slot)).unwrap();
            let icon_y = y - 22;
            // Compare the icon interior without the separate selection badge.
            for row in icon_y - 16..icon_y + 16 {
                for col in x - 16..x + 16 {
                    assert_eq!(
                        themed.p.pixels.pixel(col as u32, row as u32),
                        plain.p.pixels.pixel(col as u32, row as u32),
                        "theme {mode}, source slot {slot} at {col},{row}"
                    );
                }
            }
        }
    }

    for page in [Page::Home, Page::Eq, Page::Settings] {
        m.panel.page = page;
        m.paint();
        assert_eq!(m.frame.as_ref().unwrap().p.t.key, primary);
    }
    // Cover replacement must repaint the visible settings page, even without
    // a player frame, and releasing the source restores the user's theme.
    assert_eq!(m.playback(f, Now { item: 2, ..now }), Ok(FRAME));
    assert_eq!(m.frame.as_ref().unwrap().p.t.key, original);
    let blue = [0x1f, 0].repeat(crate::artwork::BYTES / 2);
    assert_eq!(m.cover(f, now.session, 2, &blue), Ok(FRAME));
    assert_ne!(m.frame.as_ref().unwrap().p.t.key, primary);
    assert_eq!(m.cover(f, now.session, 2, &[]), Ok(FRAME));
    assert_eq!(m.frame.as_ref().unwrap().p.t.key, original);
}

#[test]
fn camera_actions_follow_pioneer_readback_and_expire_on_preemption() {
    use crate::bridge::NativeTelemetry;
    let mut m = native_opened();
    let f = m.focus;
    let input = Act::Menu(Command::Tap("camera_input"));
    let guides = Act::Menu(Command::Tap("guides"));
    let category = catalog::groups()
        .iter()
        .position(|g| g.id == "camera")
        .unwrap();
    hit(&mut m, Act::Show(Page::Settings), 10);
    hit(
        &mut m,
        Act::Menu(Command::Open(View::Category(category))),
        30,
    );
    hit(&mut m, Act::Menu(Command::Open(View::Leaf("rear"))), 50);
    for act in [input, guides, Act::OpenCamera] {
        assert!(m.frame.as_ref().unwrap().center(act).is_none());
        m.apply(act, 0, 0);
    }
    assert!(m.native_actions.is_empty());
    let mut t = NativeTelemetry {
        front_source: 1,
        cam_en: 1,
        cam_guides: 1,
        cam_mode: 0,
        parking_brake: 2,
        ..NativeTelemetry::default()
    };
    m.panel.telemetry = Some(t);
    m.paint();
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "rear-camera-off");
    assert!(m.frame.as_ref().unwrap().center(Act::OpenCamera).is_none());
    assert!(m.frame.as_ref().unwrap().center(guides).is_none());
    hit(&mut m, input, 80);
    assert_eq!(m.native_actions.pop_front(), Some((AVH_ACT_CAM_EN, 1, 0)));
    assert_eq!(m.panel.camera_toggle("camera_input"), Ok(false));
    assert!(m.frame.as_ref().unwrap().center(Act::OpenCamera).is_none());

    t.cam_en = 2;
    t.cam_allowed = 1;
    m.panel.telemetry = Some(t);
    m.paint();
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "rear-camera-on");
    hit(&mut m, guides, 110);
    assert_eq!(
        m.native_actions.pop_front(),
        Some((AVH_ACT_CAM_GUIDES, 1, 0))
    );
    assert_eq!(m.panel.camera_toggle("guides"), Ok(false));
    t.cam_guides = 2;
    m.panel.telemetry = Some(t);
    m.paint();
    hit(&mut m, guides, 140);
    assert_eq!(
        m.native_actions.pop_front(),
        Some((AVH_ACT_CAM_GUIDES, 0, 0))
    );
    hit(&mut m, input, 170);
    assert_eq!(m.native_actions.pop_front(), Some((AVH_ACT_CAM_EN, 0, 0)));

    t.parking_brake = 1;
    m.panel.telemetry = Some(t);
    m.paint();
    for act in [input, guides] {
        assert!(m.frame.as_ref().unwrap().center(act).is_none());
        m.apply(act, 0, 0);
    }
    assert!(m.native_actions.is_empty());
    hit(&mut m, Act::OpenCamera, 200);
    assert_eq!(
        m.native_actions.pop_front(),
        Some((AVH_ACT_OPEN_CAMERA, 0, 0))
    );
    for (enabled, mode, allowed) in [(0, 0, 1), (2, 1, 1), (2, 255, 1), (2, 0, 0)] {
        t.cam_en = enabled;
        t.cam_mode = mode;
        t.cam_allowed = allowed;
        m.panel.telemetry = Some(t);
        m.apply(Act::OpenCamera, 0, 0);
        assert!(m.frame.as_ref().unwrap().center(Act::OpenCamera).is_none());
    }
    assert!(m.native_actions.is_empty());

    t.cam_allowed = 1;
    m.panel.telemetry = Some(t);
    m.paint();
    let (x, y) = m.frame.as_ref().unwrap().center(Act::OpenCamera).unwrap();
    m.input(f, Input::Down(x as u16, y as u16), 240).unwrap();
    m.release(f).unwrap();
    m.acquire().unwrap();
    assert_eq!(m.input(f, Input::Up(x as u16, y as u16), 260), Err(STALE));
    assert_eq!(m.panel.menu.current(), Some(View::Leaf("rear")));
    assert!(m.frame.as_ref().unwrap().center(Act::OpenCamera).is_none());
    assert!(m.native_actions.is_empty());
}

#[test]
fn camera_choices_require_live_values_and_an_explicit_parked_selection() {
    use crate::bridge::{NativeTelemetry, AVH_ACT_CAM_POLARITY, AVH_ACT_CAM_SIGNAL};
    let mut m = native_opened();
    m.panel.telemetry = Some(NativeTelemetry {
        front_source: 1,
        parking_brake: 2,
        cam_en: 2,
        cam_mode: 0,
        cam_polarity: 1,
        cam_signal: 2,
        ..NativeTelemetry::default()
    });
    let category = catalog::groups()
        .iter()
        .position(|g| g.id == "camera")
        .unwrap();
    hit(&mut m, Act::Show(Page::Settings), 10);
    hit(
        &mut m,
        Act::Menu(Command::Open(View::Category(category))),
        30,
    );
    hit(&mut m, Act::Menu(Command::Open(View::Leaf("rear"))), 50);
    let choose = |id, i| Act::Menu(Command::Choose(id, i));
    m.apply(choose("polarity", 1), 0, 0);
    hit(&mut m, Act::Menu(Command::Tap("polarity")), 80);
    hit(&mut m, choose("polarity", 0), 110);
    assert!(m.native_actions.is_empty());
    hit(&mut m, Act::Menu(Command::Tap("polarity")), 140);
    hit(&mut m, choose("polarity", 1), 170);
    assert_eq!(
        m.native_actions.pop_front(),
        Some((AVH_ACT_CAM_POLARITY, 1, 0))
    );
    assert_eq!(m.panel.camera_choice("polarity"), Ok(0));
    hit(&mut m, Act::Menu(Command::Tap("signal_camera")), 200);
    assert_eq!(m.panel.camera_choice("signal_camera"), Ok(2)); // NTSC
    hit(&mut m, choose("signal_camera", 1), 230); // PAL
    assert_eq!(
        m.native_actions.pop_front(),
        Some((AVH_ACT_CAM_SIGNAL, 3, 2))
    );
    hit(&mut m, Act::Menu(Command::Tap("polarity")), 260);
    m.panel.telemetry.as_mut().unwrap().parking_brake = 1;
    m.apply(choose("polarity", 1), 0, 0);
    m.paint();
    assert!(m
        .frame
        .as_ref()
        .unwrap()
        .center(choose("polarity", 1))
        .is_none());
    assert!(m.native_actions.is_empty());
}

/// Chunks of a real JPEG, as `linux-dap/avh_art.h` sends them.
#[test]
fn bluetooth_cover_arrives_in_chunks_and_stays_with_its_track() {
    use crate::artwork::{chunks::CHUNK, jpeg::tests::fixtures::GRADIENT};
    use crate::media::{Now, PLAYBACK, PLAYING};
    let mut m = native_opened();
    let f = m.focus;
    assert_ne!(hit(&mut m, Act::Source(2), 20) & SOURCE, 0);
    let mut track = Now {
        session: m.session,
        source: 2,
        item: 3,
        state: PLAYING,
        caps: PLAYBACK,
        modes: 0,
        position_ms: 1100,
        duration_ms: 180000,
        band: 0,
        khz: 0,
        presets: [0; 6],
        title: [0; 96],
        artist: [0; 96],
    };
    assert_eq!(m.playback(f, track), Ok(FRAME));
    let session = m.session;
    assert_eq!(m.bt_art_show(session, 3, 1), Err(STALE), "nothing yet");
    for (index, part) in GRADIENT.chunks(CHUNK).enumerate() {
        assert!(m.panel.current_cover().is_none());
        assert!(m.bt_art.push(1, GRADIENT.len(), index, part));
    }
    assert_eq!(m.bt_art_show(session, 4, 1), Err(STALE), "another track");
    assert_eq!(m.bt_art_show(session, 3, 2), Err(STALE), "another image");
    assert!(m.bt_art_show(session, 3, 1).unwrap() & FRAME != 0);
    assert!(m.panel.current_cover().is_some());
    assert_compact_frame_clean(m.frame.as_ref().unwrap(), "Bluetooth cover");

    // The next track drops it; the same image can be shown again without resending.
    track.item = 4;
    m.playback(f, track).unwrap();
    assert!(m.panel.current_cover().is_none());
    assert!(m.bt_art_show(session, 4, 1).is_ok());
    assert!(m.panel.current_cover().is_some());
}
