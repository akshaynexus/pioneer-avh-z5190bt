//! Native Linux panel and reproducible renderer for the AVH development image.
mod surface;
use avh_panel::{menu, screen, ui};
use avh_state::{
    connection::{self, Mode},
    Result, Settings,
};
use screen::{Display, Touch};
use std::{
    env, fs,
    io::{self, BufRead},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use ui::{Act, Frame, Knob, Page, Panel};

const USAGE: &str = "avh-panel demo OUT-DIRECTORY
avh-panel selftest [VM-FRAMEBUFFER]
avh-panel console SETTINGS.json
avh-panel surface SETTINGS.json
avh-panel service start|status|stop|suspend|resume|release|framebuffer FB_INDEX EVENT_INDEX
avh-panel service illumination day|night
avh-panel framebuffer /dev/fbN /dev/input/eventN SETTINGS.json [BACKLIGHT-CLASS-NAME]
Use AVH_CONTROL to select an existing receiver socket. No automatic device selection.";
fn control_path() -> Option<PathBuf> {
    env::var_os("AVH_CONTROL").map(PathBuf::from)
}
fn refresh(m: &mut Panel, policy: Option<(Mode, bool)>) -> Result<bool> {
    let before = m.connection;
    let last_wireless = m.wireless;
    m.wireless = avh_state::wireless::Report::read();
    let state = control_path().map(|p| connection::request(&p, policy));
    m.connection = match state {
        Some(Ok(status)) => Some(status),
        Some(Err(e)) if policy.is_some() => {
            m.connection = None;
            return Err(e);
        }
        _ => None,
    };
    Ok(m.connection != before || m.wireless != last_wireless)
}
fn open(path: &str) -> Result<Panel> {
    let mut m = Panel::new(if Path::new(path).try_exists()? {
        Settings::load(path)?
    } else {
        let settings = Settings::default();
        settings.save(path)?;
        settings
    });
    m.wallpaper = avh_state::transfer::local_image(Path::new(path))?.map(Into::into);
    refresh(&mut m, None)?;
    if m.settings.schedule(menu::minutes()) {
        m.settings.save(path)?
    }
    Ok(m)
}
fn capture(m: &Panel, dest: Option<&Path>, name: &str, fb: Option<&Display>) -> Result<Frame> {
    let f = m.render();
    if let Some(root) = dest {
        f.p.pixels.save_png(root.join(format!("{name}.png")))?
    }
    if let Some(device) = fb {
        device.show(&f)?
    }
    Ok(f)
}
fn hit(m: &mut Panel, act: Act) -> Result<()> {
    let f = m.render();
    let (x, y) = f.center(act).ok_or_else(|| format!("No visible {act:?}"))?;
    let actual = f.pick(x, y).ok_or("Blank target")?;
    if actual != act {
        return Err("Hit map mismatch".into());
    }
    let change = m.apply(actual, x);
    if change.is_some() {
        refresh(m, change)?;
    }
    Ok(())
}
fn details(root: Option<&Path>, fb: Option<&Display>) -> Result<()> {
    use menu::{Command as Cmd, View};
    let mut ui = Panel::default();
    hit(&mut ui, Act::Show(Page::Settings))?;
    capture(&ui, root, "settings", fb)?;
    for cmd in [
        Cmd::Open(View::Category(
            avh_state::catalog::groups()
                .iter()
                .position(|g| g.id == "tuning")
                .ok_or("Missing speaker setup")?,
        )),
        Cmd::Open(View::Leaf("timing")),
        Cmd::Tap("time_align"),
        Cmd::Tap("distances"),
        Cmd::Delta("dist0", -1),
        Cmd::Pin("distances"),
    ] {
        hit(&mut ui, Act::Menu(cmd))?;
    }
    capture(&ui, root, "speaker-distances", fb)?;
    hit(&mut ui, Act::Menu(Cmd::Back))?;
    hit(&mut ui, Act::Menu(Cmd::Tap("delayview")))?;
    capture(&ui, root, "speaker-delays", fb)?;
    let saved = Settings::parse(&ui.settings.encode()?)?;
    if saved.speaker_delay(0) != 1 || saved.favorites != ["distances"] {
        return Err("Missing detailed preferences".into());
    }
    if let Some(dir) = root {
        let menus = dir.join("settings");
        fs::create_dir_all(&menus)?;
        for (i, g) in avh_state::catalog::groups().iter().enumerate() {
            hit(&mut ui, Act::Show(Page::Settings))?;
            hit(&mut ui, Act::Menu(Cmd::Open(View::Category(i))))?;
            capture(&ui, Some(&menus), &format!("group-{}", g.id), None)?;
            for p in g.sections {
                hit(&mut ui, Act::Menu(Cmd::Open(View::Leaf(p.id))))?;
                capture(&ui, Some(&menus), p.id, None)?;
                hit(&mut ui, Act::Menu(Cmd::Back))?;
            }
        }
    }
    println!("AVH-LAB detailed settings, favorites and computed speaker delays passed");
    Ok(())
}
fn sequence(root: Option<&Path>, fb: Option<&Display>) -> Result<()> {
    use ui::{
        Act::*,
        Page::{Eq, Home, Light, Phone},
    };
    if let Some(path) = root {
        fs::create_dir_all(path)?;
    }
    let mut m = Panel::default();
    if root.is_none() && env::var_os("AVH_TEST_ADMISSION").is_some() {
        refresh(&mut m, None)?;
    }
    capture(&m, root, "home", fb)?;
    hit(&mut m, Source(0))?;
    if m.page != Phone(Mode::Apple) {
        return Err("CarPlay tap failed".into());
    }
    capture(&m, root, "carplay", fb)?;
    hit(&mut m, Show(Home))?;
    hit(&mut m, Source(1))?;
    if m.page != Phone(Mode::Android) {
        return Err("Android Auto tap failed".into());
    }
    if let Some(s) = m.connection.filter(|s| s.configured(Mode::Android)) {
        let prior = s.allowed(Mode::Android);
        hit(&mut m, Allow(Mode::Android, !prior))?;
        if m.connection
            .is_none_or(|s| s.allowed(Mode::Android) == prior)
        {
            return Err("Admission did not change".into());
        }
        hit(&mut m, Allow(Mode::Android, prior))?;
        println!("AVH-LAB panel changed and restored wireless admission through the local socket");
    }
    capture(&m, root, "android-auto", fb)?;
    for a in [
        Show(Home),
        Arrange,
        Source(0),
        Source(1),
        Arrange,
        Show(Eq),
        Adjust(Knob::Equalize(0, 3), 1),
        Adjust(Knob::Equalize(0, 3), 1),
        Adjust(Knob::Equalize(4, 8), -1),
        Adjust(Knob::Equalize(9, 12), 1),
    ] {
        hit(&mut m, a)?
    }
    capture(&m, root, "equalizer", fb)?;
    for a in [
        Band(2),
        Adjust(Knob::Equalize(2, 2), -1),
        Preset(1),
        Preset(0),
    ] {
        hit(&mut m, a)?
    }
    capture(&m, root, "bands", fb)?;
    for a in [
        Undo,
        Show(Page::Sub),
        Act::Sub,
        Adjust(Knob::Cutoff, 1),
        Adjust(Knob::Trim, 1),
        Phase,
        Adjust(Knob::Delay, 1),
        Adjust(Knob::Width, 1),
    ] {
        hit(&mut m, a)?
    }
    capture(&m, root, "subwoofer", fb)?;
    for a in [Show(Light), Night(true), Adjust(Knob::Light, 1)] {
        hit(&mut m, a)?
    }
    capture(&m, root, "night", fb)?;
    hit(&mut m, Max)?;
    hit(&mut m, Contrast)?;
    capture(&m, root, "daylight", fb)?;
    hit(&mut m, Show(Home))?;
    capture(&m, root, "contrast", fb)?;
    let mut loaded = Settings::parse(&m.settings.encode()?)?;
    let c = &mut loaded.mixer;
    if c.curve() != [4, 4, 4, 4, -2, -2, -2, -2, -2, 2, 2, 2, 2]
        || !c.sub()
        || c.trim() != 1
        || c.frequency() != 1000
        || c.width() != 105
        || c.delay() != 1
        || !c.reversed()
        || c.source_at(0) != 1
        || !loaded.contrast
        || c.request() != 100
    {
        return Err("Control sequence mismatch".into());
    }
    c.set_night(true);
    if c.step() != 15 {
        return Err("Night profile lost".into());
    }
    if let Some(path) = root {
        m.settings.save(path.join("settings.json"))?
    }
    details(root, fb)?;
    println!(
        "AVH-LAB native panel 840x480 source order, 13 bands, A/B, subwoofer, day and night passed"
    );
    Ok(())
}
// Console paths are plain text through the end of the line. Parsing a list of
// words would discard spaces in a directory such as "Pioneer firmware".
fn save_path(line: &str) -> Option<&str> {
    let (verb, path) = line.trim().split_once(char::is_whitespace)?;
    let path = path.trim_start();
    (verb == "save" && !path.is_empty()).then_some(path)
}
fn console(path: &str) -> Result<()> {
    let mut m = open(path)?;
    println!("Commands: tap X Y | save FILE.png | read | quit");
    for line in io::stdin().lock().lines() {
        let l = line?;
        refresh(&mut m, None)?;
        if let Some(file) = save_path(&l) {
            m.render().p.pixels.save_png(file)?;
            continue;
        }
        let args: Vec<_> = l.split_whitespace().collect();
        match *args.as_slice() {
            ["tap", x, y] => {
                let x = x.parse()?;
                let y = y.parse()?;
                if let Some(a) = m.render().pick(x, y) {
                    let before = m.settings.clone();
                    if let Some(policy) = m.apply_position(a, x, y) {
                        refresh(&mut m, Some(policy))?;
                    }
                    if before != m.settings {
                        m.settings.save(path)?
                    }
                }
            }
            ["read"] => println!(
                "{:?} {:?} {}",
                m.page,
                m.connection,
                String::from_utf8(m.settings.encode()?)?
            ),
            ["quit"] => break,
            _ => return Err("Unknown panel command".into()),
        }
    }
    Ok(())
}
const FRAME_PERIOD: Duration = Duration::from_nanos(1_000_000_000 / 60);

fn next_preview(previous: Instant, now: Instant) -> Instant {
    // Keep a regular cadence despite timer jitter. After idle or a long
    // render, start a fresh period without queuing catch-up frames.
    if now < previous || now.duration_since(previous) >= FRAME_PERIOD {
        now + FRAME_PERIOD
    } else {
        previous + FRAME_PERIOD
    }
}
#[test]
fn preview_deadlines_absorb_jitter_and_drop_missed_ticks() {
    let base = Instant::now();
    let mut next = base;
    for i in 0..60 {
        next = next_preview(next, base + i * FRAME_PERIOD + Duration::from_micros(900));
    }
    assert_eq!(next, base + 60 * FRAME_PERIOD);
    let late = next + FRAME_PERIOD * 5;
    assert_eq!(next_preview(next, late), late + FRAME_PERIOD);
    assert_eq!(next_preview(late, next), next + FRAME_PERIOD);
}

fn framebuffer(fb: &str, input: &str, path: &str, light: Option<&str>) -> Result<()> {
    let screen = Display::open(fb)?;
    let mut touch = Touch::open(input)?;
    let mut m = open(path)?;
    let mut frame = m.render();
    screen.show(&frame)?;
    let mut poll = Instant::now();
    let mut level = None;
    let mut shown = None;
    // Limit continuous previews to display cadence. Input and releases
    // wake the poll immediately, including while a redraw is pending.
    let mut next_frame = Instant::now();
    let mut minute = menu::minutes();
    loop {
        let mut dirty = false;
        if light.is_some() && level != Some(m.settings.request()) {
            level = Some(m.settings.request());
            if let Some(name) = light {
                screen::set_light(name, m.settings.request())?;
            }
        }
        touch.input.configure(
            &m.settings,
            m.page == Page::Settings && m.menu.calibrating(),
        );
        let mut wait = Duration::from_millis(500).saturating_sub(poll.elapsed());
        if touch.input.preview() != shown {
            wait = wait.min(next_frame.saturating_duration_since(Instant::now()));
        }
        if let Some((a, x)) = touch.wait(&frame, wait)? {
            let before = m.settings.clone();
            if let Some(policy) = m.apply_position(a, x, touch.input.last_y()) {
                if let Err(e) = refresh(&mut m, Some(policy)) {
                    eprintln!("Receiver unavailable. {e}")
                }
            }
            if before != m.settings {
                m.settings.save(path)?
            }
            dirty = true;
        }
        if poll.elapsed() >= Duration::from_millis(500) {
            poll = Instant::now();
            dirty |= refresh(&mut m, None)? && matches!(m.page, Page::Phone(_) | Page::Settings);
            let new_minute = menu::minutes();
            if new_minute != minute {
                minute = new_minute;
                if m.settings.schedule(minute) {
                    m.settings.save(path)?;
                    dirty = true;
                }
                dirty |= m.clock_visible();
            }
        }
        let now = touch.input.preview();
        let press = touch.input.pressed_control(&frame);
        if press != m.pressed_area {
            let first = m.pressed_area.is_none() && now.is_none() && shown.is_none() && !dirty;
            m.pressed_area = press;
            if let Some(area) = press.filter(|_| first) {
                let region = frame.press_control(area);
                screen.show_regions(&frame, Some(region))?;
                continue;
            }
            dirty = true;
        }
        if dirty || now != shown && (now.is_none() || Instant::now() >= next_frame) {
            next_frame = next_preview(next_frame, Instant::now());
            let regions = match (shown, now) {
                (Some((old, _)), Some((act, x))) if old == act && !dirty => {
                    frame.repaint_slider(&m, act, x)
                }
                _ => None,
            };
            if regions.is_none() {
                frame = m.preview_into(Some(frame.p.pixels), now);
            }
            screen.show_regions(&frame, regions)?;
            shown = now;
        }
    }
}
fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    match *args.as_slice() {
        ["demo", path] => sequence(Some(Path::new(path)), None),
        ["selftest"] => sequence(None, None),
        ["selftest", path] => {
            let fb = Display::open(path)?;
            println!("AVH-LAB Linux framebuffer {:?}", fb.size());
            sequence(None, Some(&fb))
        }
        ["console", path] => console(path),
        ["surface", path] => surface::run(path),
        ["service", ref args @ ..] => surface::boot::command(args),
        ["framebuffer", fb, input, path] => framebuffer(fb, input, path, None),
        ["framebuffer", fb, input, path, name] => framebuffer(fb, input, path, Some(name)),
        [] | ["-h"] | ["--help"] => {
            println!("{USAGE}");
            Ok(())
        }
        _ => Err(USAGE.into()),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn screenshot_paths_with_spaces() {
        assert_eq!(
            save_path(" save  Pioneer firmware/bright day.png "),
            Some("Pioneer firmware/bright day.png")
        );
        assert_eq!(save_path("save\tday.png"), Some("day.png"));
        assert_eq!(save_path("save "), None);
        assert_eq!(save_path("save-as foo.png"), None);
        assert_eq!(save_path("tap 12 42"), None);
    }
    #[test]
    fn navigation_and_tuning() {
        sequence(None, None).unwrap()
    }
    #[test]
    fn maximum_changes_day_only() {
        let mut ui = Panel::default();
        ui.settings.mixer.set_step(40);
        ui.settings.mixer.set_night(true);
        ui.settings.mixer.set_step(9);
        ui.apply(Act::Max, 0);
        let mut next = Settings::parse(&ui.settings.encode().unwrap())
            .unwrap()
            .mixer;
        assert!(!next.night());
        assert_eq!(next.step(), 48);
        next.set_night(true);
        assert_eq!(next.step(), 9);
    }
    #[test]
    fn all_controls_in_bounds_and_unambiguous() {
        for page in [
            Page::Home,
            Page::Phone(Mode::Apple),
            Page::Phone(Mode::Android),
            Page::Eq,
            Page::Sub,
            Page::Light,
        ] {
            for fine in [false, true] {
                let m = Panel {
                    page,
                    fine,
                    ..Default::default()
                };
                check(&m);
            }
        }
    }
    fn check(m: &Panel) {
        let f = m.render();
        for (i, (r, act)) in f.hits.iter().enumerate() {
            assert!(
                r.0 >= 0
                    && r.1 >= 0
                    && r.0 + r.2 <= 840
                    && r.1 + r.3 <= 480
                    && r.2 >= 56
                    && r.3 >= 56,
                "{act:?} {r:?}"
            );
            for (b, other) in &f.hits[..i] {
                assert!(
                    r.0 + r.2 <= b.0 || b.0 + b.2 <= r.0 || r.1 + r.3 <= b.1 || b.1 + b.3 <= r.1,
                    "{act:?} overlaps {other:?}"
                );
            }
        }
    }
    #[test]
    fn stage_slider_endpoints_accept_the_guest_touch_sequence() {
        let mut ui = Panel::default();
        for (x, y) in [
            (44, 423),
            (244, 123),
            (538, 110),
            (334, 112),
            (672, 180),
            (786, 39),
        ] {
            let action = ui
                .render()
                .pick(x, y)
                .unwrap_or_else(|| panic!("Missed tap at {x},{y}"));
            ui.apply_position(action, x, y);
        }
        assert_eq!(ui.settings.value("balance"), -15);
        assert_eq!(ui.settings.value("fader"), 15);
        assert_eq!(ui.settings.favorites, ["stage"]);
    }
    #[test]
    fn native_settings_pages() {
        use avh_state::catalog::{groups, Kind};
        use menu::{Command as Cmd, View};
        let mut count = 0;
        let mut opts = 0;
        let mut ui = Panel::default();
        for (i, g) in groups().iter().enumerate() {
            hit(&mut ui, Act::Show(Page::Settings)).unwrap();
            check(&ui);
            hit(&mut ui, Act::Menu(Cmd::Open(View::Category(i)))).unwrap();
            check(&ui);
            for p in g.sections {
                hit(&mut ui, Act::Menu(Cmd::Open(View::Leaf(p.id)))).unwrap();
                check(&ui);
                count += 1;
                for r in p.rows {
                    let mut test = ui.clone();
                    match r.kind {
                        Kind::Choice | Kind::Action | Kind::Toggle => {
                            if matches!(r.id, "undo" | "load_audio") {
                                continue;
                            }
                            let a = Act::Menu(Cmd::Tap(r.id));
                            hit(&mut test, a).unwrap();
                            check(&test);
                            if let Some(View::Choices(id)) = test.menu.current() {
                                opts += 1;
                                hit(&mut test, Act::Menu(Cmd::Choose(id, 0))).unwrap();
                            }
                        }
                        Kind::Range => {
                            if r.unit == "code" {
                                hit(&mut test, Act::Menu(Cmd::Tap(r.id))).unwrap();
                                check(&test);
                                for digit in [0, 5, 1, 4] {
                                    hit(&mut test, Act::Menu(Cmd::Digit(digit))).unwrap();
                                }
                                check(&test);
                                hit(&mut test, Act::Menu(Cmd::AcceptCode(r.id))).unwrap();
                                assert_eq!(test.settings.value(r.id), 514);
                            } else {
                                hit(&mut test, Act::Menu(Cmd::Slide(r.id))).unwrap();
                            }
                        }
                        Kind::Read => (),
                    }
                }
                hit(&mut ui, Act::Menu(Cmd::Back)).unwrap();
            }
        }
        assert_eq!((count, opts), (65, 79));
    }
    #[test]
    fn sixteen_point_calibration_is_atomic() {
        use menu::{Command as Cmd, View};
        let mut panel = Panel {
            page: Page::Settings,
            ..Default::default()
        };
        panel.settings.calibration = [3; 4];
        panel.apply(Act::Menu(Cmd::Open(View::Leaf("touch"))), 0);
        hit(&mut panel, Act::Menu(Cmd::Tap("fine_cal"))).unwrap();
        for i in 0..16 {
            let f = panel.render();
            let (x, y) = f.center(Act::Menu(Cmd::Target)).unwrap();
            check(&panel);
            assert_eq!(panel.settings.calibration, [3; 4]);
            assert!(panel.settings.touch_grid.is_none());
            let act = f.pick(x + 4, y - 3).unwrap();
            panel.apply_position(act, x + 4, y - 3);
            if i == 0 {
                assert_eq!(panel.settings.calibration, [3; 4]);
            }
        }
        let decoded = Settings::parse(&panel.settings.encode().unwrap()).unwrap();
        assert_eq!(decoded.calibration, [0; 4]);
        assert_eq!(decoded.touch_grid, Some([[-4, 3]; 16]));
        assert!(!panel.menu.calibrating());
        hit(&mut panel, Act::Menu(Cmd::Back)).unwrap();
        hit(&mut panel, Act::Menu(Cmd::Tap("reset_cal"))).unwrap();
        assert!(panel.settings.touch_grid.is_none());
    }
    #[test]
    fn automatic_illumination_respects_the_trigger() {
        let mut p = Panel {
            headlights: Some(true),
            ..Panel::default()
        };
        assert!(!p.sync_illumination());
        assert_eq!(p.settings.request(), 100);
        p.settings.set("theme_mode", 2);
        p.menu_action(menu::Command::Choose("trigger", 2), 0);
        assert!(p.settings.dark());
        assert_eq!(p.settings.step(), 14);
        p.headlights = Some(false);
        assert!(p.sync_illumination());
        assert!(!p.settings.dark());
        assert_eq!(p.settings.request(), 100);
        p.apply(Act::Night(true), 0);
        assert!(!p.sync_illumination());
        assert_eq!(p.settings.step(), 14);
    }
    #[test]
    fn theme_button_preserves_dimmer_trigger() {
        let mut panel = Panel::default();
        panel.settings.set("trigger", 2);
        hit(&mut panel, Act::Palette).unwrap();
        assert!(!panel.settings.dark());
        assert_eq!(
            (panel.settings.value("trigger"), panel.settings.step()),
            (2, 48)
        );
        hit(&mut panel, Act::Palette).unwrap();
        assert!(panel.settings.dark());
    }
    #[test]
    fn partial_calibration_never_changes_input() {
        use menu::{Command as Cmd, View};
        let mut m = Panel {
            page: Page::Settings,
            ..Default::default()
        };
        m.apply(Act::Menu(Cmd::Open(View::Calibrate)), 0);
        for (x, y) in [(178, 145), (775, 145), (775, 398), (178, 398)] {
            assert_eq!(m.settings.calibration, [0; 4]);
            let a = m.render().pick(x, y).unwrap();
            m.apply_position(a, x, y);
        }
        assert_eq!(m.settings.calibration, [-10, -10, -5, -5]);
    }
}
