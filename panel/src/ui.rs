mod daylight;
mod player;
use crate::{
    draw::{tint, Area, Canvas, Dirty, Theme},
    icons::Icon,
    media::{Now, Transport},
};
use alloc::{
    collections::VecDeque,
    format,
    string::{String, ToString},
    sync::Arc,
    vec::Vec,
};
use avh_controls::HZ;
use avh_state::{
    connection::{Mode, Status, Step},
    Settings,
};
pub use daylight::DayTone;
pub(crate) use player::map_seek_x;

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
/// Where the volume overlay replaces the page title.
pub(crate) const HUD: Area = Area(102, 0, 522, 66);
const EQ_MODE: Area = Area(314, 420, 300, 60);
const EQ_GAIN: Area = Area(110, 325, 700, 72);
const EQ_HINT: Area = Area(273, 13, 190, 56);

// A band affects only its two adjacent curve segments. Include both neighboring
// lanes so the handles can be repainted whole, including antialiased edges.
/// The overlay takes the place of every control that it touches.
pub(crate) fn below_hud(r: &Area) -> bool {
    r.1 >= HUD.3 || r.0 >= HUD.0 + HUD.2 || r.0 + r.2 <= HUD.0
}

fn eq_columns(x: i32, step: i32, drag: Option<usize>) -> core::ops::Range<i32> {
    let Some(i) = drag else { return 0..840 };
    x + step * i.saturating_sub(1) as i32..x + step * (i + 2).min(13) as i32
}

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

// The symbols have different internal margins. Match their visible heights
// at the pre-rasterized sizes, leaving all labels on the same baseline.
const RAIL: [(Page, Icon, i32, &str); 5] = [
    (Page::Home, Icon::Home, 32, "Sources"),
    (Page::Eq, Icon::Eq, 32, "EQ"),
    (Page::Sub, Icon::Sub, 28, "Sub"),
    (Page::Light, Icon::Display, 28, "Display"),
    (Page::Settings, Icon::Symbol('\u{e8b8}'), 28, "Settings"),
];

impl Page {
    pub(crate) fn rail_slot(self) -> u8 {
        // Player and projection pages belong to Sources.
        RAIL.iter().position(|item| item.0 == self).unwrap_or(0) as u8
    }
}

impl Panel {
    fn rail_action(&self, page: Page) -> Act {
        if page == Page::Settings && self.page != Page::Settings && self.menu.current().is_some() {
            Act::Return
        } else {
            Act::Show(page)
        }
    }
}

