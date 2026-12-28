//! Replacement Home application for the display CPU. The board owns the layer,
//! RTC and storage. This application owns navigation, hit testing, rendering,
//! touch filtering and the settings profile. It needs no Linux process.
use crate::{
    menu::{Command, View},
    screen::Contact,
    ui::{Act, Frame, Page, Panel},
};
use alloc::{sync::Arc, vec::Vec};
use avh_state::{
    clock::Date,
    connection::{Mode, Status},
    Settings,
};
use core::sync::atomic::{AtomicU32, Ordering};

mod abi;
mod audio;
mod owner;
mod pixels;
#[cfg(test)]
mod tests;
pub use pixels::Format;

pub const PROFILE_MAX: usize = 65536;
pub const IMAGE_BYTES: usize = 840 * 480 * 3;
pub const FRAME: i32 = 1;
pub const PROFILE: i32 = 2;
pub const SOURCE: i32 = 4;
pub const POLICY: i32 = 8;
pub const LIGHT: i32 = 16;
pub const SOUND: i32 = 32;
pub const TRANSPORT: i32 = 64;
pub const QUERY: i32 = 128;
pub const INVALID: i32 = -1;
pub const STATE: i32 = -2;
pub const BUSY: i32 = -3;
pub const SPACE: i32 = -4;
pub const STALE: i32 = -5;
pub const BAD_PROFILE: i32 = -6;
pub type Reply<T> = Result<T, i32>;

