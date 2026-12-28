//! Touch settings, shared with the offline preview through state/pages.json.
//! Device-only options are saved as preferences. No vehicle commands are sent.
use crate::{
    draw::Area,
    icons::Icon,
    ui::{Act, Frame, Page, Panel},
};
use alloc::{
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};
use avh_state::{
    catalog::{self, groups, item, page, Kind, Row},
    connection::Mode,
};

type Id = &'static str;
const TARGETS: [(i32, i32); 4] = [(168, 140), (765, 140), (765, 393), (168, 393)];
#[derive(Clone, Copy, Eq, PartialEq, Debug)]
pub enum View {
    Category(usize),
    Favorites,
    Leaf(Id),
    Choices(Id),
    Reset(Id),
    Calibrate,
    Code(Id),
}
#[derive(Clone, Copy, Eq, PartialEq, Debug)]
pub enum Command {
    Open(View),
    Back,
    Pin(Id),
    Tap(Id),
    Delta(Id, i16),
    Choose(Id, i16),
    Slide(Id),
    Confirm(Id),
    Target,
    Digit(u8),
    Erase,
    AcceptCode(Id),
}
#[derive(Default, Clone)]
pub struct Menu {
    stack: Vec<View>,
    points: Vec<(i16, i16)>,
    fine_cal: bool,
    digits: String,
}
impl Menu {
    pub fn current(&self) -> Option<View> {
        self.stack.last().copied()
    }
    pub fn calibrating(&self) -> bool {
        self.current() == Some(View::Calibrate) && self.points.len() < self.targets().len()
    }
    fn targets(&self) -> &'static [(i32, i32)] {
        const FINE: [(i32, i32); 16] = [
            (168, 140),
            (367, 140),
            (566, 140),
            (765, 140),
            (168, 224),
            (367, 224),
            (566, 224),
            (765, 224),
            (168, 309),
            (367, 309),
            (566, 309),
            (765, 309),
            (168, 393),
            (367, 393),
            (566, 393),
            (765, 393),
        ];
        if self.fine_cal {
            &FINE
        } else {
            &TARGETS
        }
    }
    fn push(&mut self, view: View) {
        if let Some(index) = self.stack.iter().position(|&v| v == view) {
            self.stack.truncate(index + 1);
            return;
        }
        if self.stack.len() < 12 {
            self.stack.push(view)
        }
    }
}
pub fn minutes() -> i16 {
    let [_, _, _, hour, minute] = avh_state::clock::Date::system().0;
    hour * 60 + minute
}
fn extent(id: &str) -> (i32, i32) {
    match id {
        "near" | "far" | "shift" | "horizon" => (565, 700),
        _ => (334, 672),
    }
}
fn options(id: Id) -> Vec<&'static str> {
    match id {
        "recipe" => vec!["Super Bass", "Powerful", "Todoroki", "Vocal", "Flat"],
        "slot" => vec!["A", "B"],
        _ => item(id)
            .unwrap()
            .options
            .iter()
            .map(String::as_str)
            .collect(),
    }
}
impl Panel {
    pub fn clock_visible(&self) -> bool {
        self.page == Page::Home && self.settings.value("clock") != 0
            || self.page == Page::Settings
                && matches!(
                    self.menu.current(),
                    Some(View::Leaf("date_time" | "set_clock"))
                )
    }
    pub fn apply_position(&mut self, a: Act, x: i32, y: i32) -> Option<(Mode, bool)> {
        if a == Act::Menu(Command::Target) {
            let targets = self.menu.targets();
            let off = &mut self.menu.points;
            let &(target_x, target_y) = targets.get(off.len())?;
            let limit = if self.menu.fine_cal { 24 } else { 48 };
            if (x - target_x).abs() > limit || (y - target_y).abs() > limit {
                return None;
            }
            off.push(((target_x - x) as i16, (target_y - y) as i16));
            if self.menu.fine_cal && off.len() == 16 {
                self.settings.touch_grid = Some(core::array::from_fn(|i| [off[i].0, off[i].1]));
                self.settings.calibration = [0; 4];
            } else if !self.menu.fine_cal && off.len() == 4 {
                self.settings.touch_grid = None;
                self.settings.calibration = [
                    (off[0].0 + off[3].0) / 2,
                    (off[1].0 + off[2].0) / 2,
                    (off[0].1 + off[1].1) / 2,
                    (off[2].1 + off[3].1) / 2,
                ];
            }
            return None;
        }
        self.apply(a, x)
    }
    pub fn menu_action(&mut self, cmd: Command, x: i32) {
        use Command::*;
        let s = &mut self.settings;
        match cmd {
            Open(view) => self.menu.push(view),
            Back => {
                self.menu.stack.pop();
            }
            Pin(id) => {
                s.pin(id);
            }
            Delta(id, d) => {
                let r = item(id).unwrap();
                s.set(id, s.value(id) + d * r.step);
            }
            Slide(id) => {
                let r = item(id).unwrap();
                let (left, right) = extent(id);
                let steps = i32::from((s.time_limit(id, r.max) - r.min) / r.step);
                let at = ((x - left).clamp(0, right - left) * steps + (right - left) / 2)
                    / (right - left);
                s.set(id, r.min + at as i16 * r.step);
            }
            Choose(id, index) => {
                match id {
                    "recipe" => {
                        s.mixer.recipe(index as usize);
                        self.page = Page::Eq;
                        self.fine = false;
                    }
                    "slot" => s.mixer.select_slot(index as usize),
                    _ => {
                        s.set(id, index);
                    }
                }
                self.menu.stack.pop();
            }
            Tap(id) => {
                if id == "source_picture" && self.menu.current() == Some(View::Leaf("camera_view"))
                {
                    s.set("picture_source", 7);
                }
                if page(id).is_some() {
                    self.menu.push(View::Leaf(id));
                    return;
                }
                let r = item(id).unwrap();
                match id {
                    "carplay" | "android" => {
                        s.mixer.choose_source(usize::from(id == "android"));
                        self.page = Page::Phone(if id == "carplay" {
                            Mode::Apple
                        } else {
                            Mode::Android
                        });
                    }
                    "display" => self.page = Page::Light,
                    "equalizer" => self.page = Page::Eq,
                    "subwoofer" => self.page = Page::Sub,
                    "undo" => s.mixer.undo(),
                    "copy" => s.mixer.copy_slot(),
                    "restore_space" => {
                        for id in ["space", "seat", "rear_lag"] {
                            s.details.remove(id);
                        }
                        s.mixer.set_width(100);
                    }
                    "center" => {
                        for k in ["balance", "fader", "seat", "space"] {
                            s.details.remove(k);
                        }
                    }
                    "contrast" => s.contrast = !s.contrast,
                    "sync_clock" => s.sync_clock(),
                    "guide_default" => s.restore_page(page("guide").unwrap()),
                    "reset_picture" => self.menu.push(View::Reset(id)),
                    _ if r.unit == "code" => {
                        self.menu.digits.clear();
                        self.menu.push(View::Code(id));
                    }
                    "calibrate" | "fine_cal" => {
                        self.menu.fine_cal = id == "fine_cal";
                        self.menu.points.clear();
                        self.menu.push(View::Calibrate)
                    }
                    "reset_cal" => {
                        s.calibration = [0; 4];
                        s.touch_grid = None;
                    }
                    "save_audio" if !s.has_sound() => s.save_sound(),
                    "load_audio" if !s.has_sound() => (),
                    "save_audio" | "load_audio" | "reset_audio" | "reset_screen" | "reset_all" => {
                        self.menu.push(View::Reset(id))
                    }
                    _ if id == "slot" || id == "recipe" || r.kind == Kind::Choice => {
                        self.menu.push(View::Choices(id))
                    }
                    _ if r.kind == Kind::Toggle => {
                        s.set(id, 1 - s.value(id));
                    }
                    _ => (),
                }
            }
            Confirm(id) => {
                match id {
                    "save_audio" => s.save_sound(),
                    "load_audio" => {
                        s.load_sound();
                    }
                    "reset_audio" => s.reset_sound(),
                    "reset_screen" => s.clear_display(),
                    "reset_picture" => s.clear_picture(),
                    "reset_all" => {
                        *s = Default::default();
                        self.menu = Menu::default();
                        self.fine = false;
                    }
                    _ => (),
                }
                self.menu.stack.pop();
            }
            Digit(v) => {
                if v < 10 && self.menu.digits.len() < 4 {
                    self.menu.digits.push(char::from(b'0' + v));
                }
            }
            Erase => {
                self.menu.digits.pop();
            }
            AcceptCode(id) => {
                if self.menu.current() == Some(View::Code(id)) && self.menu.digits.len() == 4 {
                    if let Ok(n) = self.menu.digits.parse::<i16>() {
                        s.set(id, n);
                        self.menu.stack.pop();
                    }
                    self.menu.digits.clear();
                }
            }
            Target => (),
        }
        s.schedule(minutes());
        self.sync_illumination();
    }
}

