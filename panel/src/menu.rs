//! Touch settings, shared with the offline preview through state/pages.json.
//! Native mode distinguishes session preferences from edits sent to Pioneer.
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
// Row order matches the native valid and editable mask bits.
const TONE_ROWS: [Id; 4] = ["boost", "loudness", "leveler", "retriever"];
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
pub(crate) const STAGE_UI_READY: u8 = 1 << 0;
pub(crate) const STAGE_UI_EDITABLE: u8 = 1 << 1;
pub(crate) const STAGE_UI_FADER_AVAIL: u8 = 1 << 2;
pub(crate) const STAGE_UI_HAS_BALANCE: u8 = 1 << 3;
pub(crate) const STAGE_UI_HAS_FADER: u8 = 1 << 4;
pub(crate) const STAGE_UI_BAL_OOR: u8 = 1 << 5;
pub(crate) const STAGE_UI_FAD_OOR: u8 = 1 << 6;
pub(crate) const STAGE_UI_REAR_SUB: u8 = 1 << 7;

pub(crate) fn stage_balance_editable(flags: u8) -> bool {
    (flags & (STAGE_UI_READY | STAGE_UI_EDITABLE)) == (STAGE_UI_READY | STAGE_UI_EDITABLE)
        && (flags & STAGE_UI_BAL_OOR) == 0
}
pub(crate) fn stage_fader_editable(flags: u8) -> bool {
    (flags & (STAGE_UI_READY | STAGE_UI_EDITABLE | STAGE_UI_FADER_AVAIL))
        == (STAGE_UI_READY | STAGE_UI_EDITABLE | STAGE_UI_FADER_AVAIL)
        && (flags & STAGE_UI_FAD_OOR) == 0
}
pub(crate) fn stage_center_editable(flags: u8) -> bool {
    (flags & (STAGE_UI_READY | STAGE_UI_EDITABLE)) == (STAGE_UI_READY | STAGE_UI_EDITABLE)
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
        self.page == Page::Home
            && !self.arranging
            && !self.time_unset
            && self.settings.value("clock") != 0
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
    fn tone_blocked(&self, id: &str) -> Option<&'static str> {
        if !self.factory_home {
            return None;
        }
        let bit = 1 << TONE_ROWS.iter().position(|&row| row == id)?;
        if self.native_tone_valid & bit == 0 {
            Some("Unavailable")
        } else if self.native_tone_editable & bit == 0 {
            Some("Locked by Pioneer")
        } else {
            None
        }
    }
    // The receiver checks both value changes and explicit intent. Keep the
    // placeholder stable and suppress the slope request together.
    pub(crate) fn preserve_native_slope(&self, cmd: Command) -> bool {
        self.factory_home
            && matches!(
                cmd,
                Command::Confirm("load_audio" | "reset_audio" | "reset_all")
            )
            && (!self.native_slope_known
                || (cmd == Command::Confirm("load_audio") && !self.native_saved_slope_known))
    }
    pub fn menu_action(&mut self, cmd: Command, x: i32) {
        use Command::*;
        // A press or an open choice list may predate a change in receiver state.
        if let Tap(id)
        | Delta(id, _)
        | Slide(id)
        | Choose(id, _)
        | Open(View::Choices(id))
        | AcceptCode(id) = cmd
        {
            if self.tone_blocked(id).is_some() {
                return;
            }
        }
        let preserve_slope = self.preserve_native_slope(cmd);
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
                if self.time_unset
                    && matches!(
                        id,
                        "time_year" | "time_month" | "time_day" | "time_hour" | "time_min"
                    )
                {
                    return;
                }
                if self.factory_home
                    && ((id == "balance" && !stage_balance_editable(self.native_stage))
                        || (id == "fader" && !stage_fader_editable(self.native_stage)))
                {
                    return;
                }
                let r = item(id).unwrap();
                s.set(id, s.value(id) + d * r.step);
            }
            Slide(id) => {
                if self.time_unset
                    && matches!(
                        id,
                        "time_year" | "time_month" | "time_day" | "time_hour" | "time_min"
                    )
                {
                    return;
                }
                if self.factory_home
                    && ((id == "balance" && !stage_balance_editable(self.native_stage))
                        || (id == "fader" && !stage_fader_editable(self.native_stage)))
                {
                    return;
                }
                let r = item(id).unwrap();
                let (left, right) = extent(id);
                let steps = i32::from((s.time_limit(id, r.max) - r.min) / r.step);
                let at = ((x - left).clamp(0, right - left) * steps + (right - left) / 2)
                    / (right - left);
                s.set(id, r.min + at as i16 * r.step);
            }
            Choose(id, index) => {
                if self.factory_home
                    && self.time_unset
                    && ((id == "trigger" && index == 1)
                        || matches!(id, "clock" | "date_order" | "clock_style"))
                {
                    return;
                }
                match id {
                    "recipe" => {
                        s.mixer.recipe(index as usize);
                        self.page = Page::Eq;
                        self.fine = false;
                    }
                    "slot" => s.mixer.select_slot(index as usize),
                    "lp_order" if self.factory_home => {
                        if s.set(id, index) {
                            self.native_slope_known = true;
                        }
                    }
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
                        if self.factory_home {
                            if !stage_center_editable(self.native_stage) {
                                return;
                            }
                            s.details.remove("balance");
                            if (self.native_stage & STAGE_UI_FADER_AVAIL) != 0 {
                                s.details.remove("fader");
                            }
                            s.details.remove("seat");
                            s.details.remove("space");
                        } else {
                            for k in ["balance", "fader", "seat", "space"] {
                                s.details.remove(k);
                            }
                        }
                    }
                    "contrast" => s.contrast = !s.contrast,
                    "sync_clock" => {
                        if !self.time_unset {
                            s.sync_clock();
                        }
                    }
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
                    "save_audio" if !s.has_sound() => {
                        s.save_sound();
                        self.native_saved_slope_known = self.native_slope_known;
                    }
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
                // These controls are driven by Pioneer, independent of local presets.
                let live = (self.factory_home
                    && matches!(id, "load_audio" | "reset_audio" | "reset_all"))
                .then(|| {
                    let stage = ["balance", "fader"].map(|key| s.value(key));
                    let slope = preserve_slope.then(|| s.value("lp_order"));
                    (TONE_ROWS.map(|key| s.value(key)), stage, slope)
                });
                match id {
                    "save_audio" => {
                        s.save_sound();
                        self.native_saved_slope_known = self.native_slope_known;
                    }
                    "load_audio" => {
                        s.load_sound();
                    }
                    "reset_audio" => s.reset_sound(),
                    "reset_screen" => s.clear_display(),
                    "reset_picture" => s.clear_picture(),
                    "reset_all" => {
                        *s = Default::default();
                        self.native_saved_slope_known = false;
                        self.menu = Menu::default();
                        self.fine = false;
                    }
                    _ => (),
                }
                if let Some((tone, [balance, fader], slope)) = live {
                    for (key, value) in TONE_ROWS.into_iter().zip(tone) {
                        s.set(key, value);
                    }
                    s.set("balance", balance);
                    s.set("fader", fader);
                    if let Some(value) = slope {
                        s.set("lp_order", value);
                    }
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
        if !self.time_unset {
            s.schedule(minutes());
        }
        self.sync_illumination();
    }
}

