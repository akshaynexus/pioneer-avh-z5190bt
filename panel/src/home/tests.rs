use super::*;
use avh_state::catalog;
const NOW: u32 = 29_974_208;

fn opened() -> Home {
    let mut m = Home::start(&[], NOW, Some(false)).unwrap();
    m.acquire().unwrap();
    m
}
fn hit(m: &mut Home, act: Act, ms: u32) -> i32 {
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
        for p in &cat.sections {
            hit(&mut m, Act::Menu(Command::Open(View::Leaf(&p.id))), 70);
            pages += 1;
            assert_eq!(m.status().detail, pages);
            for r in &p.rows {
                if r.kind != catalog::Kind::Choice && !matches!(r.id.as_str(), "recipe" | "slot") {
                    continue;
                }
                hit(&mut m, Act::Menu(Command::Tap(&r.id)), 100);
                assert_eq!(m.panel.menu.current(), Some(View::Choices(&r.id)));
                choices += 1;
                assert!(m
                    .frame
                    .as_ref()
                    .unwrap()
                    .center(Act::Menu(Command::Choose(&r.id, 0)))
                    .is_some());
                hit(&mut m, Act::Menu(Command::Back), 120);
            }
            hit(&mut m, Act::Menu(Command::Back), 140);
        }
    }
    assert_eq!((pages, choices), (61, 72));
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
    m.input(f, Input::Down(160, 220), 300).unwrap();
    m.input(f, Input::Move(500, 220), 330).unwrap();
    track.position_ms = 2400;
    m.playback(f, track).unwrap();
    assert_eq!(m.input(f, Input::Up(464, 220), 390), Ok(TRANSPORT | FRAME));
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
        let actual = m.setting(rev, &row.id);
        if matches!(row.kind, Kind::Range | Kind::Toggle | Kind::Choice) || row.id == "contrast" {
            let v = actual.unwrap_or_else(|e| panic!("{} {e}", row.id));
            assert!(row.id == "contrast" || row.valid(v), "{} {v}", row.id);
            seen.insert(&row.id);
        } else {
            assert_eq!(actual, Err(INVALID), "{}", row.id);
        }
    }
    assert_eq!(seen.len(), 145);
    assert_eq!(
        m.setting(rev, "time_year"),
        Ok(avh_state::clock::Date::from_minutes(NOW).unwrap().0[0])
    );
    hit(&mut m, Act::Source(4), 1);
    hit(&mut m, Act::Level(-1), 53);
    assert_eq!(m.setting(rev, "monitor_db"), Err(STALE));
    assert_eq!(m.setting(m.revision, "monitor_db"), Ok(-1));
}