/// The token is global to this boot, so an input queued before a stop/start
/// cannot commit a touch in a later session.
static NEXT: AtomicU32 = AtomicU32::new(1);
fn token() -> u32 {
    loop {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        if n != 0 {
            return n;
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Input {
    Down(u16, u16),
    Move(u16, u16),
    Up(u16, u16),
    Cancel,
    Home,
    Back,
    Eq,
    Sub,
    Light,
    Settings,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct StatusReport {
    pub focus: u32,
    pub revision: u32,
    pub frame: u32,
    pub source: u32,
    pub policy: u32,
    pub brightness: u32,
    pub dark: u32,
    pub night: u32,
    pub sound_revision: u32,
    pub page: u32,
    pub detail: u32,
    pub session: u32,
    pub item: u32,
    pub transport: u32,
    pub argument: u32,
}
pub struct Home {
    panel: Panel,
    frame: Option<Frame>,
    touch: Contact,
    pressed: Option<u32>,
    preview_visible: bool,
    local: u32,
    focus: u32,
    revision: u32,
    generation: u32,
    policy: u32,
    sound_revision: u32,
    session: u32,
    command: (u32, u32),
}
impl Home {
    pub fn start(profile: &[u8], local: u32, lights: Option<bool>) -> Reply<Self> {
        if profile.len() > PROFILE_MAX || Date::from_minutes(local).is_none() {
            return Err(INVALID);
        }
        let settings = if profile.is_empty() {
            Settings::default()
        } else {
            Settings::parse(profile).map_err(|_| BAD_PROFILE)?
        };
        let mut panel = Panel::new(settings);
        panel.receiver_build = true;
        panel.headlights = lights;
        let mut result = Self {
            panel,
            frame: None,
            touch: Contact::surface(),
            pressed: None,
            preview_visible: false,
            local,
            focus: 0,
            revision: token(),
            generation: 0,
            policy: 0,
            sound_revision: token(),
            session: 0,
            command: (0, 0),
        };
        result.environment();
        Ok(result)
    }
    pub fn status(&self) -> StatusReport {
        let s = &self.panel.settings;
        StatusReport {
            focus: self.focus,
            session: self.session,
            item: self.panel.now.map_or(0, |v| v.item),
            transport: self.command.0,
            argument: self.command.1,
            revision: self.revision,
            frame: self.generation,
            source: s.mixer.active_source().into(),
            policy: self.policy,
            brightness: self.panel.light_request().into(),
            dark: u32::from(self.panel.dark()),
            night: u32::from(s.mixer.night()),
            sound_revision: self.sound_revision,
            detail: match (self.panel.page, self.panel.menu.current()) {
                (Page::Settings, Some(View::Leaf(id))) => avh_state::catalog::pages()
                    .position(|p| p.id == id)
                    .map_or(0, |i| 1 + i as u32),
                _ => 0,
            },
            page: match self.panel.page {
                Page::Home => 0,
                Page::Eq => 1,
                Page::Sub => 2,
                Page::Light => 3,
                Page::Settings => 4,
                Page::Phone(Mode::Apple) => 5,
                Page::Phone(Mode::Android) => 6,
                Page::Player => 7,
            },
        }
    }
    /// Read catalog controls as signed values. A complete set must be read
    /// against one revision. Status rows and action buttons have no setting.
    pub fn setting(&self, revision: u32, key: &str) -> Reply<i16> {
        use avh_state::catalog::{item, Kind};
        if revision != self.revision {
            return Err(STALE);
        }
        if key == "contrast" {
            return Ok(i16::from(self.panel.settings.contrast));
        }
        let row = item(key).ok_or(INVALID)?;
        if !matches!(row.kind, Kind::Toggle | Kind::Range | Kind::Choice) {
            return Err(INVALID);
        }
        let value =
            Date::on_receiver(self.local, || self.panel.settings.value(key)).ok_or(STATE)?;
        if !row.valid(value) {
            return Err(INVALID);
        }
        Ok(value)
    }
    pub fn snapshot(&self) -> Reply<Vec<u8>> {
        let b = self.panel.settings.encode().map_err(|_| BAD_PROFILE)?;
        if b.len() > PROFILE_MAX {
            return Err(SPACE);
        }
        Ok(b)
    }
    fn require(&self, focus: u32) -> Reply<()> {
        if focus == 0 || focus != self.focus {
            return Err(STALE);
        }
        Ok(())
    }
    fn paint(&mut self) -> i32 {
        if self.focus == 0 {
            return 0;
        }
        // Drop the previous offscreen surface before allocating the next.
        self.frame = None;
        self.preview_visible = self.touch.preview().is_some();
        self.frame = Date::on_receiver(self.local, || self.panel.preview(self.touch.preview()));
        self.generation = token();
        FRAME
    }
    fn cancel(&mut self) {
        self.touch = Contact::surface();
        self.pressed = None;
    }
    pub fn acquire(&mut self) -> Reply<i32> {
        if self.focus != 0 {
            return Err(STATE);
        }
        self.cancel();
        self.focus = token();
        let query = self.new_session();
        Ok(self.paint() | LIGHT | query)
    }
    pub fn release(&mut self, focus: u32) -> Reply<i32> {
        self.require(focus)?;
        self.focus = 0;
        self.generation = 0;
        self.preview_visible = false;
        self.frame = None;
        self.policy = 0;
        self.panel.reported_light = None;
        self.panel.refresh_millihz = None;
        self.panel.connection = None;
        self.session = 0;
        self.command = (0, 0);
        self.panel.now = None;
        self.cancel();
        Ok(0)
    }
    fn new_session(&mut self) -> i32 {
        self.panel.now = None;
        self.command = (0, 0);
        let source = self.panel.settings.mixer.active_source();
        if source >= 2 && self.panel.source_enabled(source) && self.focus != 0 {
            self.session = token();
            QUERY
        } else {
            self.session = 0;
            0
        }
    }
    /// Late status for a previous selection, even the same source, must not
    /// change the meaning of a finger already down on the new controls.
    pub fn playback(&mut self, focus: u32, report: crate::media::Now) -> Reply<i32> {
        self.require(focus)?;
        if self.session == 0
            || self.session != report.session
            || report.source != u32::from(self.panel.settings.mixer.active_source())
        {
            return Err(STALE);
        }
        if !report.valid() {
            return Err(INVALID);
        }
        self.command = (0, 0);
        if self.panel.now == Some(report) {
            return Ok(0);
        }
        let stable = self.panel.now.is_some_and(|old| old.same_controls(&report));
        self.panel.now = Some(report);
        if self.panel.page != Page::Player {
            return Ok(0);
        }
        if !stable {
            self.cancel();
        }
        Ok(self.paint())
    }
    fn environment(&mut self) {
        self.panel.sync_illumination();
        self.panel.settings.schedule((self.local % 1440) as i16);
        self.panel.sunlight &= self.panel.can_use_sunlight();
    }
    pub fn display(&mut self, focus: u32, light: u32, millihz: u32) -> Reply<i32> {
        self.require(focus)?;
        let actual = match light {
            0..=100 => Some(light as u8),
            u32::MAX => None,
            _ => return Err(INVALID),
        };
        let hz = match millihz {
            0 => None,
            1..=1000000 => Some(millihz),
            _ => return Err(INVALID),
        };
        let repaint = match self.panel.page {
            Page::Light => actual != self.panel.reported_light,
            Page::Settings if self.panel.menu.current() == Some(View::Leaf("screen")) => {
                hz != self.panel.refresh_millihz
            }
            _ => false,
        };
        self.panel.reported_light = actual;
        self.panel.refresh_millihz = hz;
        Ok(if repaint { self.paint() } else { 0 })
    }
    fn changes(&mut self, old: &Settings) -> i32 {
        let new = &self.panel.settings;
        if new == old {
            return 0;
        }
        self.revision = token();
        let mut effects = PROFILE;
        if new.request() != old.request() || new.mixer.night() != old.mixer.night() {
            effects |= LIGHT;
        }
        if audio::changed(new, old) {
            self.sound_revision = token();
            effects |= SOUND;
        }
        effects
    }
    pub fn clock(&mut self, local: u32, lights: Option<bool>) -> Reply<i32> {
        if Date::from_minutes(local).is_none() {
            return Err(INVALID);
        }
        let minute_change = self.local != local;
        if !minute_change && lights == self.panel.headlights {
            return Ok(0);
        }
        let was_sun = self.panel.sunlight;
        let could_use_sun = self.panel.can_use_sunlight();
        self.local = local;
        self.panel.headlights = lights;
        let was = self.panel.settings.clone();
        self.environment();
        let mut flags = self.changes(&was);
        if was_sun != self.panel.sunlight {
            flags |= LIGHT;
        }
        if flags != 0
            || minute_change && self.panel.clock_visible()
            || self.panel.page == Page::Light && could_use_sun != self.panel.can_use_sunlight()
        {
            flags |= self.paint();
        }
        Ok(flags)
    }
    pub fn phone(&mut self, status: Option<Status>) -> i32 {
        self.policy = 0;
        if self.panel.connection == status {
            return 0;
        }
        self.panel.connection = status;
        if matches!(self.panel.page, Page::Phone(_)) {
            self.cancel();
            return self.paint();
        }
        0
    }
    pub fn wallpaper(&mut self, rgb: &[u8]) -> Reply<i32> {
        if !rgb.is_empty() && rgb.len() != IMAGE_BYTES {
            return Err(INVALID);
        }
        self.panel.wallpaper = None;
        if !rgb.is_empty() {
            self.panel.wallpaper = Some(Arc::from(rgb));
        }
        Ok(self.paint())
    }
    fn back(&self) -> Act {
        match self.panel.page {
            Page::Settings if self.panel.menu.current().is_some() => Act::Menu(Command::Back),
            Page::Eq if self.panel.fine => Act::Detail(false),
            Page::Eq | Page::Light | Page::Sub | Page::Phone(_)
                if self.panel.menu.current().is_some() =>
            {
                Act::Return
            }
            _ => Act::Show(Page::Home),
        }
    }
    fn apply(&mut self, act: Act, x: i32, y: i32) -> i32 {
        let was_sun = self.panel.sunlight;
        let before = self.panel.settings.clone();
        let select = match act {
            Act::Source(_) => !self.panel.arranging,
            Act::Menu(Command::Tap("carplay" | "android")) => true,
            _ => false,
        };
        self.command = (0, 0);
        let mut flags = 0;
        if let (Act::Media(control), Some(report)) = (act, &self.panel.now) {
            if let Some(req) = report.command(control, x) {
                self.command = req;
                flags |= TRANSPORT;
            }
        }
        let change =
            Date::on_receiver(self.local, || self.panel.apply_position(act, x, y)).flatten();
        let active = self.panel.settings.mixer.active_source();
        if select && matches!(self.panel.page, Page::Player | Page::Phone(_)) {
            self.new_session();
            flags |= SOURCE;
        } else if active != before.mixer.active_source()
            || (active >= 2 && (self.session != 0) != self.panel.source_enabled(active))
        {
            flags |= self.new_session();
        }
        if let Some((mode, allow)) = change {
            self.policy = match mode {
                Mode::Apple => 1,
                Mode::Android => 2,
            } | (u32::from(allow) << 8);
            flags |= POLICY;
        }
        self.environment();
        if was_sun != self.panel.sunlight {
            flags |= LIGHT;
        }
        flags | self.changes(&before) | self.paint()
    }
    /// Logical media keys routed by the owner (front panel or steering).
    /// Keep tuning active even while another app page has the user's focus.
    pub fn media_key(&mut self, focus: u32, key: u32, session: u32, item: u32) -> Reply<i32> {
        use crate::media::{Transport::*, PLAYING};
        self.require(focus)?;
        let action = match key {
            18..=20 => {
                let now = self.panel.now.as_ref().ok_or(STALE)?;
                if session == 0 || now.session != session || item == 0 || now.item != item {
                    return Err(STALE);
                }
                let request = match (now.source, key) {
                    (3, 18) => ScanDown,
                    (3, 20) => ScanUp,
                    (_, 18) => Previous,
                    (_, 19) if now.state == PLAYING => Pause,
                    (_, 19) => Play,
                    _ => Next,
                };
                if now.command(request, 0).is_none() {
                    return Ok(0);
                }
                Act::Media(request)
            }
            21..=23 if session != 0 || item != 0 => return Err(INVALID),
            21 => Act::Level(-1),
            22 => Act::Level(1),
            23 => Act::Menu(Command::Tap("monitor_mute")),
            _ => return Err(INVALID),
        };
        self.cancel();
        Ok(self.apply(action, 0, 0))
    }
    pub fn input(&mut self, focus: u32, event: Input, ms: u32) -> Reply<i32> {
        self.require(focus)?;
        use Input::*;
        let (x, y) = match event {
            Down(x, y) | Move(x, y) | Up(x, y) => (x, y),
            Cancel => {
                let repaint = self.preview_visible;
                self.cancel();
                return Ok(if repaint { self.paint() } else { 0 });
            }
            key => {
                let action = match key {
                    Home => Act::Show(Page::Home),
                    Back => self.back(),
                    Eq => Act::Show(Page::Eq),
                    Sub => Act::Show(Page::Sub),
                    Light => Act::Show(Page::Light),
                    Settings => Act::Show(Page::Settings),
                    _ => return Err(INVALID),
                };
                self.cancel();
                return Ok(self.apply(action, 0, 0));
            }
        };
        if x >= 840 || y >= 480 {
            self.cancel();
            return Err(INVALID);
        }
        if matches!(event, Down(..)) != self.pressed.is_none()
            || self.pressed.is_some_and(|at| ms.wrapping_sub(at) > 3000)
        {
            self.cancel();
            return Err(STATE);
        }
        self.pressed = if matches!(event, Up(..)) {
            None
        } else {
            Some(ms)
        };
        let raw = self.panel.page == Page::Settings && self.panel.menu.calibrating();
        self.touch.configure(&self.panel.settings, raw);
        let last = self.touch.preview();
        let commit = self.touch.point_at(
            x,
            y,
            self.pressed.is_some(),
            self.frame.as_ref().ok_or(STATE)?,
            ms,
        );
        if let Some((act, x)) = commit {
            return Ok(self.apply(act, x, self.touch.last_y()));
        }
        Ok(if self.touch.preview() != last {
            self.paint()
        } else {
            0
        })
    }
    pub fn copy_frame(
        &self,
        focus: u32,
        generation: u32,
        dst: &mut [u8],
        stride: usize,
        format: Format,
    ) -> Reply<()> {
        self.require(focus)?;
        if self.generation != generation {
            return Err(STALE);
        }
        let pixels = self.frame.as_ref().ok_or(STATE)?.p.pixels.data();
        pixels::write(pixels, dst, stride, format)
    }
}