fn native_note(id: &str, m: &Panel) -> Option<&'static str> {
    Some(match id {
        "eq" => "EQ sends to Pioneer on edit. Presets are not saved by Material.",
        "stage" => {
            let st = m.native_stage;
            if (st & STAGE_UI_READY) == 0 {
                "Waiting for Pioneer stage state."
            } else if (st & STAGE_UI_EDITABLE) == 0 {
                "Stage locked by Pioneer right now."
            } else if (st & STAGE_UI_FADER_AVAIL) == 0 {
                if (st & STAGE_UI_REAR_SUB) != 0 {
                    "Balance edits go to Pioneer. Rear sub mode disables the fader."
                } else {
                    "Balance edits go to Pioneer. Network mode disables the fader."
                }
            } else if (st & (STAGE_UI_BAL_OOR | STAGE_UI_FAD_OOR)) != 0 {
                "Pioneer stage exceeds ±15. Center resets permitted axes."
            } else {
                "Balance and fader edits go to Pioneer. Center also resets local settings."
            }
        }
        "tone" if m.native_tone_valid & m.native_tone_editable & 0x0f == 0 => {
            "Pioneer tone controls are unavailable. Preamp is local to this session."
        }
        "tone" => "Enabled tone edits go to Pioneer. Preamp is local to this session.",
        "sources" => "Local source trim values only. Not sent to Pioneer DSP.",
        "profiles" => "In-memory copy only. Loading may send EQ and sub updates to Pioneer.",
        "other_levels" => "Local trim values only. AM, Disc and AV controls use Pioneer.",
        "volume" => "Local level only. Use Pioneer for amplifier volume and mute.",
        "atmos" => "Local mix preview only. These settings do not change audio playback.",
        "stereo" => "Local stereo settings only. Not sent to Pioneer DSP.",
        "formats" => "USB phone audio is stereo. Material does not decode Atmos or mix channels.",
        "speakers" => "Local speaker levels only. Use Subwoofer for live sub level.",
        "timing" => "Local delay calculation only. Not sent to Pioneer DSP.",
        "distances" => "Local distances (cm) only. Not sent to Pioneer DSP.",
        "delayview" => "Calculated from local distances. Not sent to Pioneer DSP.",
        "measure" => {
            "Mic position is local. Run Auto EQ in Pioneer while parked with the Pioneer mic."
        }
        "filters" if !m.settings.mixer.sub() => {
            "Turn the subwoofer on for live cutoff and slope edits. High-pass settings are local."
        }
        "filters" => "Sub cutoff and slope edits go to Pioneer. High-pass settings are local.",
        "speaker_output" => "Preview only. Changing speaker mode on the unit requires a reset.",
        "autoeq" => {
            "Use Pioneer for measurement and results. Park first and connect the Pioneer mic."
        }
        "network" => "Preview only. Never drives individual tweeters without hardware.",
        "brightness" if m.time_unset => {
            "Dimmer requests apply on edit; not saved. Schedule needs valid clock."
        }
        "brightness" => "Dimmer requests apply on edit; not saved. Schedule uses Material clock.",
        "picture" => "Local preview strip only. Not sent to video hardware.",
        "source_picture" => {
            "Picture adjustments are local. Dimmer edits or resets may change Pioneer brightness."
        }
        "theme" => "Theme, accent and Home clock apply now. Not saved across reboot.",
        "touch" => "Touch filter and calibration apply now. Not saved across reboot.",
        "screen" => "The panel shows 800 × 480 pixels. Screen fit is a local preference.",
        "keys" => "Local color preview only. Physical keys use Pioneer settings.",
        "wallpaper" => "Background tint and clock style apply now. Image import is unavailable.",
        "projection" => {
            "Phone projection uses USB. Local preferences do not change Pioneer settings."
        }
        "bluetooth" => {
            "Auto connect and visibility are local preferences. Pair devices in Pioneer."
        }
        "calls" => "Local preference only. Phone calls use Pioneer.",
        "device" => "Phone projection uses USB. Check Pioneer for Bluetooth device details.",
        "paired" => "Pair, connect and remove Bluetooth devices in Pioneer.",
        "pairing" => "Switches are local preferences. Pair and enter the PIN in Pioneer.",
        "bt_clear" => "Manage Bluetooth memory in Pioneer. Material cannot erase registrations.",
        "guidance" => "Local preference only. Guidance mix requires Pioneer.",
        "input" => "Source toggles apply locally. Tap a source on Home to switch in Pioneer.",
        "radio" => "Tuner preferences are local. Tap Radio on Home to open Pioneer’s tuner.",
        "rds" => "Local preference only. RDS uses Pioneer’s tuner.",
        "mix" => "Local preference only. MIXTRAX uses Pioneer.",
        "flash" => "Local preference only. Flash effects use Pioneer.",
        "interrupt" => "Local preference only. Interrupts use Pioneer.",
        "stations" => "Station presets use Pioneer. Tap Radio on Home to open the tuner.",
        "rear" => "Local preference only. No changes to reverse trigger or polarity.",
        "guide" | "camera_view" | "parent" | "licence" => return None,
        "signal" => "Local preference only. Video signals use Pioneer.",
        "dvd" => "Local preference only. Disc playback uses Pioneer.",
        "languages" => "Local preference only. Disc languages use Pioneer.",
        "photos" => "Local preference only. Photo playback uses Pioneer.",
        "codes" => "Local four-digit codes only. Disc player uses Pioneer.",
        "general" => "Local preference only. System options use Pioneer.",
        "wheel" => "Local preference only. Steering controls use Pioneer.",
        "info" => {
            "Check the installed version in Pioneer. Material settings last for this session."
        }
        "update" => {
            "Material cannot install or recover firmware. Use Pioneer for official updates."
        }
        "reset" => "Resetting Material may change Pioneer brightness, EQ or subwoofer settings.",
        "date_time" if m.time_unset => "No valid receiver clock. Use Pioneer to check unit time.",
        "date_time" => "Reads receiver clock. Time edits offset Material only, not Pioneer.",
        "set_clock" if m.time_unset => "No valid receiver clock. Set date and time in Pioneer.",
        "set_clock" => "Adjusts Material’s clock offset only. Pioneer’s RTC is unchanged.",
        "keyboard_lang" => "Local preference only. AppRadio uses Pioneer.",
        "wheel_learn" => {
            "Adapter choice is local. Use Pioneer to assign steering controls while parked."
        }
        _ => return None,
    })
}

