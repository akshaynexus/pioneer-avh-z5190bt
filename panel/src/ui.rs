mod player;
use crate::{
    draw::{tint, Area, Canvas, Theme},
    icons::Icon,
    media::{Now, Transport},
};
use alloc::{
    format,
    string::{String, ToString},
    sync::Arc,
    vec,
    vec::Vec,
};
use avh_controls::HZ;
use avh_state::{
    connection::{Mode, Status, Step},
    Settings,
};

const SOURCES: [&str; 6] = [
    "Apple CarPlay",
    "Android Auto",
    "Bluetooth",
    "FM radio",
    "USB",
    "AUX",
];
const BANDS: [&str; 13] = [
    "50", "80", "125", "200", "315", "500", "800", "1.25k", "2k", "3.15k", "5k", "8k", "12.5k",
];
const GROUPS: [(&str, usize, usize); 3] = [("Bass", 0, 3), ("Mids", 4, 8), ("Treble", 9, 12)];

#[derive(Default, Clone, Copy, Eq, PartialEq, Debug)]
pub enum Page {
    #[default]
    Home,
    Eq,
    Sub,
    Light,
    Phone(Mode),
    Player,
    Settings,
}
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum Knob {
    Equalize(usize, usize),
    Cutoff,
    Trim,
    Delay,
    Width,
    Light,
    Band,
}
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum Act {
    Menu(crate::menu::Command),
    Show(Page),
    Source(usize),
    Media(Transport),
    OpenSourceSetting(&'static str),
    Level(i16),
    Arrange,
    Detail(bool),
    Band(usize),
    /// A vertical sweep, relative to the gain at contact. The numeric
    /// argument to apply is a displacement in pixels, not an x coordinate.
    TuneBand(usize),
    Preset(usize),
    Flat,
    Undo,
    Adjust(Knob, i32),
    Sub,
    Phase,
    Reset,
    Center,
    Night(bool),
    Palette,
    Sunlight,
    Clock,
    Return,
    Slide(Knob),
    Max,
    Contrast,
    Allow(Mode, bool),
}
#[derive(Default, Clone)]
pub struct Panel {
    pub receiver_build: bool,
    /// Temporary, never serialized. The owner's measured values are
    /// independent of the requested backlight and palette.
    pub sunlight: bool,
    pub reported_light: Option<u8>,
    pub refresh_millihz: Option<u32>,
    pub now: Option<Now>,
    pub source_settings: bool,
    pub menu: crate::menu::Menu,
    pub settings: Settings,
    pub page: Page,
    pub connection: Option<Status>,
    pub fine: bool,
    pub band: usize,
    pub arranging: bool,
    pub headlights: Option<bool>,
    pub wallpaper: Option<Arc<[u8]>>,
    pub first: Option<usize>,
}
impl Panel {
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            ..Self::default()
        }
    }
    /// Input from the owner of the vehicle illumination signal. Remember
    /// the observed state even in manual mode, without overwriting a choice.
    pub fn sync_illumination(&mut self) -> bool {
        let Some(night) = self.headlights else {
            return false;
        };
        if self.settings.value("trigger") != 2 || self.settings.mixer.night() == night {
            return false;
        }
        self.settings.mixer.set_night(night);
        true
    }
    pub fn can_use_sunlight(&self) -> bool {
        self.receiver_build && !self.settings.mixer.night() && self.headlights != Some(true)
    }
    pub fn dark(&self) -> bool {
        !self.sunlight && self.settings.dark()
    }
    pub fn light_request(&self) -> u8 {
        if self.sunlight {
            100
        } else {
            self.settings.request()
        }
    }
    fn step(&self) -> u8 {
        if self.sunlight {
            48
        } else {
            self.settings.step()
        }
    }
    pub fn apply(&mut self, act: Act, x: i32) -> Option<(Mode, bool)> {
        use crate::menu::Command;
        use Act::*;
        if self.sunlight {
            match act {
                Adjust(Knob::Light, _) => {
                    self.settings.set_step(48);
                    self.sunlight = false;
                }
                Contrast | Menu(Command::Tap("contrast")) => {
                    self.settings.contrast = true;
                    self.sunlight = false;
                }
                Palette => {
                    self.sunlight = false;
                    self.settings.set("theme_mode", 0);
                    return None;
                }
                Night(_)
                | Max
                | Slide(Knob::Light)
                | Menu(
                    Command::Choose("theme_mode" | "trigger", _)
                    | Command::Confirm("reset_screen" | "reset_all" | "reset_picture")
                    | Command::Slide("picture_step")
                    | Command::Delta("picture_step", _),
                ) => self.sunlight = false,
                _ => (),
            }
        }
        let c = &mut self.settings.mixer;
        match act {
            Menu(cmd) => {
                self.menu_action(cmd, x);
                if self.source_settings && self.menu.current().is_none() {
                    self.source_settings = false;
                    let source = self.settings.mixer.active_source();
                    self.page = if source >= 2 && self.source_enabled(source) {
                        Page::Player
                    } else {
                        Page::Home
                    };
                }
            }
            OpenSourceSetting(id) => {
                self.source_settings = self.page == Page::Player;
                self.page = Page::Settings;
                self.menu = Default::default();
                self.menu_action(crate::menu::Command::Open(crate::menu::View::Leaf(id)), x);
            }
            Level(delta) => {
                let db = self.settings.value("monitor_db");
                self.settings.set("monitor_db", (db + delta).clamp(-60, 0));
            }
            Media(_) => (), // Only the board can confirm a playback change.
            Return => {
                self.page = Page::Settings;
                self.arranging = false;
                self.first = None;
            }
            Show(page) => {
                self.source_settings = false;
                self.menu = Default::default();
                self.page = page;
                self.arranging = false;
                self.first = None;
            }
            Source(i) if self.arranging => {
                if let Some(j) = self.first.take() {
                    c.swap_sources(i, j)
                } else {
                    self.first = Some(i)
                }
            }
            Source(i) => {
                let id = c.source_at(i) as usize;
                if self.receiver_build && !self.source_enabled(id as u8) {
                    return self.apply(Act::OpenSourceSetting("input"), x);
                }
                self.settings.mixer.choose_source(id);
                if id < 2 {
                    self.page = Page::Phone(if id == 0 { Mode::Apple } else { Mode::Android })
                } else if self.receiver_build {
                    self.page = Page::Player;
                }
            }
            Arrange => {
                self.arranging = !self.arranging;
                self.first = None
            }
            Detail(v) => self.fine = v,
            Band(i) => {
                self.band = i.min(12);
                self.fine = true;
            }
            TuneBand(i) => {
                self.band = i.min(12);
                self.fine = true;
                let travel = x.clamp(-96, 96);
                let delta = travel.signum() * ((travel.abs() + 4) / 8) * 2;
                let target = (i32::from(c.gain(self.band)) + delta).clamp(-12, 12);
                c.move_group(self.band, self.band, target);
            }
            Preset(i) => c.select_slot(i),
            Flat => c.flatten(),
            Undo => c.undo(),
            Adjust(k, inc) => match k {
                Knob::Equalize(a, b) => c.change(a, b, inc),
                Knob::Cutoff => c.set_cutoff(i32::from(c.cutoff()) + inc),
                Knob::Trim => c.set_trim(i32::from(c.trim()) + inc),
                Knob::Delay => c.set_delay(i32::from(c.delay()) + inc),
                Knob::Width => c.set_width(i32::from(c.width()) + 5 * inc),
                Knob::Light => self
                    .settings
                    .set_step(i32::from(self.settings.step()) + inc),
                Knob::Band => self.band = (self.band as i32 + inc).clamp(0, 12) as usize,
            },
            Sub => c.set_sub(i32::from(!c.sub())),
            Phase => c.set_reversed(i32::from(!c.reversed())),
            Reset => c.reset_bass(),
            Center => c.set_width(100),
            Night(v) => self.settings.manual_light(v),
            Clock => {
                self.page = Page::Settings;
                self.menu = Default::default();
                self.menu_action(
                    crate::menu::Command::Open(crate::menu::View::Leaf("date_time")),
                    x,
                );
            }
            Palette => {
                self.settings
                    .set("theme_mode", i16::from(self.settings.dark()));
            }
            Slide(k) => {
                let (start, end) = if k == Knob::Light {
                    (182, 746)
                } else {
                    (296, 640)
                };
                let value = |steps: i32| {
                    ((x - start).clamp(0, end - start) * steps + (end - start) / 2) / (end - start)
                };
                match k {
                    Knob::Equalize(a, b) => c.move_group(a, b, value(12) * 2 - 12),
                    Knob::Cutoff => c.set_cutoff(value(10)),
                    Knob::Trim => c.set_trim(value(34) - 24),
                    Knob::Delay => c.set_delay(value(140)),
                    Knob::Width => c.set_width(value(30) * 5),
                    Knob::Light => self.settings.set_step(1 + value(47)),
                    Knob::Band => (),
                }
            }
            Max => {
                self.settings.manual_light(false);
                self.settings.set_step(48);
            }
            Sunlight => self.sunlight = !self.sunlight && self.can_use_sunlight(),
            Contrast => self.settings.contrast = !self.settings.contrast,
            Allow(mode, admit) => return Some((mode, admit)),
        }
        None
    }
    pub fn render(&self) -> Frame {
        let t = Theme::new(self.dark(), self.sunlight || self.settings.contrast).accent(
            self.settings.value("accent"),
            self.page == Page::Home && self.settings.value("home_background") == 1,
        );
        let mut f = Frame {
            p: Canvas::new(t),
            hits: vec![],
        };
        let image = match self.page {
            Page::Home => self.settings.value("home_background") == 3,
            Page::Phone(_) | Page::Player => self.settings.value("av_background") == 3,
            _ => false,
        };
        if image && !t.contrast {
            if let Some(rgb) = &self.wallpaper {
                for (dest, src) in
                    f.p.pixels
                        .data_mut()
                        .as_chunks_mut::<4>()
                        .0
                        .iter_mut()
                        .zip(rgb.as_chunks::<3>().0)
                {
                    for i in 0..3 {
                        dest[i] =
                            ((u16::from(dest[i]) * 85 + u16::from(src[i]) * 15 + 50) / 100) as u8;
                    }
                }
            }
        }
        f.nav(self);
        match self.page {
            Page::Home => f.home(self),
            Page::Eq => f.eq(self),
            Page::Sub => f.sub(self),
            Page::Light => f.light(self),
            Page::Phone(mode) => f.phone(self, mode),
            Page::Player => f.player(self),
            Page::Settings => f.menu(self),
        }
        f
    }
    /// Moving the thumb previews the curve and label. Committing on release
    /// preserves a single undo action and avoids writing flash on every event.
    pub fn preview(&self, drag: Option<(Act, i32)>) -> Frame {
        let Some((a, x)) = drag else {
            return self.render();
        };
        if !a.is_slider() {
            return self.render();
        }
        let mut next = self.clone();
        if let (Act::Media(Transport::Seek), Some(now)) = (a, &mut next.now) {
            now.position_ms = now.position(x);
        } else {
            next.apply(a, x);
        }
        next.render()
    }
}