#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum Knob {
    Equalize(usize, usize),
    Cutoff,
    Trim,
    Delay,
    Width,
    Light,
    DayTone(DayTone),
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
    ExpandEq(bool),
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
    LightStep(u8),
    DayColors(bool),
    ResetDayColors,
    MasterVol(i8),
    PhoneVolume(i8, u32),
    GuidanceStep(i8, u32),
    GuidanceMute(u8, u32),
    MasterMute(u8),
    OpenPioneerSource,
    OpenCamera,
    DisplayOff,
    BtSelectDevice(u8),
    BtConnect(u8),
    BtDisconnect(u8),
    BtDelete(u8),
    BtClearMem,
    BtAnswer(u32),
    BtHangUp(u32),
    BtPair(u32, bool),
    BtPinDigit(u8),
    BtPinErase,
    BtPinNext,
    BtPinSet,
    DialDigit(u8),
    DialErase,
    DialClear,
    DialReview,
    DialEdit,
    DialSend,
    SmartphoneMode(u8),
    BrowseMedia(bool),
    FolderStep(i8),
    DiscOpen,
    MediaList,
    FileBack,
    FilePage(i8, u32),
    FilePlay(u8, u32),
    FileUp(u32),
    AutoEqToggle,
    AutoEqMeasure,
    SourceOff(u8),
    AvOpen,
    /// Leave Material for Pioneer's picture of the composite input.
    AvVideo,
    LogScroll(i16),
    Palette,
    Sunlight,
    Clock,
    Pioneer,
    Return,
    Slide(Knob),
    Max,
    Contrast,
    Allow(Mode, bool),
}
#[derive(Default, Clone)]
pub struct Panel {
    pub receiver_build: bool,
    /// A stock window manager is available as a live return destination.
    pub factory_home: bool,
    /// The optional Linux store confirmed that Material preferences survive a
    /// restart. Never assumed: stock Linux leaves this false.
    pub prefs_kept: bool,
    /// Receiver passed placeholder minute 0 instead of a valid board RTC time.
    pub time_unset: bool,
    /// Temporary, never serialized. The owner's measured values are
    /// independent of the requested backlight and palette.
    pub sunlight: bool,
    pub day_colors_open: bool,
    pub reported_light: Option<u8>,
    pub thermal_limit: Option<u8>,
    pub refresh_millihz: Option<u32>,
    pub now: Option<Now>,
    /// Current Bluetooth album. Cleared with the playback session.
    pub bt_album: String,
    pub cover: Option<crate::artwork::Cover>,
    pub source_settings: Option<Page>,
    pub menu: crate::menu::Menu,
    pub settings: Settings,
    pub page: Page,
    pub connection: Option<Status>,
    pub wireless: avh_state::wireless::Report,
    pub fine: bool,
    pub expanded_eq: bool,
    pub band: usize,
    /// Transient native EQ band held on DOWN before release/commit (never serialized).
    pub held_band: Option<usize>,
    /// Transient Material 3 pressed control hit area on DOWN (never serialized).
    pub pressed_area: Option<Area>,
    /// Transient Material 3 animation state (never serialized).
    pub motion: crate::motion::Motion,
    /// Session-only live stock stage availability bitflags (never serialized; 0 = unseeded).
    pub native_stage: u8,
    /// A supported sub slope was read or explicitly selected during this grant.
    pub native_slope_known: bool,
    /// The in-memory sound copy contains a meaningful slope, not a placeholder.
    pub native_saved_slope_known: bool,
    /// Session-only stock tone masks. Bits 0..3 are boost, loudness, leveler and retriever.
    pub native_tone_valid: u8,
    pub native_tone_editable: u8,
    /// Live Pioneer master volume (0..=40), mute state, and HUD visibility.
    pub master_vol: Option<u8>,
    pub mute_mode: u8,
    pub vol_hud_active: bool,
    pub last_volume_key: Option<u8>,
    /// Waiting for fresh call telemetry after a deliberate tap.
    pub call_pending: bool,
    pub pair_pending: bool,
    /// Live 512-byte hardware telemetry snapshot from Pioneer 8.11 controller.
    pub telemetry: Option<crate::bridge::NativeTelemetry>,
    /// Session-only smartphone setup mirror (2=iPhone, 3=Android, 4=Other, 0=Unknown).
    pub smartphone_mode: u8,
    /// Session-only Auto EQ enable mirror (1=Off, 2=On, 0=Unknown).
    pub autoeq_en: u8,
    /// The last program type search, until its outcome is seen.
    pub pty_search: Option<crate::menu::PtySearch>,
    /// True when the user explicitly opened Disc Now Playing in Player view.
    pub disc_view: bool,
    /// A live player subview. Never restore it across receiver sessions.
    pub media_browser: bool,
    pub files: Option<Arc<crate::bridge::MediaPage>>,
    /// Ring-buffer debug log (up to 32 timestamped lines) + viewer scroll offset.
    pub debug_log: VecDeque<String>,
    pub log_scroll: usize,
    pub export_requested: bool,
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
    /// Stock Linux and an unconfirmed store can only promise the current session.
    pub fn session_only(&self) -> bool {
        self.factory_home && !self.prefs_kept
    }
    /// Rear/Subwoofer output switch is safe ONLY in Standard mode with Source OFF and ext_mode == 0.
    pub(crate) fn rear_output_allowed(&self) -> bool {
        if !self.factory_home {
            return self.settings.value("speaker_mode") == 0;
        }
        self.telemetry
            .as_ref()
            .is_some_and(|t| t.speaker_mode == 1 && t.front_source == 1 && t.ext_mode == 0)
    }
    pub(crate) fn update_source(&self) -> Result<u8, &'static str> {
        let Some(t) = self.telemetry.as_ref().filter(|_| self.factory_home) else {
            return Err("Waiting for receiver");
        };
        if t.top_window != 43 || t.vol_osd_active != 0 || t.cam_mode != 0 {
            Err("Receiver busy")
        } else if t.front_source == 7
            || t.bt_hfp_state >= 2
            || t.proj_audio_focus & crate::bridge::AVH_PROJ_AA_CALL != 0
        {
            Err("Call in progress")
        } else if t.parking_brake != 2 {
            Err("Apply parking brake")
        } else if t.ext_mode != 0 || !matches!(t.carplay_raw, 0 | 3) || t.aap_connected != 0 {
            Err("Disconnect phone")
        } else if !(1..=34).contains(&t.front_source) {
            Err("Waiting for source")
        } else {
            Ok(t.front_source)
        }
    }
    pub(crate) fn update_blocked(&self) -> Option<&'static str> {
        match self.update_source() {
            Err(reason) => Some(reason),
            Ok(1) => None,
            Ok(_) => Some("Turn Source OFF"),
        }
    }
    pub(crate) fn autoeq_is_on(&self) -> bool {
        if self.autoeq_en == 2 {
            true
        } else if self.autoeq_en == 1 {
            false
        } else {
            self.telemetry.as_ref().is_some_and(|t| t.autoeq_en == 2)
        }
    }
    pub(crate) fn autoeq_toggle_allowed(&self) -> bool {
        self.factory_home
            && self.telemetry.as_ref().is_some_and(|t| {
                t.autoeq_idle()
                    && (t.autoeq_en == 2 || (t.autoeq_en == 1 && t.autoeq_measured == 2))
            })
    }
    pub(crate) fn autoeq_load_allowed(&self) -> bool {
        self.factory_home
            && self
                .telemetry
                .as_ref()
                .is_some_and(|t| t.autoeq_idle() && t.autoeq_measured == 2)
    }
    pub(crate) fn autoeq_setup_blocked(&self) -> Option<&'static str> {
        match &self.telemetry {
            None => Some("Parked + Pioneer mic"),
            Some(t) if matches!(t.autoeq_status, 2..=4) => Some("Measurement active"),
            Some(t) if !t.autoeq_idle() => Some("Waiting for DSP"),
            Some(t) if t.parking_brake != 2 => Some("Apply parking brake"),
            Some(t) if t.ext_mode != 0 => Some("Exit external mode"),
            Some(t) if t.front_source != 1 => Some("Turn Source OFF"),
            Some(t) if t.autoeq_mic != 2 => Some("Connect Pioneer mic"),
            Some(_) => None,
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
                | LightStep(_)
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
        if matches!(act, Show(_) | Source(_) | OpenSourceSetting(_) | Return) {
            self.media_browser = false;
            self.files = None;
            self.day_colors_open = false;
        }
        let c = &mut self.settings.mixer;
        match act {
            Menu(cmd) => {
                self.menu_action(cmd, x);
                if self.menu.current().is_none() {
                    if let Some(origin) = self.source_settings.take() {
                        let source = self.settings.mixer.active_source();
                        self.page = match origin {
                            Page::Player if source < 2 || !self.source_enabled(source) => {
                                Page::Home
                            }
                            other => other,
                        };
                    }
                }
            }
            OpenSourceSetting(id) => {
                self.pressed_area = None;
                self.source_settings =
                    matches!(self.page, Page::Player | Page::Phone(_)).then_some(self.page);
                self.page = Page::Settings;
                self.menu = Default::default();
                let view = match id {
                    "bt_scan" if self.factory_home => crate::menu::View::PairPhone,
                    _ => crate::menu::View::Leaf(id),
                };
                self.menu_action(crate::menu::Command::Open(view), x);
            }
            Level(delta) => {
                let db = self.settings.value("monitor_db");
                self.settings.set("monitor_db", (db + delta).clamp(-60, 0));
            }
            BrowseMedia(open) => {
                self.media_browser = open && self.can_browse_media();
                self.files = None;
            }
            Media(_) => (), // Only the board can confirm a playback change.
            Return => {
                self.pressed_area = None;
                self.page = Page::Settings;
                self.arranging = false;
                self.first = None;
            }
            Show(page) => {
                self.expanded_eq = false;
                self.pressed_area = None;
                self.source_settings = None;
                self.disc_view = false;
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
                self.pressed_area = None;
                self.disc_view = false;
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
            Detail(v) => {
                self.expanded_eq = false;
                self.fine = v;
            }
            ExpandEq(v) => self.expanded_eq = v && self.page == Page::Eq,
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
                Knob::DayTone(tone) => tone.adjust(&mut self.settings.day_colors, inc),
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
            DayColors(open) => self.day_colors_open = open && self.page == Page::Light,
            ResetDayColors => self.settings.day_colors = Default::default(),
            LightStep(step) => {
                self.settings.set_step(i32::from(step));
            }
            MasterVol(_)
            | MasterMute(_)
            | PhoneVolume(_, _)
            | GuidanceStep(_, _)
            | GuidanceMute(_, _)
            | OpenPioneerSource
            | OpenCamera
            | DisplayOff
            | BtSelectDevice(_)
            | BtConnect(_)
            | BtDisconnect(_)
            | BtDelete(_)
            | BtClearMem
            | BtAnswer(_)
            | BtHangUp(_)
            | BtPair(_, _)
            | BtPinDigit(_)
            | BtPinErase
            | BtPinNext
            | BtPinSet
            | DialDigit(_)
            | DialErase
            | DialClear
            | DialReview
            | DialEdit
            | DialSend
            | SmartphoneMode(_)
            | FolderStep(_)
            | DiscOpen
            | MediaList
            | FileBack
            | FilePage(_, _)
            | FilePlay(_, _)
            | FileUp(_)
            | AutoEqToggle
            | AutoEqMeasure
            | AvOpen
            | AvVideo
            | SourceOff(_) => return None,
            LogScroll(delta) => {
                let max_off = self.debug_log.len().saturating_sub(1);
                let next = (self.log_scroll as i32 + i32::from(delta)).clamp(0, max_off as i32);
                self.log_scroll = next as usize;
            }
            Pioneer => return None, // The owner consumes this request.
            Clock => {
                self.pressed_area = None;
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
                    Knob::DayTone(tone) => {
                        tone.slide(&mut self.settings.day_colors, value(tone.steps()))
                    }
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
    pub fn wireless_report(&self) -> avh_state::wireless::Report {
        self.telemetry
            .as_ref()
            .map_or(self.wireless, |t| t.wireless())
    }
    pub fn current_cover(&self) -> Option<&crate::artwork::Cover> {
        let now = self.now.as_ref()?;
        self.cover.as_ref().filter(|cover| {
            !self.disc_view
                && now.source == u32::from(self.settings.mixer.active_source())
                && cover.matches(now)
        })
    }
    pub fn render(&self) -> Frame {
        self.render_into(None)
    }
    pub fn render_into(&self, existing: Option<tiny_skia::Pixmap>) -> Frame {
        self.render_rows(existing, 480)
    }
    /// Repaint only the rows above `bottom` of an existing frame. The result
    /// has every hit area of the page.
    pub(crate) fn render_rows(&self, existing: Option<tiny_skia::Pixmap>, bottom: i32) -> Frame {
        let t = Theme::new(self.dark(), self.sunlight || self.settings.contrast).accent(
            self.settings.value("accent"),
            self.page == Page::Home && self.settings.value("home_background") == 1,
        );
        let t = self.current_cover().map_or(t, |cover| cover.theme(t));
        let t = daylight::palette(t, &self.settings);
        let mut f = Frame {
            p: Canvas::strip(existing, t, bottom),
            #[cfg(not(target_os = "none"))]
            eq_pixels: None,
            native: self.factory_home,
            expanded_eq: self.page == Page::Eq && self.expanded_eq,
            hits: Vec::with_capacity(64),
            switches: Vec::new(),
            motion: self.motion,
        };
        if let Some(tel) = self
            .telemetry
            .as_ref()
            .filter(|t| self.factory_home && t.call_key().is_some())
        {
            f.expanded_eq = false;
            f.hfp_screen(tel, self.call_pending);
            f.feedback(self);
            f.p.bottom = 480;
            return f;
        }
        if let Some((tel, (ticket, phase))) = self
            .telemetry
            .as_ref()
            .filter(|_| self.factory_home)
            .and_then(|t| Some((t, t.pair_key()?)))
        {
            f.expanded_eq = false;
            f.pair_screen(ticket, phase, tel.pair_code, self.pair_pending);
            f.feedback(self);
            f.p.bottom = 480;
            return f;
        }
        let image = match self.page {
            Page::Home => self.settings.value("home_background") == 3,
            Page::Phone(_) | Page::Player => self.settings.value("av_background") == 3,
            _ => false,
        };
        if let Some(cover) = self.current_cover().filter(|_| self.page == Page::Player) {
            cover.background(&mut f.p, Area(0, 0, 840, 480));
        } else if image && !t.contrast {
            if let Some(rgb) = &self.wallpaper {
                for (dest, src) in
                    f.p.rows()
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
        match self.page {
            Page::Home => f.home(self),
            Page::Eq => f.eq(self),
            Page::Sub => f.sub(self),
            Page::Light => f.light(self),
            Page::Phone(mode) => f.phone(self, mode),
            Page::Player => f.player(self),
            Page::Settings => {
                f.menu(self);
            }
        }
        let (dx, dy) = self.motion.content_offset();
        if dx != 0 || dy != 0 {
            let (rail_w, right_edge) = if self.factory_home {
                (96, 820)
            } else {
                (88, 840)
            };
            f.p.shift_content(dx, dy, t.canvas, rail_w, right_edge);
        }
        if !f.expanded_eq {
            f.nav(self);
        }
        f.feedback(self);
        f.p.bottom = 480;
        f
    }
    /// Moving the thumb previews the curve and label. Committing on release
    /// preserves a single undo action and avoids writing flash on every event.
    pub fn preview(&self, drag: Option<(Act, i32)>) -> Frame {
        self.preview_into(None, drag)
    }
    pub fn preview_into(
        &self,
        existing: Option<tiny_skia::Pixmap>,
        drag: Option<(Act, i32)>,
    ) -> Frame {
        self.preview_rows(existing, drag, 480)
    }
    /// See [`Panel::render_rows`].
    pub(crate) fn preview_rows(
        &self,
        existing: Option<tiny_skia::Pixmap>,
        drag: Option<(Act, i32)>,
        bottom: i32,
    ) -> Frame {
        let Some((a, x)) = drag else {
            return self.render_rows(existing, bottom);
        };
        if self.factory_home {
            if let Act::Band(i) = a {
                let mut next = self.clone();
                next.held_band = Some(i.min(12));
                return next.render_rows(existing, bottom);
            }
        }
        if !a.is_slider() {
            return self.render_rows(existing, bottom);
        }
        let mut next = self.clone();
        if let (Act::Media(Transport::Seek), Some(now)) = (a, &mut next.now) {
            now.position_ms = now.position(player::map_seek_x(x));
        } else {
            next.apply(a, x);
            if self.factory_home {
                if let Act::TuneBand(i) = a {
                    next.held_band = Some(i.min(12));
                }
            }
        }
        next.render_rows(existing, bottom)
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

/// The region list always covers every changed pixel. Align button bounds
/// outwards to four pixels for both RGB565 and packed UYVY conversion.
#[cfg(not(target_os = "none"))]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Damage {
    Control(Area),
    Curve([Area; 2]),
    Slider([Area; 3]),
}

#[cfg(not(target_os = "none"))]
impl Damage {
    pub fn areas(&self) -> &[Area] {
        match self {
            Self::Control(area) => core::slice::from_ref(area),
            Self::Curve(areas) => areas,
            Self::Slider(areas) => areas,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum GainPaint {
    Row,
    Controls,
    Track,
    Hits,
}

pub struct Frame {
    #[cfg(not(target_os = "none"))]
    eq_pixels: Option<avh_controls::Curve>,
    native: bool,
    pub(crate) expanded_eq: bool,
    pub p: Canvas,
    pub hits: Vec<(Area, Act)>,
    switches: Vec<(i32, i32, bool)>,
    pub motion: crate::motion::Motion,
}
impl Frame {
    fn feedback(&mut self, panel: &Panel) {
        self.draw_ripple(panel.factory_home);
        if let Some(area) = panel.pressed_area {
            self.pressed_ring(area);
        }
        if panel.vol_hud_active {
            self.volume_hud(panel);
        }
    }

    pub fn pick(&self, x: i32, y: i32) -> Option<Act> {
        self.hits
            .iter()
            .find(|(area, _)| area.has(x, y))
            .map(|(_, a)| *a)
    }
    pub fn near_area(&self, act: Act, x: i32, y: i32, pad: i32) -> bool {
        self.hits.iter().any(|(area, a)| {
            *a == act
                && x >= area.0 - pad
                && x < area.0 + area.2 + pad
                && y >= area.1 - pad
                && y < area.1 + area.3 + pad
        })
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
    /// Redraw the two destinations that exchange the indicator.
    pub fn repaint_nav(&mut self, m: &Panel) -> [Area; 2] {
        self.motion = m.motion;
        self.draw_nav_visuals(m, true);
        [m.motion.nav_from, m.motion.nav_to].map(|i| self.rail_item(i.into()))
    }
    pub fn repaint_switch(&mut self, m: &Panel, x: i32, y: i32, on: bool) -> Area {
        self.motion = m.motion;
        let r = Area(x - 26, y - 16, 52, 32);
        // The top-left corner lies outside the round track. Retain the
        // row's actual surface color, including grouped Settings surfaces.
        let bg = self
            .p
            .pixels
            .pixel(r.0 as u32, r.1 as u32)
            .map_or(self.p.t.canvas, |c| {
                u32::from_be_bytes([0, c.red(), c.green(), c.blue()])
            });
        self.p.block(r, 0, bg);
        self.draw_switch(x, y, on);
        r
    }
    pub(crate) fn draw_ripple(&mut self, factory_home: bool) {
        if let Some((mut clip, cx, cy, radius, alpha)) = self.motion.ripple() {
            if factory_home {
                // Never bleed a ripple into the 20 px physical LCD overscan gutters.
                let x0 = clip.0.max(20);
                let x1 = (clip.0 + clip.2).min(820);
                clip = Area(x0, clip.1, (x1 - x0).max(0), clip.3);
            }
            let corner = (clip.3 / 2).min(24);
            self.p
                .ripple(clip, corner, (cx, cy), radius, self.p.t.key, alpha);
        }
    }
    fn rail_item(&self, slot: usize) -> Area {
        let (x, width) = if self.native { (20, 76) } else { (0, 88) };
        Area(x, slot as i32 * 96, width, 96)
    }
    fn draw_nav_visuals(&mut self, m: &Panel, moving_only: bool) {
        let t = self.p.t;
        // Keep the two 20 px overscan gutters identical. Center within
        // the rail the LCD can actually show, including on uncropped exports.
        let rail = self.rail_item(0);
        let cx = rail.cx();
        if !moving_only {
            self.p.block(Area(rail.0, 0, rail.2, 480), 0, t.rail);
        }
        let current = m.page.rail_slot();
        for (i, (page, icon, size, name)) in RAIL.into_iter().enumerate() {
            let r = self.rail_item(i);
            if moving_only {
                if i as u8 != m.motion.nav_from && i as u8 != m.motion.nav_to {
                    continue;
                }
                self.p.block(r, 0, t.rail);
            }
            let (icon, name) = if m.rail_action(page) == Act::Return {
                (Icon::Back, "Back")
            } else {
                (icon, name)
            };
            let emphasis = m.motion.nav_emphasis(i as u8, current);
            let ink = if emphasis == 0 {
                t.hint
            } else {
                let inset = ((100 - emphasis) * 4 / 100) as i32;
                let (w, h) = (64 - 2 * inset, 72 - 2 * inset);
                self.p.block(
                    Area(cx - w / 2, r.cy() - h / 2, w, h),
                    22,
                    tint(t.shade, t.rail, emphasis),
                );
                tint(t.on_shade, t.hint, emphasis)
            };
            self.p.icon(icon, cx, r.cy() - 12, size, ink);
            self.p
                .label(Area(cx - 30, r.cy() + 5, 60, 22), name, 14, ink);
        }
    }
    fn nav(&mut self, m: &Panel) {
        self.draw_nav_visuals(m, false);
        self.nav_hits(m);
    }
    fn nav_hits(&mut self, m: &Panel) {
        for (i, (page, ..)) in RAIL.into_iter().enumerate() {
            self.add(self.rail_item(i), m.rail_action(page));
        }
    }
    /// Joined Material list items have rounded outer ends and small inner corners.
    pub(crate) fn group_item(&mut self, r: Area, first: bool, last: bool, color: u32) {
        let Area(x, y, w, h) = r;
        let outer = 24.min(h / 2);
        self.p
            .block(r, if first || last { outer } else { 6 }, color);
        if first != last {
            let half = h / 2 + 1;
            let top = if first { y + h - half } else { y };
            self.p.block(Area(x, top, w, half), 6, color);
        }
    }
    fn title(&mut self, name: &str) {
        self.p
            .text(Area(116, 8, 300, 68), name, 30, self.p.t.text, true, false)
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
        let style = m.settings.value("clock");
        let native_clock = m.factory_home && !m.arranging && !m.time_unset && style != 0;
        let native_disc_ready = m.factory_home
            && !m.arranging
            && m.telemetry
                .as_ref()
                .is_some_and(|tel| tel.disc_avail != 0 || tel.front_source == 6);
        let native_disc_playing = m.telemetry.as_ref().is_some_and(|tel| tel.disc_active());
        let front_source = m.telemetry.as_ref().map_or(0, |tel| tel.front_source);
        let source_on = m.factory_home && !m.arranging && (2..=34).contains(&front_source);
        let heading = match (m.arranging, m.first) {
            (false, _) => "Audio sources",
            (true, None) => "Move a source",
            (true, Some(_)) => "Swap with…",
        };
        let av = m
            .telemetry
            .as_ref()
            .filter(|tel| m.factory_home && !m.arranging && tel.av_ready());
        let av_live = av.is_some() && front_source == 13;
        if av.is_some() {
            let chips = [
                native_disc_ready.then_some(("Disc", Act::DiscOpen, native_disc_playing)),
                Some(("AV", Act::AvOpen, av_live)),
                source_on.then_some(("Off", Act::SourceOff(front_source), false)),
            ];
            for (i, (name, act, on)) in chips.into_iter().flatten().enumerate() {
                let r = Area(112 + i as i32 * 70, 10, 64, 64);
                self.p.block(
                    Area(r.0, r.cy() - 24, r.2, 48),
                    24,
                    if on { t.shade } else { t.rail },
                );
                self.p.label(r, name, 18, if on { t.on_shade } else { t.key });
                self.add(r, act);
            }
        } else if native_clock && native_disc_ready {
            self.p
                .text(Area(116, 8, 86, 68), "Sources", 23, t.text, true, false);
            self.text_action(
                Area(204, 10, 58, 64),
                "Disc",
                Act::DiscOpen,
                native_disc_playing,
            );
            if source_on {
                self.text_action(
                    Area(264, 10, 58, 64),
                    "Off",
                    Act::SourceOff(front_source),
                    false,
                );
            }
        } else if source_on {
            self.p
                .text(Area(116, 8, 100, 68), "Sources", 26, t.text, true, false);
            let r = Area(218, 10, 102, 64);
            let pill = Area(r.0, r.cy() - 24, r.2, 48);
            self.p.block(pill, 24, t.rail);
            self.p
                .icon(Icon::Symbol('\u{e8ac}'), r.0 + 22, r.cy(), 20, t.key);
            self.p
                .label(Area(r.0 + 34, r.1, r.2 - 38, r.3), "Off", 16, t.key);
            self.add(r, Act::SourceOff(front_source));
        } else if native_clock || native_disc_ready {
            self.p
                .text(Area(116, 8, 200, 68), heading, 30, t.text, true, false);
        } else {
            self.title(heading);
        }
        if m.factory_home {
            if av_live {
                // Material has no video surface. Say where the picture is.
                let r = Area(324, 8, 140, 68);
                self.p.block(r, 24, t.key);
                self.p
                    .label(Area(r.0 + 6, 16, r.2 - 12, 28), "Open video", 19, t.on_key);
                self.p
                    .label(Area(r.0 + 6, 42, r.2 - 12, 24), "in Pioneer", 16, t.on_key);
                self.add(r, Act::AvVideo);
            } else if native_clock {
                let stamp = m.settings.clock();
                let date = stamp.date(m.settings.value("date_order"));
                let dial = m.settings.value("clock_style") == 1;
                let r = Area(324, 10, 140, 64);
                self.p.block(Area(r.0, r.cy() - 24, r.2, 48), 24, t.rail);
                let (start, width) = if dial { (365, 93) } else { (332, 124) };
                if date.is_empty() {
                    self.p
                        .label(Area(start, 18, width, 48), &stamp.time(style), 17, t.text);
                } else {
                    self.p
                        .label(Area(start, 18, width, 26), &stamp.time(style), 16, t.text);
                    self.p.label(Area(start, 42, width, 22), &date, 13, t.hint);
                }
                if dial {
                    self.p.dot(346, 42, 15., t.shade);
                    let [_, _, _, h, min] = stamp.0;
                    for (turns, len) in [
                        (f32::from(h % 12 * 60 + min) / 720., 8.),
                        (f32::from(min) / 60., 12.),
                    ] {
                        let a = turns * core::f32::consts::TAU;
                        self.p.guide_line(
                            &[
                                (346, 42),
                                (
                                    346 + libm::roundf(libm::sinf(a) * len) as i32,
                                    42 - libm::roundf(libm::cosf(a) * len) as i32,
                                ),
                            ],
                            2.,
                            t.on_shade,
                        );
                    }
                    self.p.dot(346, 42, 2., t.on_shade);
                }
                self.add(r, Act::Clock);
            } else if native_disc_ready && av.is_none() {
                let r = Area(324, 10, 140, 64);
                self.p.block(
                    Area(r.0, r.cy() - 24, r.2, 48),
                    24,
                    if native_disc_playing { t.shade } else { t.rail },
                );
                self.p.icon(
                    Icon::Symbol('\u{e019}'),
                    r.0 + 26,
                    r.cy(),
                    22,
                    if native_disc_playing {
                        t.on_shade
                    } else {
                        t.key
                    },
                );
                self.p.label(
                    Area(r.0 + 40, r.1, r.2 - 48, r.3),
                    if native_disc_playing {
                        "Disc · On"
                    } else {
                        "Disc"
                    },
                    17,
                    if native_disc_playing {
                        t.on_shade
                    } else {
                        t.key
                    },
                );
                self.add(r, Act::DiscOpen);
            }
            let r = Area(470, 10, 150, 64);
            self.p.block(Area(r.0, r.cy() - 24, r.2, 48), 24, t.shade);
            self.p.icon(Icon::Back, r.0 + 22, r.cy(), 20, t.on_shade);
            self.p.label(
                Area(r.0 + 36, r.1, r.2 - 42, r.3),
                "Pioneer",
                18,
                t.on_shade,
            );
            self.add(r, Act::Pioneer);
        } else if style != 0 && !m.time_unset {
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
        if m.factory_home {
            self.p.dot(662, 42, 22., t.rail);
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
        if m.factory_home {
            self.p.block(Area(708, 18, 104, 48), 24, t.rail);
        }
        self.p.icon(icon, 737, 42, 24, t.key);
        self.p.label(Area(751, 14, 61, 56), label, 17, t.key);
        self.add(Area(704, 10, 108, 64), Act::Arrange);
        let album = !t.contrast && m.current_cover().is_some_and(|art| art.has_palette());
        for i in 0..6 {
            let id = c.source_at(i) as u8;
            let r = if m.factory_home {
                Area(
                    106 + 236 * (i % 3) as i32,
                    80 + 196 * (i / 3) as i32,
                    232,
                    192,
                )
            } else {
                Area(
                    106 + 240 * (i % 3) as i32,
                    84 + 190 * (i / 3) as i32,
                    236,
                    186,
                )
            };
            let selected = if m.arranging {
                Some(i) == m.first
            } else if m.factory_home {
                if id < 2 {
                    let mode = if id == 0 { Mode::Apple } else { Mode::Android };
                    m.connection.is_some_and(|s| {
                        s.active == Some(mode) && s.step == Step::Transport && s.allowed(mode)
                    })
                } else {
                    !(id == 4 && native_disc_playing)
                        && m.now
                            .as_ref()
                            .is_some_and(|v| v.state != 0 && v.source == u32::from(id))
                }
            } else {
                id == c.active_source() && (!m.receiver_build || m.source_enabled(id))
            };
            let accent = [0x007349, 0x2451ba, 0x006579, 0xa33d09, 0x6841ae, 0x445569][id as usize];
            // Album colors belong to the tile and selection indicators.
            // Keep the icon recognizable when the track changes.
            let (ink, well) = match (t.contrast, t.night) {
                (true, _) => (t.on_key, t.key),
                (false, true) => (tint(accent, 0x0c0e16, 32), tint(accent, 0xffffff, 33)),
                _ => (0xffffff, accent),
            };
            let surface = if selected {
                t.shade
            } else if t.contrast || m.arranging || album {
                t.rail
            } else {
                tint(accent, t.rail, if t.night { 12 } else { 6 })
            };
            let tile = Area(r.0 + 4, r.1 + 4, r.2 - 8, r.3 - 8);
            self.group_item(tile, i < 3, i >= 3, surface);
            let (x, y) = if m.factory_home {
                (r.cx(), r.cy() - 22)
            } else {
                (r.cx(), r.cy() - 18)
            };
            let radius = 36.;
            let icon_size = 40;
            let badge = 28;
            let live_playing = !m.arranging
                && selected
                && m.now
                    .as_ref()
                    .is_some_and(|v| v.state == crate::media::PLAYING && v.source == u32::from(id));
            if live_playing {
                self.p.dot(x, y, radius + 4., tint(ink, t.canvas, 18));
            }
            let size = radius as i32;
            // Use a distinct shape for each pair of source types. Identity
            // follows the source when the user rearranges the grid.
            match id {
                0 | 3 => self.p.block(
                    Area(x - size - 5, y - size, 2 * size + 10, 2 * size),
                    24,
                    well,
                ),
                1 | 4 => {
                    let d = size * 3 / 5;
                    for (a, b) in [(-d, 0), (d, 0), (0, -d), (0, d)] {
                        self.p.dot(x + a, y + b, (size - d + 3) as f32, well);
                    }
                    self.p
                        .block(Area(x - d - 3, y - d - 3, 2 * d + 6, 2 * d + 6), 10, well);
                }
                _ => self.p.dot(x, y, radius, well),
            }
            self.p.icon(Icon::Source(id), x, y, icon_size, ink);
            if selected {
                self.p.dot(x + badge, y + badge, 15., surface);
                self.p.dot(x + badge, y + badge, 12., t.key);
                self.p.icon(Icon::Check, x + badge, y + badge, 18, t.on_key)
            }
            if live_playing {
                const MINI_EQ: [[i32; 3]; 8] = [
                    [6, 12, 8],
                    [10, 14, 6],
                    [13, 9, 11],
                    [9, 6, 14],
                    [6, 11, 10],
                    [12, 14, 7],
                    [14, 8, 12],
                    [8, 10, 14],
                ];
                let tick = m
                    .now
                    .as_ref()
                    .map_or(0, |v| ((v.position_ms / 250) as usize) & 7);
                let pill = Area(x + badge + 18, y + badge - 11, 28, 22);
                self.p.block(pill, 11, t.shade);
                for (bar_i, h) in MINI_EQ[tick].into_iter().enumerate() {
                    let bx = pill.0 + 7 + bar_i as i32 * 6;
                    let by = pill.1 + 18 - h;
                    self.p.block(Area(bx, by, 3, h), 1, t.on_shade);
                }
            }
            let label_y = y + 47;
            self.p.label(
                Area(r.0 + 6, label_y, r.2 - 12, 36),
                if m.receiver_build && id == 3 && m.settings.value("radio_band") == 3 {
                    "AM radio"
                } else {
                    SOURCES[id as usize]
                },
                21,
                if m.receiver_build && !m.source_enabled(id) {
                    t.hint
                } else if selected {
                    t.key
                } else {
                    t.text
                },
            );
            if m.receiver_build && !m.source_enabled(id) {
                let off_y = if m.factory_home { y + 76 } else { y + 84 };
                self.p
                    .label(Area(r.0, off_y, r.2, 24), "Off · Set up", 15, t.key);
            } else if m.factory_home && id < 2 {
                let mode = if id == 0 { Mode::Apple } else { Mode::Android };
                if let Some(s) = m
                    .connection
                    .filter(|s| s.active == Some(mode) && s.step == Step::Transport)
                {
                    let (note, ink) = if s.allowed(mode) {
                        ("Session ready", t.key)
                    } else {
                        ("Session blocked", t.hint)
                    };
                    self.p.label(Area(r.0, y + 76, r.2, 24), note, 15, ink);
                } else if !m.arranging {
                    let report = m.wireless_report();
                    self.p.label(
                        Area(r.0, y + 76, r.2, 24),
                        report.for_mode(mode),
                        15,
                        t.hint,
                    );
                }
            }
            self.add(r, Act::Source(i));
        }
    }
    fn presets(&mut self, m: &Panel, eq: bool) {
        let c = &m.settings.mixer;
        let t = self.p.t;
        let x = if eq { 526 } else { 604 };
        let width = if eq { 64 } else { 56 };
        self.p.note(Area(x - 58, 14, 56, 56), "Preset", 15);
        self.p.block(Area(x, 16, width * 2, 52), 26, t.rail);
        for i in 0..2 {
            let r = Area(x + width * i as i32, 10, width, 64);
            let active = c.slot() == i;
            if active {
                self.p.block(Area(r.0 + 3, 19, width - 6, 46), 23, t.shade)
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
            let flat = Area(658, 10, 62, 64);
            self.p.block(Area(flat.0, 16, flat.2, 52), 22, t.rail);
            self.p.label(flat, "Flat", 17, t.key);
            self.add(flat, Act::Flat);
        }
        self.undo_action(c.undo_ready());
    }
    fn undo_action(&mut self, enabled: bool) {
        let t = self.p.t;
        let ink = if enabled {
            t.key
        } else {
            tint(t.key, t.canvas, 42)
        };
        self.p.icon(Icon::Undo, 743, 42, 24, ink);
        self.p.label(Area(756, 14, 56, 56), "Undo", 16, ink);
        if enabled {
            self.add(Area(724, 10, 88, 64), Act::Undo)
        }
    }
    fn slider(&mut self, k: Knob, y: i32, position: i32, steps: i32, enabled: bool, native: bool) {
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
            .block(Area(left, y - 8, right - left, 16), 8, t.track);
        self.p.block(Area(left, y - 8, marker - left, 16), 8, ink);
        self.p.block(Area(marker - 7, y - 20, 14, 40), 6, t.canvas);
        self.p.block(Area(marker - 3, y - 18, 6, 36), 3, ink);
        if enabled {
            let track_h = if native && k == Knob::Light { 64 } else { 56 };
            self.add(
                Area(left - 6, y - track_h / 2, right - left + 12, track_h),
                Act::Slide(k),
            )
        }
        for (x, delta, icon) in [(left - 36, -1, Icon::Minus), (right + 36, 1, Icon::Plus)] {
            let live = enabled
                && if delta < 0 {
                    position > 0
                } else {
                    position < steps
                };
            if native && live {
                self.p.dot(x, y, 22., t.rail);
            }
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
    fn eq_gain(&mut self, row: Area, a: usize, b: usize, name: &str, m: &Panel, paint: GainPaint) {
        let t = self.p.t;
        let mixer = &m.settings.mixer;
        let gain = mixer.group(a, b);
        let k = Knob::Equalize(a, b);
        let y = row.cy();
        let height = row.3;
        if paint == GainPaint::Row {
            self.p
                .block(Area(row.0, row.1 + 2, row.2, height - 4), 18, t.rail);
            self.p.left(Area(128, row.1, 98, height), name, 19, t.text);
        } else if paint == GainPaint::Controls {
            // The rail, rounded ends and name are unchanged. Clear only
            // the old buttons, track, thumb and centered numeric label.
            self.p.block(Area(228, y - 24, 480, 48), 0, t.rail);
            self.p.block(Area(708, y - 16, 100, 32), 0, t.rail);
        } else if paint == GainPaint::Track {
            // Neither the old nor the new thumb overlaps a +/- button,
            // and both buttons are still enabled.
            self.p.block(Area(288, y - 16, 360, 32), 0, t.rail);
            self.p.block(Area(708, y - 16, 100, 32), 0, t.rail);
        }
        if paint != GainPaint::Hits {
            self.p
                .label(Area(712, row.1, 94, height), &db(gain as i8), 18, t.key);

            // Keep the calibrated 296..640 sweep. The two buttons have their
            // own full-height targets, separated from the track by a small gap.
            let marker = 296 + (gain + 12) * 344 / 24;
            self.p.block(Area(296, y - 6, 344, 12), 6, t.track);
            let width = (marker - 468).abs();
            self.p
                .block(Area(marker.min(468), y - 6, width, 12), 6, t.key);
            self.p.block(Area(467, y - 11, 2, 22), 1, t.hint);
            self.p.dot(marker, y, 15., t.rail);
            self.p.dot(marker, y, 12., t.key);
        }
        self.add(Area(296, row.1, 344, height), Act::Slide(k));
        for (x, d, icon) in [(258, -1, Icon::Minus), (678, 1, Icon::Plus)] {
            // A group moves together. One band at its limit blocks a step
            // in that direction, even if the midpoint is still in range.
            let enabled = (a..=b).all(|band| i32::from(mixer.gain(band)) * d < 12);
            if matches!(paint, GainPaint::Row | GainPaint::Controls) {
                let fill = if enabled { t.shade } else { t.canvas };
                self.p.block(Area(x - 29, y - 24, 58, 48), 20, fill);
                self.p
                    .icon(icon, x, y, 32, if enabled { t.on_shade } else { t.hint });
            }
            if enabled {
                self.add(Area(x - 34, row.1, 68, height), Act::Adjust(k, d));
            }
        }
    }
    fn adjust(&mut self, y: i32, k: Knob, label: &str, m: &Panel) {
        let t = self.p.t;
        let c = &m.settings.mixer;
        let (readout, position, steps) = match k {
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
        let enabled = k == Knob::Width || c.sub();
        self.p.text(
            Area(116, y - 24, 116, 48),
            label,
            19,
            if enabled { t.text } else { t.hint },
            false,
            false,
        );
        self.slider(k, y, position, steps, enabled, m.factory_home);
        let readout_area = if m.factory_home {
            Area(712, y - 24, 100, 48)
        } else {
            Area(714, y - 24, 110, 48)
        };
        self.p.label(
            readout_area,
            &readout,
            18,
            if enabled { t.key } else { t.hint },
        );
    }
    /// A second sample on the same band keeps the entire page layout.
    /// Only the held label, curve, undo availability and gain can change.
    /// Use the same drawing and hit testing routines as a full render.
    /// Returns what it drew.
    pub(crate) fn repaint_band(&mut self, m: &Panel, band: usize, travel: i32) -> Dirty {
        let mut next = m.clone();
        next.apply(Act::TuneBand(band), travel);
        next.held_band = Some(band);
        let t = self.p.t;
        let mut drawn = Dirty::default();
        let has = |act| self.hits.iter().any(|&(_, a)| a == act);
        let k = Knob::Equalize(band, band);
        let gain = next.settings.mixer.gain(band);
        // The +/- buttons only change at either end of the gain range.
        let steps = has(Act::Adjust(k, -1)) != (gain > -12) || has(Act::Adjust(k, 1)) != (gain < 12);
        let inner = !steps && gain.unsigned_abs() < 12;
        let undo = next.settings.mixer.undo_ready();
        let undo_changed = has(Act::Undo) != undo;
        // Keep the static controls. Rebuild the remaining hits in their original
        // order, including +/- at either end of the gain range.
        self.hits.retain(|(_, act)| match act {
            Act::Undo => !undo_changed,
            _ => matches!(act, Act::Preset(_) | Act::Flat | Act::ExpandEq(false)),
        });
        if undo_changed {
            let area = Area(724, 14, 88, 56);
            self.p.block(area, 0, t.canvas);
            self.undo_action(undo);
            drawn.add(area);
        }
        if next.expanded_eq {
            self.graphic_bands(&next, Some((band, steps)));
            let columns = eq_columns(56, 58, Some(band));
            drawn.add(Area(columns.start, 84, columns.end - columns.start, 290));
            drawn.add(if steps {
                Area(178, 392, 484, 71)
            } else {
                Area(310, 419, 220, 44)
            });
            return drawn;
        }
        self.p.block(EQ_HINT, 0, t.canvas);
        self.eq_hint(&next);
        drawn.add(EQ_HINT);
        self.eq_curve(&next, Some((band, band)));
        let columns = eq_columns(101, 54, Some(band));
        drawn.add(Area(columns.start, 76, columns.end - columns.start, 158));
        let y = EQ_GAIN.cy();
        if inner {
            self.eq_band_controls(&next, GainPaint::Track);
            drawn.add(Area(288, y - 16, 520, 32));
        } else {
            self.eq_band_controls(&next, GainPaint::Controls);
            drawn.add(Area(228, y - 24, 580, 48));
        }
        self.add(EQ_MODE, Act::Detail(false));
        self.nav_hits(&next);
        drawn
    }
    fn eq_row(i: usize) -> Area {
        Area(110, 234 + 62 * i as i32, 700, 62)
    }
    fn eq_groups(&mut self, m: &Panel, changed: Option<(usize, GainPaint)>) {
        for (i, (name, a, b)) in GROUPS.into_iter().enumerate() {
            self.eq_gain(
                Self::eq_row(i),
                a,
                b,
                name,
                m,
                match changed {
                    None => GainPaint::Row,
                    Some((row, paint)) if row == i => paint,
                    _ => GainPaint::Hits,
                },
            );
        }
    }

    /// Update a continuing Linux EQ drag. This requires an intact frame of
    /// the same page, theme and slider. Rebuild dynamic hit targets even
    /// where the pixels of unchanged groups can be retained.
    #[cfg(not(target_os = "none"))]
    pub fn repaint_slider(&mut self, m: &Panel, act: Act, x: i32) -> Option<Damage> {
        let Act::Slide(Knob::Equalize(a, b)) = act else {
            return None;
        };
        if m.page != Page::Eq
            || m.factory_home
            || m.expanded_eq
            || m.motion.is_active()
            || m.pressed_area.is_some()
            || m.vol_hud_active
            || m.held_band.is_some()
        {
            return None;
        }
        let group = if m.fine {
            if a != b || a != m.band || a >= 13 {
                return None;
            }
            None
        } else {
            Some(GROUPS.iter().position(|&(_, lo, hi)| (lo, hi) == (a, b))?)
        };
        let row = group.map_or(EQ_GAIN, Self::eq_row);
        let previous = self.eq_pixels?;
        let mut next = m.clone();
        next.apply(act, x);
        let current = next.settings.mixer.curve();
        // The curve uses monotone interpolation between adjacent points.
        // Both endpoints, the widest selected dot and its AA edge fit in
        // this vertical range. Labels and selection are unchanged.
        let mut top = 480;
        let mut bottom = 0;
        for curve in [&previous, &current] {
            for &gain in &curve[a.saturating_sub(1)..=(b + 1).min(12)] {
                let y = 141 - i32::from(gain) * 27 / 7;
                top = top.min(y - 16);
                bottom = bottom.max(y + 17);
            }
        }
        let inner = previous[a..=b]
            .iter()
            .chain(&current[a..=b])
            .all(|gain| gain.unsigned_abs() <= 10);
        let (paint, controls) = if inner {
            (GainPaint::Track, Area(288, row.cy() - 16, 520, 32))
        } else {
            (GainPaint::Controls, Area(228, row.cy() - 24, 580, 48))
        };
        let undo = Area(724, 14, 88, 56);
        let left = eq_columns(100, 56, Some(a)).start;
        let right = eq_columns(100, 56, Some(b)).end;
        let enabled = next.settings.mixer.undo_ready();
        let redraw_undo = self.hits.iter().any(|&(_, act)| act == Act::Undo) != enabled;
        self.hits.retain(|(_, action)| {
            matches!(action, Act::ExpandEq(true) | Act::Preset(_) | Act::Flat)
                || (!redraw_undo && *action == Act::Undo)
        });
        if redraw_undo {
            self.p.block(undo, 0, self.p.t.canvas);
            self.undo_action(enabled);
        }
        self.eq_curve(&next, Some((a, b)));
        if m.fine {
            self.eq_band_controls(&next, paint);
        } else {
            self.eq_groups(&next, group.map(|i| (i, paint)));
        }
        self.add(EQ_MODE, Act::Detail(!m.fine));
        self.nav_hits(&next);
        let graph = Area(left, top, right - left, bottom - top);
        Some(if redraw_undo {
            Damage::Slider([undo, graph, controls])
        } else {
            Damage::Curve([graph, controls])
        })
    }
    fn eq(&mut self, m: &Panel) {
        if self.expanded_eq {
            return self.graphic_eq(m);
        }
        let t = self.p.t;
        self.title("Equalizer");
        self.eq_hint(m);
        self.presets(m, true);
        self.eq_curve(m, None);
        if m.fine {
            self.eq_band_controls(m, GainPaint::Row);
        } else {
            self.eq_groups(m, None);
        }
        let (icon, label) = if m.fine {
            (Icon::Quick, "Quick controls")
        } else {
            (Icon::Bands, "Adjust 13 bands")
        };
        self.p.block(Area(324, 425, 280, 48), 24, t.shade);
        self.p.icon(icon, 384, 449, 26, t.on_shade);
        self.p.label(Area(400, 425, 164, 48), label, 18, t.on_shade);
        self.add(EQ_MODE, Act::Detail(!m.fine));
    }
    fn eq_hint(&mut self, m: &Panel) {
        let c = &m.settings.mixer;
        let t = self.p.t;
        if let Some(i) = m.held_band {
            let hint = format!("{} Hz    {}", HZ[i], db(c.gain(i)));
            self.p.left(EQ_HINT, &hint, 17, t.key);
        } else {
            self.p.block(Area(292, 16, 148, 52), 26, t.shade);
            self.p.icon(Icon::Bands, 323, 42, 24, t.on_shade);
            self.p
                .label(Area(337, 10, 94, 64), "Expand", 18, t.on_shade);
            self.add(Area(284, 10, 164, 64), Act::ExpandEq(true));
        }
    }
    fn graphic_eq(&mut self, m: &Panel) {
        let t = self.p.t;
        self.p.block(Area(36, 16, 122, 52), 26, t.rail);
        self.p.icon(Icon::Back, 62, 42, 26, t.key);
        self.p.label(Area(76, 10, 72, 64), "Back", 18, t.text);
        self.add(Area(28, 10, 138, 64), Act::ExpandEq(false));
        self.p
            .text(Area(178, 8, 280, 68), "Graphic EQ", 30, t.text, true, false);
        self.presets(m, true);
        self.graphic_bands(m, None);
    }

    /// `drag` is a held band and whether its +/- buttons need a redraw.
    fn graphic_bands(&mut self, m: &Panel, drag: Option<(usize, bool)>) {
        let t = self.p.t;
        let c = &m.settings.mixer;
        let selected = m.held_band.unwrap_or(m.band);
        let gain = c.gain(selected);
        let columns = eq_columns(56, 58, drag.map(|d| d.0));
        let steps = drag.is_none_or(|d| d.1);
        if drag.is_some() {
            self.p.block(
                Area(columns.start, 84, columns.end - columns.start, 290),
                0,
                t.canvas,
            );
            if steps {
                self.p.block(Area(178, 392, 124, 68), 0, t.canvas);
                self.p.block(Area(538, 392, 124, 68), 0, t.canvas);
            }
            self.p.block(Area(310, 419, 220, 44), 0, t.canvas);
        }

        // 13 continuous, finger-width lanes. The response and faders share
        // a zero line and each two-decibel step is exactly 18 pixels.
        let mut pts = [(0, 0); 13];
        for (i, pt) in pts.iter_mut().enumerate() {
            let r = Area(56 + 58 * i as i32, 84, 58, 290);
            *pt = (r.cx(), 208 - 9 * i32::from(c.gain(i)));
            self.add(r, Act::Band(i));
            if !columns.contains(&r.cx()) {
                continue;
            }
            let active = i == selected;
            if active {
                self.p.block(r, 22, tint(t.key, t.canvas, 15));
            }
            self.p.text(
                Area(r.0, 332, 58, 40),
                BANDS[i],
                16,
                if active { t.key } else { t.hint },
                active,
                true,
            );
        }
        for (y, label) in [
            (100, "+12"),
            (154, "+6"),
            (208, "0"),
            (262, "-6"),
            (316, "-12"),
        ] {
            if drag.is_none() {
                self.p.label(Area(22, y - 15, 34, 30), label, 15, t.hint);
            }
            let x = columns.start.max(67);
            self.p.block(
                Area(x, y, columns.end.min(799) - x, 1),
                0,
                if y == 208 { t.hint } else { t.edge },
            );
        }
        for &(x, y) in &pts {
            if !columns.contains(&x) {
                continue;
            }
            self.p.block(Area(x - 3, 97, 6, 222), 3, t.track);
            self.p
                .block(Area(x - 3, y.min(208), 6, (y - 208).abs()), 3, t.key);
        }
        self.p.response_in(&pts, columns.clone());
        for (i, &(x, y)) in pts.iter().enumerate() {
            if !columns.contains(&x) {
                continue;
            }
            if i == selected {
                self.p.dot(x, y, 16., t.key);
                self.p.dot(x, y, 7., t.on_key);
            } else {
                self.p.dot(x, y, 10., t.canvas);
                self.p.dot(x, y, 7., t.key);
            }
        }
        let k = Knob::Equalize(selected, selected);
        for (x, icon, knob, step, enabled) in [
            (98, Icon::Previous, Knob::Band, -1, selected > 0),
            (240, Icon::Minus, k, -1, gain > -12),
            (600, Icon::Plus, k, 1, gain < 12),
            (742, Icon::Next, Knob::Band, 1, selected < 12),
        ] {
            let (fill, ink) = if !enabled {
                (t.rail, t.hint)
            } else if knob == k {
                (t.key, t.on_key)
            } else {
                (t.shade, t.on_shade)
            };
            if drag.is_none() || steps && knob == k {
                self.p.block(Area(x - 62, 392, 124, 68), 30, fill);
                self.p.icon(icon, x, 426, 32, ink);
            }
            if enabled {
                self.add(Area(x - 68, 384, 136, 84), Act::Adjust(knob, step));
            }
        }
        if drag.is_none() {
            self.p.label(
                Area(310, 383, 220, 38),
                &format!("{} Hz", HZ[selected]),
                20,
                t.hint,
            );
        }
        self.p
            .text(Area(310, 419, 220, 44), &db(gain), 28, t.key, true, true);
    }
    fn eq_curve(&mut self, m: &Panel, drag: Option<(usize, usize)>) {
        let c = &m.settings.mixer;
        #[cfg(not(target_os = "none"))]
        {
            self.eq_pixels = Some(c.curve());
        }
        let t = self.p.t;
        let (band_start, band_step) = if m.factory_home { (101, 54) } else { (100, 56) };
        let columns = match drag {
            Some((a, b)) => {
                eq_columns(band_start, band_step, Some(a)).start
                    ..eq_columns(band_start, band_step, Some(b)).end
            }
            None => 0..840,
        };
        // The quick EQ has no selected band. Its labels below the curve
        // never change during a slider drag.
        let keep_labels = drag.is_some() && !m.fine && !m.factory_home;
        if drag.is_some() {
            // At +12 dB a held thumb extends above the band's hit area.
            self.p.block(
                Area(
                    columns.start,
                    76,
                    columns.end - columns.start,
                    if keep_labels { 125 } else { 158 },
                ),
                0,
                t.canvas,
            );
        }
        let mut pts = [(0, 0); 13];
        for (i, pt) in pts.iter_mut().enumerate() {
            let r = Area(band_start + band_step * i as i32, 78, band_step, 156);
            *pt = (r.cx(), 141 - (i32::from(c.gain(i)) * 27 / 7));
            self.add(r, Act::Band(i));
            if keep_labels || !columns.contains(&r.cx()) {
                continue;
            }
            let held = m.factory_home && m.held_band == Some(i);
            let selected = m.fine && i == m.band;
            if held {
                self.p.block(r, 14, tint(t.key, t.canvas, 18));
                self.p.block(Area(r.0 + 10, r.1 + 4, r.2 - 20, 3), 2, t.key);
            } else if selected {
                self.p.block(r, 14, tint(t.key, t.canvas, 8))
            }
            self.p.text(
                Area(r.0, 201, r.2, 31),
                BANDS[i],
                15,
                if held || selected { t.key } else { t.hint },
                held || selected,
                true,
            );
        }
        let guide_x = columns.start.max(128);
        let guide_w = columns.end.min(128 + 12 * band_step) - guide_x;
        for y in [95, 141, 187] {
            self.p.block(Area(guide_x, y, guide_w, 1), 0, t.edge)
        }
        self.p.response_in(&pts, columns.clone());
        for (i, &(x, y)) in pts.iter().enumerate() {
            if !columns.contains(&x) {
                continue;
            }
            let held = m.factory_home && m.held_band == Some(i);
            let selected = m.fine && m.band == i;
            if held {
                self.p.dot(x, y, 18., tint(t.key, t.canvas, 34));
                self.p.dot(x, y, 8., t.key);
            } else {
                if selected {
                    self.p.dot(x, y, 14., tint(t.key, t.canvas, 25))
                }
                self.p.dot(x, y, if selected { 8. } else { 6. }, t.key);
            }
        }
    }
    fn eq_band_controls(&mut self, m: &Panel, paint: GainPaint) {
        let paint_labels = paint == GainPaint::Row;
        let t = self.p.t;
        for (x, d, i) in [(276, -1, Icon::Previous), (652, 1, Icon::Next)] {
            let enabled = if d < 0 { m.band > 0 } else { m.band < 12 };
            if paint_labels {
                self.p.block(Area(x - 54, 251, 108, 56), 24, t.rail);
                self.p
                    .icon(i, x, 279, 32, if enabled { t.key } else { t.edge });
            }
            if enabled {
                self.add(Area(x - 62, 241, 124, 76), Act::Adjust(Knob::Band, d))
            }
        }
        if paint_labels {
            self.p.text(
                Area(335, 246, 258, 66),
                &format!("{} Hz", HZ[m.band]),
                24,
                t.text,
                false,
                true,
            );
        }
        self.eq_gain(EQ_GAIN, m.band, m.band, "Gain", m, paint);
    }
    pub fn switch(&mut self, x: i32, y: i32, on: bool) {
        self.switches.push((x, y, on));
        self.draw_switch(x, y, on);
    }
    pub(crate) fn switch_in(&self, area: Area) -> Option<(i32, i32, bool)> {
        self.switches
            .iter()
            .copied()
            .find(|&(x, y, _)| area.has(x, y))
    }
    fn draw_switch(&mut self, x: i32, y: i32, on: bool) {
        let t = self.p.t;
        let p = self.motion.switch_pos(y, on);
        let pct = (p * 100 + 2048) >> 12;
        let outer = if pct == 100 {
            t.key
        } else if pct == 0 {
            t.hint
        } else {
            tint(t.key, t.hint, pct)
        };
        self.p.block(Area(x - 26, y - 16, 52, 32), 16, outer);
        if pct < 100 {
            let inner = if pct == 0 {
                t.rail
            } else {
                tint(t.key, t.rail, pct)
            };
            self.p.block(Area(x - 24, y - 14, 48, 28), 14, inner);
        }
        let thumb_x = x - 10 + ((20 * p as i32 + 2048) >> 12);
        let thumb_r = 8.0 + (4.0 * p as f32 / 4096.0);
        let thumb_c = if pct == 100 {
            t.on_key
        } else if pct == 0 {
            t.hint
        } else {
            tint(t.on_key, t.hint, pct)
        };
        self.p.dot(thumb_x, y, thumb_r, thumb_c);
    }
    fn sub(&mut self, m: &Panel) {
        let t = self.p.t;
        let c = &m.settings.mixer;
        self.title("Subwoofer");
        self.switch(297, 42, c.sub());
        self.add(Area(108, 10, 228, 64), Act::Sub);
        if m.factory_home {
            self.p.note(Area(342, 14, 196, 56), "Sub sends on edit", 15);
        }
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
        if m.day_colors_open {
            return self.day_colors(m);
        }
        let t = self.p.t;
        let c = &m.settings.mixer;
        self.title("Display");
        if m.factory_home {
            if m.can_use_sunlight() {
                self.text_action(
                    Area(296, 10, 126, 64),
                    if m.sunlight { "Exit sun" } else { "Sunlight" },
                    Act::Sunlight,
                    m.sunlight,
                );
            }
            let r = Area(428, 10, 122, 64);
            self.p.block(Area(r.0, r.cy() - 24, r.2, 48), 24, t.rail);
            self.p.label(r, "Screen off", 16, t.key);
            self.add(r, Act::DisplayOff);
        } else if m.can_use_sunlight() {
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
        } else if m.factory_home {
            self.p
                .note(Area(386, 134, 240, 32), "Reported backlight", 16);
            self.p
                .left(Area(386, 163, 240, 32), "No readback", 20, t.hint);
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
        self.slider(
            Knob::Light,
            247,
            i32::from(m.step()) - 1,
            47,
            true,
            m.factory_home,
        );
        // Instant one-shot brightness preset pills (10%..100% -> steps 6, 13, 25, 37, 48).
        for (i, &(label, step)) in [
            ("10%", 6u8),
            ("25%", 13),
            ("50%", 25),
            ("75%", 37),
            ("100%", 48),
        ]
        .iter()
        .enumerate()
        {
            let r = Area(116 + 141 * i as i32, 280, 132, 56);
            let active = m.step() == step;
            self.p.block(
                Area(r.0, r.cy() - 22, r.2, 44),
                22,
                if active { t.shade } else { t.rail },
            );
            self.p
                .label(r, label, 17, if active { t.on_shade } else { t.key });
            self.add(r, Act::LightStep(step));
        }
        self.rule(336);
        self.rule(392);
        self.p.icon(Icon::Contrast, 132, 364, 24, t.hint);
        self.p.text(
            Area(164, 338, 425, 52),
            "High contrast",
            19,
            t.text,
            false,
            false,
        );
        self.switch(568, 364, m.sunlight || m.settings.contrast);
        self.add(Area(116, 336, 496, 56), Act::Contrast);
        self.text_action(
            Area(634, 336, 178, 56),
            "Day colors",
            Act::DayColors(true),
            true,
        );
        self.p.icon(Icon::Day, 132, 426, 25, t.hint);
        self.p.text(
            Area(164, 394, 248, 64),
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
        if let Some(limit) = m.thermal_limit {
            self.p.left(
                Area(430, 394, 190, 64),
                &format!("Thermal limit · {limit}%"),
                20,
                t.key,
            );
        }
        self.p.block(Area(634, 401, 178, 50), 25, t.key);
        self.p
            .label(Area(634, 392, 178, 68), "Set maximum", 17, t.on_key);
        self.add(Area(628, 392, 184, 68), Act::Max);
    }
    #[cfg(not(target_os = "none"))]
    pub fn press_control(&mut self, area: Area) -> Damage {
        self.pressed_ring(area);
        let x = area.0.clamp(0, 840) & !3;
        let right = (area.0 + area.2 + 3).clamp(0, 840) & !3;
        let y = area.1.clamp(0, 480);
        let bottom = (area.1 + area.3).clamp(0, 480);
        Damage::Control(Area(x, y, right - x, bottom - y))
    }
    pub(crate) fn pressed_ring(&mut self, area: Area) {
        let t = self.p.t;
        let r = Area(
            area.0 + 2,
            area.1 + 2,
            (area.2 - 4).max(0),
            (area.3 - 4).max(0),
        );
        let corner = (r.2.min(r.3) / 2).min(28);
        let (fill_a, ring_a) = if t.contrast { (46, 165) } else { (30, 118) };
        self.p.state_layer(r, corner, t.key, fill_a, ring_a);
    }
    /// Cover [`HUD`] with the volume overlay. Every pixel there is replaced.
    pub(crate) fn volume_hud(&mut self, m: &Panel) {
        use crate::bridge::{AVH_MUTE_ATT, AVH_MUTE_MUTED};
        let t = self.p.t;
        let muted = m.mute_mode == AVH_MUTE_MUTED;
        let att = m.mute_mode == AVH_MUTE_ATT;
        // Replace the title and its actions as a unit. Never leave a partial
        // title or an invisible Pioneer shortcut under the meter.
        self.hits.retain(|(r, _)| below_hud(r));
        self.p.block(HUD, 0, t.canvas);
        self.p.block(Area(110, 14, 510, 52), 26, t.rail);
        let level = m.master_vol.filter(|&v| v <= 40);
        let ink = if muted { t.hint } else { t.key };
        self.p.icon(Icon::Symbol('\u{e050}'), 143, 40, 30, ink);
        if muted {
            self.p.guide_line(&[(132, 29), (154, 51)], 5., t.rail);
            self.p.guide_line(&[(131, 30), (153, 52)], 2., ink);
        }
        let label = if muted {
            "Muted"
        } else if att {
            "ATT"
        } else {
            "Volume"
        };
        self.p.left(Area(168, 14, 80, 52), label, 19, t.text);
        let track = Area(254, 34, 280, 12);
        self.p.block(track, 6, t.track);
        if let Some(v) = level.filter(|&v| v > 0 && !muted) {
            let fill = i32::from(v) * 7;
            self.p.block(Area(track.0, track.1, fill, track.3), 6, ink);
        }
        let value = level.map_or_else(|| "—".into(), |v| format!("{v}"));
        self.p.label(Area(544, 14, 64, 52), &value, 30, ink);
    }
    fn phone(&mut self, m: &Panel, mode: Mode) {
        use avh_state::wireless::Signal;

        let t = self.p.t;
        let name = if mode == Mode::Apple {
            "Apple CarPlay"
        } else {
            "Android Auto"
        };
        let report = m.wireless_report();
        let view = report.view(mode);
        let warning = if t.contrast {
            t.text
        } else if t.night {
            0xffb4ab
        } else {
            0x992c22
        };
        let ink = match view.signal {
            Signal::Failed => warning,
            Signal::Ready | Signal::Waiting => t.key,
            Signal::Unknown => t.hint,
        };
        self.p.icon(Icon::Back, 135, 42, 26, t.key);
        self.add(
            Area(104, 10, 64, 64),
            if m.menu.current().is_some() {
                Act::Return
            } else {
                Act::Show(Page::Home)
            },
        );
        self.p.left(Area(178, 10, 454, 64), name, 28, t.text);
        if m.factory_home {
            self.text_action(Area(662, 10, 150, 64), "Pioneer", Act::Pioneer, false);
        }

        // The stock sink also sees a wireless AOA bridge as a USB device.
        // Only the controller's own permission can open the stock session.
        let session = m
            .connection
            .filter(|s| m.factory_home && s.active == Some(mode) && s.step == Step::Transport);
        let can_open = session.is_some_and(|s| s.allowed(mode));
        let pair = m.factory_home
            && m.connection.is_none_or(|s| s.active.is_none())
            && ((report == avh_state::wireless::Report::default() && mode == Mode::Android)
                || (report.state == avh_state::wireless::PAIR
                    && report.configured & mode.mask() != 0));
        let (title, advice) = if can_open {
            (
                "Session ready",
                "Open the session to continue on the receiver.",
            )
        } else if session.is_some() {
            (
                "Session blocked",
                "Finish any call or prompt, then check phone setup.",
            )
        } else if pair && report.state == avh_state::wireless::UNKNOWN {
            (
                "Connect your phone",
                "Use USB, or pair with wireless firmware and a Wi-Fi adapter.",
            )
        } else {
            (view.title, view.advice)
        };

        // Apply the accent to the message, leaving the two independent readings
        // legible even when a wireless error occurs during a wired session.
        let failed = !can_open && (session.is_some() || view.failed);
        let accent = if failed { warning } else { t.key };
        let source = if mode == Mode::Apple { 0 } else { 1 };
        self.p
            .block(Area(116, 92, 696, 116), 28, tint(accent, t.rail, 6));
        self.p.icon(Icon::Source(source), 166, 150, 40, accent);
        self.p.left(
            Area(210, 108, 584, 44),
            title,
            24,
            if failed { warning } else { t.text },
        );
        self.p.note(Area(210, 151, 580, 36), advice, 17);

        let service = m.connection.filter(|s| s.configured(mode));
        let (label, status, icon) = if m.factory_home {
            let status = match m.connection {
                // The stock Android Auto "phone name" can be a media title.
                _ if can_open => "Ready",
                _ if session.is_some() => "Blocked",
                Some(s) if s.active.is_some() && s.active != Some(mode) => "In use",
                _ => "No active session",
            };
            ("Projection", status, Icon::Display)
        } else {
            let status = match m.connection {
                None => "Offline",
                Some(s) if !s.configured(mode) => "Profile unavailable",
                Some(s) if s.active == Some(mode) => match s.step {
                    Step::Bluetooth => "Bluetooth authorized",
                    Step::AccessPoint => "Waiting for phone",
                    Step::Transport => "Phone link open",
                    Step::Failed => "Connection failed",
                    Step::Idle => "Idle",
                },
                Some(s) if !s.allowed(mode) => "Paused",
                Some(s)
                    if s.active.is_some() && s.active != Some(mode) && s.step != Step::Failed =>
                {
                    "In use"
                }
                Some(_) => "Accepting connections",
            };
            ("Receiver", status, Icon::Display)
        };
        for (i, (symbol, label, value, color, id)) in [
            (Icon::Wireless, "Wi-Fi", view.wifi, ink, "diagnostics"),
            (
                icon,
                label,
                status,
                if can_open { t.key } else { t.hint },
                "projection",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let area = Area(116, 219 + i as i32 * 74, 696, 74);
            let y = area.cy();
            self.p.icon(symbol, 155, y, 26, t.hint);
            self.p.left(Area(190, y - 24, 164, 48), label, 20, t.text);
            self.p.right(Area(354, y - 24, 398, 48), value, 18, color);
            if m.factory_home {
                self.p.icon(Icon::Next, 782, y, 24, t.hint);
                self.add(area, Act::OpenSourceSetting(id));
            }
        }
        self.p.block(Area(190, 293, 606, 1), 0, t.edge);

        if m.factory_home {
            let (caption, act) = if can_open {
                let id = if mode == Mode::Apple {
                    "carplay"
                } else {
                    "android"
                };
                ("Open session", Act::Menu(crate::menu::Command::Tap(id)))
            } else if pair {
                ("Pair phone", Act::OpenSourceSetting("bt_scan"))
            } else {
                ("Bluetooth", Act::OpenSourceSetting("bluetooth"))
            };
            let primary = Area(576, 382, 228, 72);
            self.p.block(Area(576, 390, 228, 56), 28, t.key);
            self.p.label(primary, caption, 18, t.on_key);
            self.add(primary, act);
            self.text_action(
                Area(372, 382, 184, 72),
                "Phone setup",
                Act::OpenSourceSetting("projection"),
                false,
            );
            if can_open || pair {
                self.text_action(
                    Area(122, 382, 188, 72),
                    "Bluetooth",
                    Act::OpenSourceSetting("bluetooth"),
                    false,
                );
            }
        } else if let Some(s) = service {
            self.p
                .left(Area(134, 390, 324, 64), "New connections", 19, t.text);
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
            );
        }
    }
}