impl Frame {
    fn cmd(&mut self, r: Area, cmd: Command) {
        self.add(r, Act::Menu(cmd))
    }
    fn header(&mut self, title: &str, back: bool) {
        let t = self.p.t;
        if back {
            self.p.icon(Icon::Back, 132, 39, 25, t.key);
            self.cmd(Area(102, 8, 62, 62), Command::Back);
        }
        let x = if back { 170 } else { 116 };
        self.p
            .text(Area(x, 7, 724 - x, 64), title, 27, t.text, false, false);
    }
    fn tiles(&mut self, items: &[(&str, &str, &str, View)]) {
        let t = self.p.t;
        let rows = items.len().div_ceil(2).max(1) as i32;
        let h = (388 / rows).min(96);
        for (i, &(name, subtitle, hex, view)) in items.iter().enumerate() {
            let r = Area(116 + 360 * (i % 2) as i32, 78 + h * (i / 2) as i32, 336, h);
            let ch = u32::from_str_radix(hex, 16)
                .ok()
                .and_then(char::from_u32)
                .unwrap_or('?');
            self.p.icon(Icon::Symbol(ch), r.0 + 20, r.cy(), 26, t.key);
            let y = if subtitle.is_empty() {
                r.cy()
            } else {
                r.cy() - 12
            };
            self.p
                .left(Area(r.0 + 48, y - 16, 287, 32), name, 18, t.text);
            if !subtitle.is_empty() {
                self.p.note(Area(r.0 + 48, y + 11, 287, 26), subtitle, 14)
            }
            if i + 2 < items.len() {
                self.p.block(Area(r.0, r.1 + r.3 - 1, r.2, 1), 0, t.edge)
            }
            self.cmd(r, Command::Open(view))
        }
    }
    fn choices(&mut self, m: &Panel, id: Id) {
        self.header(&item(id).unwrap().label, true);
        let mut entries = if m.receiver_build && id == "atmos_mode" {
            vec!["Multichannel", "Stereo only"]
        } else {
            options(id)
        };
        if id == "seat" && m.settings.value("speaker_mode") == 1 {
            entries.pop();
        }
        let selected = match id {
            "recipe" => -1,
            "slot" => m.settings.mixer.slot() as i16,
            _ => m.settings.value(id),
        };
        let h = (388 / entries.len().div_ceil(2) as i32).min(93);
        let t = self.p.t;
        for (i, name) in entries.iter().enumerate() {
            let r = Area(116 + 360 * (i % 2) as i32, 78 + h * (i / 2) as i32, 336, h);
            let on = selected == i as i16;
            if on {
                self.p.block(Area(r.0, r.1 + 3, r.2, r.3 - 6), 16, t.shade);
                self.p.icon(Icon::Check, r.0 + 300, r.cy(), 24, t.on_shade);
            }
            self.p.left(
                Area(r.0 + 16, r.1, 268, r.3),
                name,
                18,
                if on { t.on_shade } else { t.text },
            );
            self.cmd(r, Command::Choose(id, i as i16));
        }
    }
    fn row(&mut self, m: &Panel, r: &'static Row, b: Area) {
        let t = self.p.t;
        let s = &m.settings;
        let id = r.id.as_str();
        let v = s.value(id);
        let y = b.cy();
        let label = if m.receiver_build && id == "atmos_mode" {
            "Decoded input"
        } else if m.receiver_build && id == "raw_joc" {
            "Multichannel input"
        } else if s.value("speaker_mode") == 1 {
            match id {
                "gain0" | "dist0" | "lag0" => "High left",
                "gain1" | "dist1" | "lag1" => "High right",
                "gain2" | "dist2" | "lag2" => "Mid left",
                "gain3" | "dist3" | "lag3" => "Mid right",
                _ => r.label.as_str(),
            }
        } else {
            r.label.as_str()
        };
        let blocked = match id {
            "center_db" | "height_db" | "surround_db" | "joc_layout"
                if s.value("atmos_mode") == 1 =>
            {
                Some(if m.receiver_build {
                    "Stereo only"
                } else {
                    "Local playback off"
                })
            }
            "height_db" if s.value("joc_layout") == 1 => Some("Select 5.1.4"),
            "rear_output" | "fader" if s.value("speaker_mode") == 1 => Some("Standard mode only"),
            _ => None,
        };
        if let Some(reason) = blocked {
            self.p.left(Area(122, y - 25, 365, 50), label, 18, t.hint);
            self.p.label(Area(575, y - 25, 230, 50), reason, 16, t.hint);
            return;
        }
        if r.kind == Kind::Range && r.unit != "code" {
            let max = s.time_limit(id, r.max);
            let (a, z) = extent(id);
            self.p.text(
                Area(b.0, y - 22, a - b.0 - 64, 44),
                label,
                17,
                t.text,
                false,
                false,
            );
            let marker = a + (z - a) * i32::from(v - r.min) / i32::from(max - r.min);
            self.p.block(Area(a, y - 6, z - a, 12), 6, t.track);
            self.p.block(Area(a, y - 6, marker - a, 12), 6, t.key);
            self.p.block(Area(marker - 7, y - 20, 14, 40), 5, t.canvas);
            self.p.block(Area(marker - 3, y - 18, 6, 36), 3, t.key);
            self.cmd(Area(a - 4, y - 28, z - a + 8, 56), Command::Slide(id));
            for (x, d, i) in [(a - 34, -1, Icon::Minus), (z + 34, 1, Icon::Plus)] {
                let live = r.valid(v + d * r.step) && v + d * r.step <= max;
                self.p.icon(i, x, y, 24, if live { t.key } else { t.edge });
                if live {
                    self.cmd(Area(x - 28, y - 28, 56, 56), Command::Delta(id, d))
                }
            }
            self.p.label(
                Area(z + 62, y - 23, 820 - z - 62, 46),
                &r.formatted(v),
                17,
                t.key,
            );
            return;
        }
        self.p
            .text(Area(122, y - 25, 390, 50), label, 18, t.text, false, false);
        if r.kind == Kind::Toggle || id == "contrast" {
            self.switch(
                778,
                y,
                if id == "contrast" {
                    m.sunlight || s.contrast
                } else {
                    v == 1
                },
            );
            self.cmd(b, Command::Tap(id));
            return;
        }
        let actual = match id {
            "installed" if m.receiver_build => "Material 06".into(),
            "lcd" if m.receiver_build => m.refresh_millihz.map_or_else(
                || "Unverified".into(),
                |hz| format!("{}.{:03} Hz", hz / 1000, hz % 1000),
            ),
            "firmware" if m.receiver_build => "8.11 reference".into(),
            "raw_joc" if m.receiver_build => "Decoded PCM".into(),
            "cabin_route" if m.receiver_build => "4.1 or stereo".into(),
            "cp_fmt" | "aa_fmt" if m.receiver_build => "Unverified".into(),
            "atmos_mode" if m.receiver_build && v == 0 => "Multichannel".into(),
            "snapshot" => s.sound_status().into(),
            "wallpaper_input" if m.wallpaper.is_some() => "Loaded locally".into(),
            "home_background" | "av_background" if v == 3 && m.wallpaper.is_none() => {
                "Select image first".into()
            }
            "local_time" => {
                let clock = s.clock();
                format!(
                    "{}  {}",
                    clock.date(s.value("date_order").max(1)),
                    clock.time(if s.value("clock") == 1 { 1 } else { 2 })
                )
            }
            "display" if m.menu.current() == Some(View::Leaf("source_picture")) => {
                if s.mixer.night() {
                    "Night".into()
                } else {
                    "Day".into()
                }
            }
            "picture_source" if v == 0 => format!("Current · {}", s.picture_label()),
            "guide_default"
                if ["near", "far", "horizon", "shift"]
                    .iter()
                    .all(|k| !s.details.contains_key(*k)) =>
            {
                "Default".into()
            }
            "fine_cal" if s.touch_grid.is_some() => "Saved".into(),
            "calibrate" if s.calibration != [0; 4] => "Saved".into(),
            "load_audio" if !s.has_sound() => "Save first".into(),
            "slot" => ["A", "B"][s.mixer.slot()].to_string(),
            "subwoofer" => {
                if s.mixer.sub() {
                    format!("{} dB", s.mixer.trim())
                } else {
                    "Off".into()
                }
            }
            "carplay" | "android" | "wifi_status" => {
                if let Some(conn) = m.connection {
                    if id == "wifi_status" {
                        format!("{:?}", conn.step)
                    } else {
                        let mode = if id == "carplay" {
                            Mode::Apple
                        } else {
                            Mode::Android
                        };
                        if !conn.configured(mode) {
                            "Unavailable".into()
                        } else if !conn.allowed(mode) {
                            "Paused".into()
                        } else if conn.active == Some(mode) {
                            format!("{:?}", conn.step)
                        } else {
                            "Ready".into()
                        }
                    }
                } else {
                    "Offline".into()
                }
            }
            k if k.starts_with("lag") => format!("{:.2} ms", s.delay_ms(k[3..].parse().unwrap())),
            _ => r.formatted(v),
        };
        let active = r.kind != Kind::Read
            && (id != "load_audio" || s.has_sound())
            && (id != "undo" || s.mixer.undo_ready());
        if active {
            self.p.icon(Icon::Next, 794, y, 24, t.hint);
            self.cmd(b, Command::Tap(id))
        }
        let end = if active { 764 } else { 805 };
        let span = (actual.chars().count() as i32 * 9 + 16).min(240);
        self.p.text(
            Area(end - span, b.1, span, b.3),
            &actual,
            17,
            if active { t.key } else { t.hint },
            false,
            true,
        );
    }
}