impl Act {
    pub fn is_slider(self) -> bool {
        matches!(
            self,
            Act::Slide(_)
                | Act::TuneBand(_)
                | Act::Media(Transport::Seek)
                | Act::Menu(crate::menu::Command::Slide(_))
        )
    }
}
fn signed(v: i8) -> String {
    if v == 0 {
        "0".into()
    } else {
        format!("{v:+}")
    }
}
fn db(v: i8) -> String {
    format!("{} dB", signed(v))
}

pub struct Frame {
    pub p: Canvas,
    pub hits: Vec<(Area, Act)>,
}
impl Frame {
    pub fn pick(&self, x: i32, y: i32) -> Option<Act> {
        self.hits
            .iter()
            .find(|(area, _)| area.has(x, y))
            .map(|(_, a)| *a)
    }
    pub fn center(&self, act: Act) -> Option<(i32, i32)> {
        self.hits
            .iter()
            .find(|(_, a)| *a == act)
            .map(|(r, _)| (r.cx(), r.cy()))
    }
    pub fn add(&mut self, r: Area, act: Act) {
        self.hits.push((r, act));
    }
    fn nav(&mut self, m: &Panel) {
        let t = self.p.t;
        self.p.block(Area(0, 0, 88, 480), 0, t.rail);
        for (i, (page, icon, name)) in [
            (Page::Home, Icon::Home, "Sources"),
            (Page::Eq, Icon::Eq, "Equalizer"),
            (Page::Sub, Icon::Sub, "Subwoofer"),
            (Page::Light, Icon::Display, "Display"),
            (Page::Settings, Icon::Symbol('\u{e8b8}'), "Settings"),
        ]
        .into_iter()
        .enumerate()
        {
            let returning =
                page == Page::Settings && m.page != Page::Settings && m.menu.current().is_some();
            let (icon, name) = if returning {
                (Icon::Back, "Back")
            } else {
                (icon, name)
            };
            let selected = page == m.page
                || page == Page::Home && matches!(m.page, Page::Phone(_) | Page::Player);
            let r = Area(0, 5 + 93 * i as i32, 88, 92);
            if selected {
                self.p.block(Area(13, r.cy() - 28, 62, 36), 18, t.shade)
            }
            self.p.icon(
                icon,
                44,
                r.cy() - 10,
                26,
                if selected { t.on_shade } else { t.hint },
            );
            self.p.label(
                Area(2, r.cy() + 10, 84, 22),
                name,
                14,
                if selected { t.text } else { t.hint },
            );
            self.add(
                r,
                if returning {
                    Act::Return
                } else {
                    Act::Show(page)
                },
            );
        }
    }
    fn title(&mut self, name: &str) {
        self.p
            .text(Area(116, 8, 300, 68), name, 30, self.p.t.text, false, false)
    }
    pub fn rule(&mut self, y: i32) {
        self.p.block(Area(116, y, 696, 1), 0, self.p.t.edge)
    }
    pub fn text_action(&mut self, r: Area, name: &str, act: Act, selected: bool) {
        let t = self.p.t;
        if selected {
            self.p.block(Area(r.0, r.cy() - 22, r.2, 44), 22, t.shade)
        }
        self.p
            .label(r, name, 17, if selected { t.on_shade } else { t.key });
        self.add(r, act);
    }
    fn home(&mut self, m: &Panel) {
        let c = &m.settings.mixer;
        let t = self.p.t;
        self.title(match (m.arranging, m.first) {
            (false, _) => "Audio sources",
            (true, None) => "Move a source",
            (true, Some(_)) => "Swap with…",
        });
        let style = m.settings.value("clock");
        if style != 0 {
            let stamp = m.settings.clock();
            let date = stamp.date(m.settings.value("date_order"));
            let dial = m.settings.value("clock_style") == 1;
            let (start, width) = if dial { (512, 105) } else { (475, 134) };
            self.p.label(
                Area(start, if date.is_empty() { 14 } else { 3 }, width, 56),
                &stamp.time(style),
                17,
                t.text,
            );
            if !date.is_empty() {
                self.p.label(Area(start, 43, width, 25), &date, 14, t.hint);
            }
            if dial {
                self.p.dot(492, 42, 17., t.shade);
                let [_, _, _, h, min] = stamp.0;
                for (turns, len) in [
                    (f32::from(h % 12 * 60 + min) / 720., 9.),
                    (f32::from(min) / 60., 14.),
                ] {
                    let a = turns * core::f32::consts::TAU;
                    self.p.guide_line(
                        &[
                            (492, 42),
                            (
                                492 + libm::roundf(libm::sinf(a) * len) as i32,
                                42 - libm::roundf(libm::cosf(a) * len) as i32,
                            ),
                        ],
                        2.,
                        t.on_shade,
                    );
                }
                self.p.dot(492, 42, 2., t.on_shade);
            }
            self.add(Area(470, 10, 150, 64), Act::Clock);
        }
        self.p.icon(
            if t.night { Icon::Day } else { Icon::Night },
            662,
            42,
            25,
            t.key,
        );
        self.add(Area(626, 10, 72, 64), Act::Palette);
        let (icon, label) = if m.arranging {
            (Icon::Check, "Done")
        } else {
            (Icon::Edit, "Edit")
        };
        self.p.icon(icon, 737, 42, 24, t.key);
        self.p.label(Area(751, 14, 61, 56), label, 17, t.key);
        self.add(Area(704, 10, 108, 64), Act::Arrange);
        for i in 0..6 {
            let id = c.source_at(i) as u8;
            let r = Area(
                106 + 240 * (i % 3) as i32,
                84 + 190 * (i / 3) as i32,
                236,
                186,
            );
            let selected = if m.arranging {
                Some(i) == m.first
            } else {
                id == c.active_source() && (!m.receiver_build || m.source_enabled(id))
            };
            let accent = [0x137333, 0x1556be, 0x00758e, 0xaf450b, 0x7050a9, 0x555e6e][id as usize];
            let (ink, well) = match (t.contrast, t.night) {
                (true, _) => (t.text, t.rail),
                (false, true) => (tint(accent, 0xffffff, 30), tint(accent, t.canvas, 50)),
                _ => (accent, tint(accent, t.canvas, 14)),
            };
            if m.arranging {
                self.p.block(r, 26, if selected { t.shade } else { t.rail })
            }
            let (x, y) = (r.cx(), r.cy() - 18);
            self.p.dot(x, y, 40., well);
            self.p.icon(Icon::Source(id), x, y, 44, ink);
            if selected {
                self.p.dot(x + 28, y + 28, 15., t.canvas);
                self.p.dot(x + 28, y + 28, 12., t.key);
                self.p.icon(Icon::Check, x + 28, y + 28, 18, t.on_key)
            }
            self.p.label(
                Area(r.0, y + 49, r.2, 36),
                if m.receiver_build && id == 3 && m.settings.value("radio_band") == 3 {
                    "AM radio"
                } else {
                    SOURCES[id as usize]
                },
                20,
                if m.receiver_build && !m.source_enabled(id) {
                    t.hint
                } else if selected {
                    t.key
                } else {
                    t.text
                },
            );
            if m.receiver_build && !m.source_enabled(id) {
                self.p
                    .label(Area(r.0, y + 84, r.2, 24), "Off · Set up", 15, t.key);
            }
            self.add(r, Act::Source(i));
        }
    }
    fn presets(&mut self, m: &Panel, eq: bool) {
        let c = &m.settings.mixer;
        let t = self.p.t;
        let x = if eq { 538 } else { 604 };
        self.p.note(Area(x - 56, 14, 54, 56), "Preset", 15);
        self.p.block(Area(x - 4, 17, 120, 50), 25, t.rail);
        for i in 0..2 {
            let r = Area(x + 56 * i as i32, 14, 56, 56);
            let active = c.slot() == i;
            if active {
                self.p.block(Area(r.0 + 2, 21, 52, 42), 21, t.shade)
            }
            self.p.label(
                r,
                ["A", "B"][i],
                17,
                if active { t.on_shade } else { t.hint },
            );
            self.add(r, Act::Preset(i));
        }
        if eq {
            self.text_action(Area(660, 14, 56, 56), "Flat", Act::Flat, false)
        }
        let ink = if c.undo_ready() {
            t.key
        } else {
            tint(t.key, t.canvas, 42)
        };
        self.p.icon(Icon::Undo, 743, 42, 24, ink);
        self.p.label(Area(756, 14, 56, 56), "Undo", 16, ink);
        if c.undo_ready() {
            self.add(Area(724, 14, 88, 56), Act::Undo)
        }
    }
    fn slider(&mut self, k: Knob, y: i32, position: i32, steps: i32, enabled: bool) {
        let t = self.p.t;
        let (left, right) = if k == Knob::Light {
            (182, 746)
        } else {
            (296, 640)
        };
        let marker = left + ((right - left) * position + steps / 2) / steps;
        let ink = if enabled {
            t.key
        } else {
            tint(t.key, t.canvas, 36)
        };
        self.p
            .block(Area(left, y - 6, right - left, 12), 6, t.track);
        self.p.block(Area(left, y - 6, marker - left, 12), 6, ink);
        self.p.block(Area(marker - 7, y - 20, 14, 40), 6, t.canvas);
        self.p.block(Area(marker - 3, y - 18, 6, 36), 3, ink);
        if enabled {
            self.add(Area(left - 6, y - 28, right - left + 12, 56), Act::Slide(k))
        }
        for (x, delta, icon) in [(left - 36, -1, Icon::Minus), (right + 36, 1, Icon::Plus)] {
            let live = enabled
                && if delta < 0 {
                    position > 0
                } else {
                    position < steps
                };
            self.p.icon(
                icon,
                x,
                y,
                26,
                if live { ink } else { tint(t.key, t.canvas, 34) },
            );
            if live {
                self.add(Area(x - 28, y - 28, 56, 56), Act::Adjust(k, delta))
            }
        }
    }
    fn adjust(&mut self, y: i32, k: Knob, label: &str, m: &Panel) {
        let t = self.p.t;
        let c = &m.settings.mixer;
        let (readout, position, steps) = match k {
            Knob::Equalize(a, b) => {
                let v = c.group(a, b);
                (db(v as i8), (v + 12) / 2, 12)
            }
            Knob::Cutoff => (
                format!("{} Hz", c.frequency() as f32 / 10.),
                i32::from(c.cutoff()),
                10,
            ),
            Knob::Trim => (db(c.trim()), i32::from(c.trim()) + 24, 34),
            Knob::Delay => (
                format!("{:.2} ms", c.delay() as f32 * 25. / 343.),
                i32::from(c.delay()),
                140,
            ),
            Knob::Width => (format!("{}%", c.width()), i32::from(c.width()) / 5, 30),
            _ => return,
        };
        let enabled = matches!(k, Knob::Equalize(..) | Knob::Width) || c.sub();
        self.p.text(
            Area(116, y - 24, 116, 48),
            label,
            19,
            if enabled { t.text } else { t.hint },
            false,
            false,
        );
        self.slider(k, y, position, steps, enabled);
        self.p.label(
            Area(714, y - 24, 110, 48),
            &readout,
            18,
            if enabled { t.key } else { t.hint },
        );
    }
    fn eq(&mut self, m: &Panel) {
        let c = &m.settings.mixer;
        let t = self.p.t;
        self.title("Equalizer");
        if m.receiver_build {
            let hint = if m.fine {
                format!("{} Hz    {}", HZ[m.band], db(c.gain(m.band)))
            } else {
                "Drag a band to tune".into()
            };
            self.p.note(Area(273, 13, 202, 56), &hint, 16);
        }
        self.presets(m, true);
        let mut pts = [(0, 0); 13];
        for (i, pt) in pts.iter_mut().enumerate() {
            let r = Area(100 + 56 * i as i32, 78, 56, 156);
            let selected = m.fine && i == m.band;
            if selected {
                self.p.block(r, 14, tint(t.key, t.canvas, 8))
            }
            self.p.text(
                Area(r.0, 201, r.2, 31),
                BANDS[i],
                15,
                if selected { t.key } else { t.hint },
                selected,
                true,
            );
            *pt = (r.cx(), 141 - (i32::from(c.gain(i)) * 27 / 7));
            self.add(r, Act::Band(i));
        }
        for y in [95, 141, 187] {
            self.p.block(Area(128, y, 672, 1), 0, t.edge)
        }
        self.p.response(&pts);
        for (i, &(x, y)) in pts.iter().enumerate() {
            let selected = m.fine && m.band == i;
            if selected {
                self.p.dot(x, y, 14., tint(t.key, t.canvas, 25))
            }
            self.p.dot(x, y, if selected { 7. } else { 5. }, t.key);
        }
        if m.fine {
            for (x, d, i) in [(292, -1, Icon::Previous), (636, 1, Icon::Next)] {
                let enabled = if d < 0 { m.band > 0 } else { m.band < 12 };
                self.p
                    .icon(i, x, 279, 32, if enabled { t.key } else { t.edge });
                if enabled {
                    self.add(Area(x - 36, 249, 72, 60), Act::Adjust(Knob::Band, d))
                }
            }
            self.p.text(
                Area(335, 246, 258, 66),
                &format!("{} Hz", HZ[m.band]),
                24,
                t.text,
                false,
                true,
            );
            self.adjust(361, Knob::Equalize(m.band, m.band), "Gain", m);
        } else {
            for (i, (name, a, b)) in GROUPS.into_iter().enumerate() {
                self.adjust(264 + 62 * i as i32, Knob::Equalize(a, b), name, m);
            }
        }
        let (icon, label) = if m.fine {
            (Icon::Quick, "Quick controls")
        } else {
            (Icon::Bands, "Adjust 13 bands")
        };
        self.p.icon(icon, 395, 447, 22, t.key);
        self.p.label(Area(410, 419, 146, 56), label, 17, t.key);
        self.add(Area(364, 419, 200, 56), Act::Detail(!m.fine));
    }
    pub fn switch(&mut self, x: i32, y: i32, on: bool) {
        let t = self.p.t;
        self.p.block(
            Area(x - 26, y - 16, 52, 32),
            16,
            if on { t.key } else { t.hint },
        );
        if on {
            self.p.dot(x + 10, y, 12., t.on_key)
        } else {
            self.p.block(Area(x - 24, y - 14, 48, 28), 14, t.rail);
            self.p.dot(x - 10, y, 8., t.hint);
        }
    }
    fn sub(&mut self, m: &Panel) {
        let t = self.p.t;
        let c = &m.settings.mixer;
        self.title("Subwoofer");
        self.switch(297, 42, c.sub());
        self.add(Area(108, 10, 228, 64), Act::Sub);
        self.presets(m, false);
        self.rule(84);
        for (i, (k, label)) in [
            (Knob::Cutoff, "Crossover"),
            (Knob::Trim, "Level"),
            (Knob::Delay, "Delay"),
            (Knob::Width, "Width"),
        ]
        .into_iter()
        .enumerate()
        {
            self.adjust(124 + 76 * i as i32, k, label, m)
        }
        self.rule(392);
        if c.sub() {
            self.text_action(
                Area(116, 401, 136, 62),
                if c.reversed() {
                    "Phase 180°"
                } else {
                    "Phase 0°"
                },
                Act::Phase,
                c.reversed(),
            )
        } else {
            self.p.label(Area(116, 401, 136, 62), "Phase", 17, t.hint)
        }
        self.text_action(
            Area(343, 401, 228, 62),
            "Reset stereo width",
            Act::Center,
            false,
        );
        self.p.icon(Icon::Reset, 725, 432, 24, t.key);
        self.p.label(Area(738, 401, 74, 62), "Reset", 17, t.key);
        self.add(Area(680, 401, 132, 62), Act::Reset);
    }
    fn light(&mut self, m: &Panel) {
        let t = self.p.t;
        let c = &m.settings.mixer;
        self.title("Display");
        if m.can_use_sunlight() {
            self.text_action(
                Area(324, 10, 206, 64),
                if m.sunlight {
                    "Exit sunlight"
                } else {
                    "Sunlight"
                },
                Act::Sunlight,
                m.sunlight,
            );
        }
        if let Some(actual) = m.reported_light {
            self.p
                .note(Area(386, 134, 240, 32), "Reported backlight", 16);
            self.p.left(
                Area(386, 163, 240, 32),
                &format!("{actual} / 100"),
                20,
                t.text,
            );
        }
        self.p.block(Area(556, 15, 256, 54), 27, t.rail);
        for (x, mode, icon, name) in [
            (560, false, Icon::Day, "Day"),
            (684, true, Icon::Night, "Night"),
        ] {
            let selected = c.night() == mode;
            if selected {
                self.p.block(Area(x, 19, 124, 46), 23, t.shade)
            }
            let ink = if selected { t.on_shade } else { t.hint };
            self.p.icon(icon, x + 35, 42, 24, ink);
            self.p.label(Area(x + 49, 10, 64, 64), name, 17, ink);
            self.add(Area(x, 10, 124, 64), Act::Night(mode))
        }
        self.rule(84);
        self.p.note(Area(116, 114, 292, 32), "Brightness", 16);
        self.p.text(
            Area(116, 140, 84, 66),
            &m.step().to_string(),
            52,
            t.text,
            false,
            false,
        );
        self.p.note(
            Area(if m.step() > 9 { 180 } else { 151 }, 158, 90, 46),
            "/ 48",
            23,
        );
        self.p
            .note(Area(660, 134, 152, 32), "Backlight request", 16);
        self.p.left(
            Area(660, 163, 152, 32),
            &format!("{} / 100", m.light_request()),
            20,
            t.key,
        );
        self.slider(Knob::Light, 247, i32::from(m.step()) - 1, 47, true);
        self.rule(294);
        self.rule(382);
        self.p.icon(Icon::Contrast, 132, 338, 25, t.hint);
        self.p.text(
            Area(164, 306, 425, 64),
            "High contrast",
            20,
            t.text,
            false,
            false,
        );
        self.switch(782, 338, m.sunlight || m.settings.contrast);
        self.add(Area(116, 296, 696, 84), Act::Contrast);
        self.p.icon(Icon::Day, 132, 426, 25, t.hint);
        self.p.text(
            Area(164, 394, 425, 64),
            if m.sunlight {
                "Temporary daylight mode"
            } else {
                "Daylight"
            },
            20,
            t.text,
            false,
            false,
        );
        self.p.block(Area(634, 401, 178, 50), 25, t.key);
        self.p
            .label(Area(634, 392, 178, 68), "Set maximum", 17, t.on_key);
        self.add(Area(628, 392, 184, 68), Act::Max);
    }
    fn phone(&mut self, m: &Panel, mode: Mode) {
        let t = self.p.t;
        self.p.icon(Icon::Back, 135, 42, 26, t.key);
        self.add(
            Area(104, 10, 64, 64),
            if m.menu.current().is_some() {
                Act::Return
            } else {
                Act::Show(Page::Home)
            },
        );
        let name = if mode == Mode::Apple {
            "Apple CarPlay"
        } else {
            "Android Auto"
        };
        self.p
            .text(Area(178, 10, 576, 64), name, 30, t.text, false, false);
        let (status, caption) = match m.connection {
            None => (
                "Wireless receiver offline",
                "The receiver service is unavailable.",
            ),
            Some(s) if !s.configured(mode) => (
                "Wireless service unavailable",
                "This source needs a configured receiver.",
            ),
            Some(s) if s.active == Some(mode) => match s.step {
                Step::Bluetooth => ("Bluetooth authorized", "Preparing the receiver network."),
                Step::AccessPoint => ("Wi-Fi ready", "Waiting for your phone to join."),
                Step::Transport => ("Phone link open", "Waiting for projection from your phone."),
                Step::Failed => ("Connection ended", "Check your phone before retrying."),
                _ => ("Ready for a phone", "Pair in Bluetooth settings."),
            },
            Some(s) if !s.allowed(mode) => (
                "New connections paused",
                "Allow incoming connections to use this source.",
            ),
            Some(s) if s.active.is_some() && s.step != Step::Failed => (
                "Another source is in use",
                "End the current session before connecting.",
            ),
            Some(_) => ("Ready for a phone", "Pair in Bluetooth settings."),
        };
        let service = m.connection.filter(|s| s.configured(mode));
        self.p.icon(
            if service.is_some() {
                Icon::Wireless
            } else {
                Icon::Offline
            },
            464,
            167,
            56,
            t.hint,
        );
        self.p
            .text(Area(130, 211, 668, 44), status, 24, t.text, false, true);
        self.p
            .text(Area(130, 260, 668, 48), caption, 18, t.hint, false, true);
        if let Some(s) = service {
            self.rule(376);
            self.p
                .left(Area(116, 390, 324, 64), "New connections", 19, t.text);
            self.text_action(
                Area(548, 390, 124, 64),
                "Allow",
                Act::Allow(mode, true),
                s.allowed(mode),
            );
            self.text_action(
                Area(680, 390, 124, 64),
                "Pause",
                Act::Allow(mode, false),
                !s.allowed(mode),
            )
        } else {
            self.text_action(
                Area(304, 386, 150, 68),
                "Equalizer",
                Act::Show(Page::Eq),
                true,
            );
            self.text_action(
                Area(474, 386, 150, 68),
                "Display",
                Act::Show(Page::Light),
                true,
            )
        }
    }
}