impl Frame {
    fn cmd(&mut self, r: Area, cmd: Command) {
        self.add(r, Act::Menu(cmd))
    }
    fn header(&mut self, title: &str, back: bool, native: bool) {
        let t = self.p.t;
        if back {
            if native {
                self.p.dot(132, 39, 22., t.rail);
            }
            self.p.icon(Icon::Back, 132, 39, 25, t.key);
            self.cmd(Area(102, 8, 62, 62), Command::Back);
        }
        let x = if back { 170 } else { 116 };
        let end = if native && !back { 310 } else { 724 };
        self.p
            .text(Area(x, 7, end - x, 64), title, 27, t.text, false, false);
        if native && !back {
            self.p
                .note(Area(316, 14, 336, 50), "Material 07 · Not saved", 16);
            let r = Area(662, 10, 150, 60);
            self.p.block(Area(r.0, r.cy() - 24, r.2, 48), 24, t.shade);
            self.p.icon(Icon::Back, r.0 + 24, r.cy(), 22, t.on_shade);
            self.p.label(
                Area(r.0 + 38, r.1, r.2 - 46, r.3),
                "Pioneer",
                18,
                t.on_shade,
            );
            self.add(r, Act::Pioneer);
        }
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
        self.header(&item(id).unwrap().label, true, m.factory_home);
        let mut entries = if m.receiver_build && id == "atmos_mode" {
            vec!["Multichannel", "Stereo only"]
        } else {
            options(id)
        };
        if m.factory_home && matches!(id, "home_background" | "av_background") && entries.len() > 3
        {
            entries.pop();
        }
        if id == "seat" && m.settings.value("speaker_mode") == 1 {
            entries.pop();
        }
        let selected = match id {
            "recipe" => -1,
            "lp_order" if m.factory_home && !m.native_slope_known => -1,
            "slot" => m.settings.mixer.slot() as i16,
            _ => m.settings.value(id),
        };
        let h = (388 / entries.len().div_ceil(2) as i32).min(93);
        let t = self.p.t;
        let tone_block = m.tone_blocked(id);
        let time_choices_disabled =
            m.factory_home && m.time_unset && matches!(id, "clock" | "date_order" | "clock_style");
        for (i, name) in entries.iter().enumerate() {
            let r = Area(116 + 360 * (i % 2) as i32, 78 + h * (i / 2) as i32, 336, h);
            let disabled = tone_block.is_some()
                || time_choices_disabled
                || (m.factory_home && m.time_unset && id == "trigger" && i == 1);
            let on = selected == i as i16 && !disabled;
            if on {
                self.p.block(Area(r.0, r.1 + 3, r.2, r.3 - 6), 16, t.shade);
                self.p.icon(Icon::Check, r.0 + 300, r.cy(), 24, t.on_shade);
            }
            let text = if m.factory_home && m.time_unset && id == "trigger" && i == 1 {
                "Schedule · No clock"
            } else if m.factory_home && id == "picture_source" && i == 0 {
                "Follow local selection"
            } else {
                name
            };
            self.p.left(
                Area(r.0 + 16, r.1, 268, r.3),
                text,
                18,
                if disabled {
                    t.hint
                } else if on {
                    t.on_shade
                } else {
                    t.text
                },
            );
            if !disabled {
                self.cmd(r, Command::Choose(id, i as i16));
            }
        }
        if m.factory_home && id == "lp_order" && !m.native_slope_known {
            self.p.note(
                Area(116, 428, 696, 39),
                if m.settings.mixer.sub() {
                    "Pioneer slope is unknown or unlisted. Choose a value to request a change."
                } else {
                    "Pioneer slope is unknown or unlisted. Turn the subwoofer on for live edits."
                },
                15,
            );
        } else if let Some(reason) = tone_block {
            self.p.note(Area(116, 428, 696, 39), reason, 15);
        } else if time_choices_disabled {
            self.p.note(
                Area(116, 428, 696, 39),
                "No valid receiver clock. These options require valid time.",
                15,
            );
        }
    }
    fn row(&mut self, m: &Panel, r: &'static Row, b: Area) {
        let t = self.p.t;
        let s = &m.settings;
        let id = r.id.as_str();
        let v = s.value(id);
        let y = b.cy();
        let label = match id {
            "balance" if m.factory_home => "Balance (Pioneer)",
            "fader" if m.factory_home => "Fader (Pioneer)",
            "center"
                if m.factory_home
                    && stage_center_editable(m.native_stage)
                    && (m.native_stage & STAGE_UI_FADER_AVAIL) == 0 =>
            {
                "Center balance"
            }
            "preamp" if m.factory_home => "Preamp (local)",
            "seat" if m.factory_home => "Listening position (local)",
            "space" if m.factory_home => "Stereo ambience (local)",
            "subwoofer" if m.factory_home && m.menu.current() == Some(View::Leaf("filters")) => {
                "Subwoofer cutoff & phase"
            }
            "frame_rate" if m.factory_home => "CarPlay frame rate",
            "resolution" if m.factory_home => "CarPlay resolution",
            "firmware" if m.factory_home => "Reference firmware (India)",
            "bt_name" if m.factory_home => "Receiver model",
            "side" if m.factory_home => "Driver position (local)",
            "aa_launch" if m.factory_home => "Android Auto auto-launch (local)",
            "sync_clock" if m.factory_home => "Use receiver clock",
            "atmos_mode" if m.factory_home => "Dolby Atmos",
            "joc_layout" if m.factory_home => "Mix layout (local)",
            "center_db" if m.factory_home => "Center mix",
            "height_db" if m.factory_home => "Height mix",
            "surround_db" if m.factory_home => "Surround mix",
            "atmos_mode" if m.receiver_build => "Decoded input",
            "raw_joc" if m.receiver_build => "Multichannel input",
            _ if s.value("speaker_mode") == 1 => match id {
                "gain0" | "dist0" | "lag0" => "High left",
                "gain1" | "dist1" | "lag1" => "High right",
                "gain2" | "dist2" | "lag2" => "Mid left",
                "gain3" | "dist3" | "lag3" => "Mid right",
                _ => r.label.as_str(),
            },
            _ => r.label.as_str(),
        };
        let blocked = match id {
            "atmos_mode" if m.factory_home => Some("No Atmos decoder"),
            "time_year" | "time_month" | "time_day" | "time_hour" | "time_min" | "sync_clock"
                if m.time_unset =>
            {
                Some("No valid clock")
            }
            "clock" | "date_order" | "clock_style" | "sunset" | "sunrise"
                if m.factory_home && m.time_unset =>
            {
                Some("No valid clock")
            }
            "clock_style" if m.factory_home && s.value("clock") == 0 => Some("Home clock off"),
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
            "balance" if m.factory_home => {
                let st = m.native_stage;
                if (st & STAGE_UI_READY) == 0 {
                    Some("Waiting for unit")
                } else if (st & STAGE_UI_EDITABLE) == 0 {
                    Some("Unavailable now")
                } else if (st & STAGE_UI_BAL_OOR) != 0 {
                    Some("Outside ±15 range")
                } else {
                    None
                }
            }
            "fader" if m.factory_home => {
                let st = m.native_stage;
                if (st & STAGE_UI_READY) == 0 {
                    Some("Waiting for unit")
                } else if (st & STAGE_UI_EDITABLE) == 0 {
                    Some("Unavailable now")
                } else if (st & STAGE_UI_FADER_AVAIL) == 0 {
                    Some(if (st & STAGE_UI_REAR_SUB) != 0 {
                        "Rear sub mode"
                    } else {
                        "Standard mode only"
                    })
                } else if (st & STAGE_UI_FAD_OOR) != 0 {
                    Some("Outside ±15 range")
                } else {
                    None
                }
            }
            "center" if m.factory_home => {
                let st = m.native_stage;
                if (st & STAGE_UI_READY) == 0 {
                    Some("Waiting for unit")
                } else if (st & STAGE_UI_EDITABLE) == 0 {
                    Some("Unavailable now")
                } else {
                    None
                }
            }
            "rear_output" | "fader" if s.value("speaker_mode") == 1 => Some("Standard mode only"),
            _ => m.tone_blocked(id),
        };
        if let Some(reason) = blocked {
            self.p.left(Area(122, y - 25, 365, 50), label, 18, t.hint);
            if m.factory_home {
                let span = (reason.chars().count() as i32 * 9 + 16).min(230);
                self.p.text(
                    Area(805 - span, y - 25, span, 50),
                    reason,
                    16,
                    t.hint,
                    false,
                    true,
                );
            } else {
                self.p.label(Area(575, y - 25, 230, 50), reason, 16, t.hint);
            }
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
                if m.factory_home && live {
                    self.p.dot(x, y, 20., t.rail);
                }
                self.p.icon(i, x, y, 24, if live { t.key } else { t.edge });
                if live {
                    self.cmd(Area(x - 28, y - 28, 56, 56), Command::Delta(id, d))
                }
            }
            let right_edge = if m.factory_home { 814 } else { 820 };
            self.p.label(
                Area(z + 62, y - 23, right_edge - z - 62, 46),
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
        let actual = m.menu_readout(r, v);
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

impl Panel {
    pub(crate) fn menu_readout(&self, r: &Row, v: i16) -> String {
        let s = &self.settings;
        let id = r.id.as_str();
        match id {
            "lp_order" if self.factory_home && !self.native_slope_known => {
                "Unknown or unlisted".into()
            }
            "installed" if self.factory_home => "Material 07".into(),
            "installed" if self.receiver_build => "Material 06".into(),
            "lcd" if self.factory_home => self.refresh_millihz.map_or_else(
                || "Unknown".into(),
                |hz| format!("{}.{:03} Hz", hz / 1000, hz % 1000),
            ),
            "lcd" if self.receiver_build => self.refresh_millihz.map_or_else(
                || "Unverified".into(),
                |hz| format!("{}.{:03} Hz", hz / 1000, hz % 1000),
            ),
            "frame_rate" | "resolution" if self.factory_home => "Not measured".into(),
            "firmware" if self.factory_home => r.caption.clone(),
            "update" if self.factory_home => "Information only".into(),
            "custom_ready" if self.factory_home => "Not supported".into(),
            "firmware" if self.receiver_build => "8.11 reference".into(),
            "raw_joc" if self.factory_home => "No Atmos decoder".into(),
            "raw_joc" if self.receiver_build => "Decoded PCM".into(),
            "cabin_route" | "height_route" if self.factory_home => "Settings only".into(),
            "cabin_route" if self.receiver_build => "4.1 or stereo".into(),
            "cp_fmt" | "aa_fmt" if self.factory_home => "Stereo only (2ch)".into(),
            "cp_fmt" | "aa_fmt" if self.receiver_build => "Unverified".into(),
            "atmos_mode" if self.receiver_build && v == 0 => "Multichannel".into(),
            "snapshot" if self.factory_home => match s.sound_status() {
                "Saved" => "Session copy".into(),
                "Changes since save" => "Unsaved edits".into(),
                other => other.into(),
            },
            "snapshot" => s.sound_status().into(),
            "wallpaper_input" if self.factory_home => "Not supported".into(),
            "wallpaper_input" if self.wallpaper.is_some() => "Loaded locally".into(),
            "home_background" | "av_background" if v == 3 && self.wallpaper.is_none() => {
                "Select image first".into()
            }
            "local_time" if self.time_unset => "Time unavailable".into(),
            "local_time" => {
                let clock = s.clock();
                format!(
                    "{}  {}",
                    clock.date(s.value("date_order").max(1)),
                    clock.time(if s.value("clock") == 1 { 1 } else { 2 })
                )
            }
            "display" if self.menu.current() == Some(View::Leaf("source_picture")) => {
                if s.mixer.night() {
                    "Night".into()
                } else {
                    "Day".into()
                }
            }
            "picture_source" if self.factory_home && v == 0 => {
                format!("Local · {}", s.picture_label())
            }
            "picture_source" if v == 0 => format!("Current · {}", s.picture_label()),
            "guide_default"
                if ["near", "far", "horizon", "shift"]
                    .iter()
                    .all(|k| !s.details.contains_key(*k)) =>
            {
                "Default".into()
            }
            "fine_cal" if s.touch_grid.is_some() => {
                if self.factory_home {
                    "Active (session)".into()
                } else {
                    "Saved".into()
                }
            }
            "calibrate" if s.calibration != [0; 4] => {
                if self.factory_home {
                    "Active (session)".into()
                } else {
                    "Saved".into()
                }
            }
            "load_audio" if !s.has_sound() => "Save first".into(),
            "slot" => ["A", "B"][s.mixer.slot()].to_string(),
            "subwoofer" if !s.mixer.sub() => "Off".into(),
            "subwoofer" => match self.menu.current() {
                Some(View::Leaf("timing")) if self.factory_home => {
                    format!("{:.2} ms", s.mixer.delay() as f32 * 25. / 343.)
                }
                Some(View::Leaf("filters")) if self.factory_home => {
                    format!("{} Hz", s.mixer.frequency() as f32 / 10.)
                }
                _ => format!("{} dB", s.mixer.trim()),
            },
            "wifi" | "wifi_status" if self.factory_home => "Unavailable".into(),
            "bt_address" | "bt_list" | "bt_store" | "mic_check" | "measurement" | "automatic"
            | "wheel_keys" | "version"
                if self.factory_home =>
            {
                "Check in Pioneer".into()
            }
            "bt_scan" | "bt_connect" | "bt_remove" | "bt_pin" | "ssp" | "bt_purge"
            | "run_measure" | "autoeq_load" | "wheel_assign" | "bsm" | "updater"
                if self.factory_home =>
            {
                "Use Pioneer".into()
            }
            "carplay" | "android" if self.factory_home => {
                let mode = if id == "carplay" {
                    Mode::Apple
                } else {
                    Mode::Android
                };
                match self.connection.filter(|conn| {
                    conn.active == Some(mode) && conn.step == avh_state::connection::Step::Transport
                }) {
                    Some(conn) if conn.allowed(mode) => "USB connected".into(),
                    Some(_) => "USB blocked".into(),
                    None => "No USB session".into(),
                }
            }
            "carplay" | "android" | "wifi_status" => {
                if let Some(conn) = self.connection {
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
        }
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
                    "{} · {} · {}",
                    if m.factory_home { "Preview" } else { "Picture" },
                    s.picture_label(),
                    if s.mixer.night() { "Night" } else { "Day" }
                ),
                true,
                m.factory_home,
            )
        } else {
            self.header(&p.title, true, m.factory_home)
        }
        let pinned = s.favorites.iter().any(|k| k == id);
        let full = s.favorites.len() >= catalog::MAX_PINS && !pinned;
        let star_x = if m.factory_home { 780 } else { 786 };
        if pinned {
            self.p.dot(star_x, 39, 26., t.shade)
        } else if m.factory_home {
            self.p.dot(star_x, 39, 22., t.rail)
        }
        self.p.icon(
            Icon::Symbol('\u{f09a}'),
            star_x,
            39,
            26,
            if pinned { t.key } else { t.hint },
        );
        if !full {
            self.cmd(Area(star_x - 32, 7, 64, 64), Command::Pin(id))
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
                if m.factory_home {
                    "12 session favorites pinned. Unpin one to add another."
                } else {
                    "12 favorites saved. Unpin one to add another."
                }
            } else if m.factory_home {
                native_note(id, m).unwrap_or(&p.note)
            } else if m.time_unset && id == "date_time" {
                "No board clock connected. Waiting for receiver time."
            } else if m.time_unset && id == "set_clock" {
                "No board RTC time reported yet."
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
                self.header("Settings", false, m.factory_home);
                let mut links = groups()
                    .iter()
                    .enumerate()
                    .map(|(i, g)| {
                        let summary = if m.factory_home {
                            match g.id.as_str() {
                                "spatial" => "Dolby Atmos, mix and stereo",
                                "phones" => "Phone, pairing and calls",
                                _ => g.summary.as_str(),
                            }
                        } else {
                            g.summary.as_str()
                        };
                        (
                            g.title.as_str(),
                            summary,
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
                self.header(&g.title, true, m.factory_home);
                self.tiles(
                    &g.sections
                        .iter()
                        .map(|p| (p.title.as_str(), "", p.icon.as_str(), View::Leaf(&p.id)))
                        .collect::<Vec<_>>(),
                )
            }
            Some(View::Favorites) => {
                self.header("Favorites", true, m.factory_home);
                if m.settings.favorites.is_empty() {
                    self.p.icon(Icon::Symbol('\u{f09a}'), 464, 201, 44, t.key);
                    self.p
                        .label(Area(126, 241, 676, 43), "No favorites yet", 23, t.text);
                    self.p.text(
                        Area(126, 290, 676, 36),
                        if m.factory_home {
                            "Tap the star on a settings page to pin it for this session."
                        } else {
                            "Tap the star on a settings page to pin it here."
                        },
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
                self.header(&item(id).unwrap().label, true, m.factory_home);
                let (title, detail, button) = match (m.factory_home, id) {
                    (true, "reset_picture") => (
                        "Clear this picture profile?",
                        "Clears day and night overrides and may change Pioneer brightness.",
                        "Clear",
                    ),
                    (true, "save_audio") => (
                        "Replace session sound copy?",
                        "Kept in memory only; loading may send EQ and sub updates to Pioneer.",
                        "Replace",
                    ),
                    (true, "load_audio") => (
                        "Restore session sound copy?",
                        "Replaces current values and may send EQ and sub updates to Pioneer.",
                        "Load",
                    ),
                    (true, "reset_all") => (
                        "Reset Material settings?",
                        "This may change Pioneer brightness, EQ and subwoofer settings.",
                        "Reset",
                    ),
                    (true, "reset_audio") => (
                        "Reset sound settings?",
                        "Resets Material sound values. EQ and sub edits may update Pioneer.",
                        "Reset",
                    ),
                    (true, _) => (
                        "Reset display and touch?",
                        "Resets display and touch for this session and may change Pioneer brightness.",
                        "Reset",
                    ),
                    (false, "reset_picture") => (
                        "Clear this source?",
                        "Day and night overrides for this source will be removed.",
                        "Clear",
                    ),
                    (false, "save_audio") => (
                        "Replace the saved sound profile?",
                        "Both working presets and the current speaker tuning will be saved.",
                        "Replace",
                    ),
                    (false, "load_audio") => (
                        "Apply your saved sound?",
                        "Unsaved adjustments to both presets and speaker tuning will be lost.",
                        "Load",
                    ),
                    (false, "reset_all") => (
                        "Reset local settings?",
                        "Both presets, saved sound, favorites and local adjustments will reset.",
                        "Reset",
                    ),
                    (false, _) => (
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
                self.header(
                    &format!("{} language code", item(id).unwrap().label),
                    true,
                    m.factory_home,
                );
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
                    &format!(
                        "{}   {:04}",
                        if m.factory_home {
                            "Session code"
                        } else {
                            "Saved code"
                        },
                        m.settings.value(id)
                    ),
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
                        m.factory_home,
                    );
                    self.p.icon(Icon::Symbol('\u{e3b4}'), x, y, 54, t.key);
                    self.cmd(Area(x - 48, y - 48, 96, 96), Command::Target);
                    if m.factory_home {
                        self.p.text(
                            Area(116, 446, 696, 28),
                            "Tap the center of each target · Active for this session only",
                            15,
                            t.hint,
                            false,
                            true,
                        );
                    }
                } else {
                    self.header("Touch calibration", true, m.factory_home);
                    self.p.label(
                        Area(150, 178, 628, 48),
                        if m.factory_home {
                            "Touch calibration active"
                        } else {
                            "Touch calibration saved"
                        },
                        23,
                        t.text,
                    );
                    if m.factory_home {
                        self.p.text(
                            Area(150, 224, 628, 32),
                            "Applies for this session only. Resets on return to Pioneer.",
                            16,
                            t.hint,
                            false,
                            true,
                        );
                    }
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