impl Frame {
    fn guide(&mut self, m: &Panel) {
        let s = &m.settings;
        self.p.block(Area(116, 153, 240, 186), 8, 0x252932);
        let center = 236 + i32::from(s.value("shift")) * 240 / 100;
        let top = 153 + i32::from(s.value("horizon")) * 186 / 100;
        let half = |k| i32::from(s.value(k)) * 120 / 100;
        let (a, b) = (half("far"), half("near"));
        let point = |i: i32, d: i32| {
            (
                (center + d * (a + (b - a) * i / 3)).clamp(120, 352),
                top + (328 - top) * i / 3,
            )
        };
        for (i, c) in [(0, 0x71e696), (1, 0xffe36c), (2, 0xff8277)] {
            self.p.guide_line(
                &[point(i + 1, -1), point(i, -1), point(i, 1), point(i + 1, 1)],
                3.,
                c,
            );
        }
    }
    fn detail(&mut self, m: &Panel, id: Id) {
        let p = page(id).unwrap();
        let t = self.p.t;
        let s = &m.settings;
        if id == "picture" {
            self.header(
                &format!(
                    "Picture · {} · {}",
                    s.picture_label(),
                    if s.mixer.night() { "Night" } else { "Day" }
                ),
                true,
            )
        } else {
            self.header(&p.title, true)
        }
        let pinned = s.favorites.iter().any(|k| k == id);
        let full = s.favorites.len() >= catalog::MAX_PINS && !pinned;
        if pinned {
            self.p.dot(786, 39, 26., t.shade)
        }
        self.p.icon(
            Icon::Symbol('\u{f09a}'),
            786,
            39,
            26,
            if pinned { t.key } else { t.hint },
        );
        if !full {
            self.cmd(Area(754, 7, 64, 64), Command::Pin(id))
        }
        let mut x = 116;
        let mut y = 78;
        if id == "guide" {
            self.guide(m);
            x = 377;
        }
        if id == "keys" {
            let color = (s.value("key_r") as u32) << 16
                | (s.value("key_g") as u32) << 8
                | s.value("key_b") as u32;
            self.p.block(Area(116, 78, 696, 35), 8, color);
            y = 123;
        }
        if id == "picture" {
            for (i, c) in [
                0x1a1a1a, 0x626262, 0xbfbfbf, 0xf8f8f8, 0xf6b922, 0x28ab68, 0x157ff1, 0xe04550,
            ]
            .into_iter()
            .enumerate()
            {
                let get = |k| i32::from(s.value(k));
                let color = avh_controls::picture_sample(
                    c,
                    get("black"),
                    get("picture_contrast"),
                    get("chroma"),
                    get("hue"),
                    get("temp"),
                );
                self.p.block(Area(x + i as i32 * 87, 78, 87, 36), 0, color);
            }
            y = 123;
        }
        let h = ((422 - y) / p.rows.len() as i32).min(88);
        for (i, r) in p.rows.iter().enumerate() {
            self.row(m, r, Area(x, y, 812 - x, h));
            if i + 1 < p.rows.len() && r.kind != Kind::Range {
                self.rule(y + h - 1)
            }
            y += h;
        }
        self.p.note(
            Area(116, 428, 696, 39),
            if full {
                "12 favorites saved. Unpin one to add another."
            } else if m.receiver_build && id == "info" {
                "Display processor build. Installed firmware unknown."
            } else if m.receiver_build && id == "atmos" {
                "Mixes decoded speaker channels. Requires a source decoder."
            } else {
                &p.note
            },
            15,
        )
    }
    pub fn menu(&mut self, m: &Panel) {
        let t = self.p.t;
        match m.menu.current() {
            None => {
                self.header("Settings", false);
                let mut links = groups()
                    .iter()
                    .enumerate()
                    .map(|(i, g)| {
                        (
                            g.title.as_str(),
                            g.summary.as_str(),
                            g.icon.as_str(),
                            View::Category(i),
                        )
                    })
                    .collect::<Vec<_>>();
                links.push((
                    "Favorites",
                    "Pinned settings pages",
                    "f09a",
                    View::Favorites,
                ));
                self.tiles(&links)
            }
            Some(View::Category(i)) => {
                let g = &groups()[i];
                self.header(&g.title, true);
                self.tiles(
                    &g.sections
                        .iter()
                        .map(|p| (p.title.as_str(), "", p.icon.as_str(), View::Leaf(&p.id)))
                        .collect::<Vec<_>>(),
                )
            }
            Some(View::Favorites) => {
                self.header("Favorites", true);
                if m.settings.favorites.is_empty() {
                    self.p.icon(Icon::Symbol('\u{f09a}'), 464, 201, 44, t.key);
                    self.p
                        .label(Area(126, 241, 676, 43), "No favorites yet", 23, t.text);
                    self.p.text(
                        Area(126, 290, 676, 36),
                        "Tap the star on a settings page to pin it here.",
                        17,
                        t.hint,
                        false,
                        true,
                    )
                } else {
                    self.tiles(
                        &m.settings
                            .favorites
                            .iter()
                            .filter_map(|k| page(k))
                            .map(|p| (p.title.as_str(), "", p.icon.as_str(), View::Leaf(&p.id)))
                            .collect::<Vec<_>>(),
                    )
                }
            }
            Some(View::Leaf(id)) => self.detail(m, id),
            Some(View::Choices(id)) => self.choices(m, id),
            Some(View::Reset(id)) => {
                self.header(&item(id).unwrap().label, true);
                let (title, detail, button) = match id {
                    "reset_picture" => (
                        "Clear this source?",
                        "Day and night overrides for this source will be removed.",
                        "Clear",
                    ),
                    "save_audio" => (
                        "Replace the saved sound profile?",
                        "Both working presets and the current speaker tuning will be saved.",
                        "Replace",
                    ),
                    "load_audio" => (
                        "Apply your saved sound?",
                        "Unsaved adjustments to both presets and speaker tuning will be lost.",
                        "Load",
                    ),
                    "reset_all" => (
                        "Reset local settings?",
                        "Both presets, saved sound, favorites and local adjustments will reset.",
                        "Reset",
                    ),
                    _ => (
                        "Reset local settings?",
                        "This group will return to its defaults. Saved sound will be kept.",
                        "Reset",
                    ),
                };
                self.p.label(Area(120, 164, 692, 44), title, 25, t.text);
                self.p
                    .text(Area(120, 216, 692, 46), detail, 17, t.hint, false, true);
                self.text_action(
                    Area(301, 286, 148, 62),
                    "Cancel",
                    Act::Menu(Command::Back),
                    false,
                );
                self.text_action(
                    Area(469, 286, 148, 62),
                    button,
                    Act::Menu(Command::Confirm(id)),
                    true,
                );
            }
            Some(View::Code(id)) => {
                self.header(&format!("{} language code", item(id).unwrap().label), true);
                let digits = &m.menu.digits;
                for i in 0..12 {
                    let r = Area(120 + 112 * (i % 3), 82 + 92 * (i / 3), 104, 80);
                    let (name, cmd, live) = match i {
                        9 => ("Erase".into(), Command::Erase, !digits.is_empty()),
                        10 => ("0".into(), Command::Digit(0), digits.len() < 4),
                        11 => ("Apply".into(), Command::AcceptCode(id), digits.len() == 4),
                        _ => (
                            (i + 1).to_string(),
                            Command::Digit((i + 1) as u8),
                            digits.len() < 4,
                        ),
                    };
                    self.p
                        .block(r, 18, if live && i == 11 { t.shade } else { t.rail });
                    self.p.label(
                        r,
                        &name,
                        if i == 9 || i == 11 { 18 } else { 24 },
                        if live { t.key } else { t.hint },
                    );
                    if live {
                        self.cmd(r, cmd);
                    }
                }
                self.p
                    .label(Area(470, 138, 330, 45), "Enter four digits", 19, t.hint);
                self.p.label(
                    Area(470, 196, 330, 64),
                    &format!("{digits:_<4}"),
                    40,
                    t.text,
                );
                self.p.note(
                    Area(530, 280, 270, 45),
                    &format!("Saved code   {:04}", m.settings.value(id)),
                    17,
                );
            }
            Some(View::Calibrate) => {
                let targets = m.menu.targets();
                if let Some(&(x, y)) = targets.get(m.menu.points.len()) {
                    self.header(
                        &format!(
                            "Touch target {} of {}",
                            m.menu.points.len() + 1,
                            targets.len()
                        ),
                        true,
                    );
                    self.p.icon(Icon::Symbol('\u{e3b4}'), x, y, 54, t.key);
                    self.cmd(Area(x - 48, y - 48, 96, 96), Command::Target);
                } else {
                    self.header("Touch calibration", true);
                    self.p.label(
                        Area(150, 178, 628, 48),
                        "Touch calibration saved",
                        23,
                        t.text,
                    );
                    self.text_action(
                        Area(375, 266, 178, 60),
                        "Done",
                        Act::Menu(Command::Back),
                        true,
                    );
                }
            }
        }
    }
}
