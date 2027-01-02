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
use avh_controls::{DolbyConfig, DolbyProfile};
use avh_state::{
    catalog::{self, groups, item, page, Kind, Row},
    connection::Mode,
};

#[path = "ui/dial.rs"]
mod dial;
#[path = "ui/guidance.rs"]
mod guidance;
#[path = "ui/mix.rs"]
mod mix;
#[path = "ui/music.rs"]
mod music;
#[path = "ui/pairing.rs"]
mod pairing;
#[path = "ui/phone.rs"]
mod phone;
#[path = "ui/radio.rs"]
mod radio;
#[path = "ui/radio_settings.rs"]
mod radio_settings;
#[path = "ui/receiver_clock.rs"]
mod receiver_clock;
#[path = "ui/settings.rs"]
mod settings;
#[path = "ui/steering.rs"]
mod steering;
#[path = "ui/video.rs"]
mod video;
pub(crate) use settings::active_sla_row;
use settings::ta_channel;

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
    AutoEqReview,
    UpdateReview,
    ClockReview {
        expected: u32,
        target: u32,
    },
    WheelSetup(u8),
    WheelKey {
        slot: u8,
        mode: u8,
        from: u8,
        to: u8,
    },
    RadioScan {
        session: u32,
        item: u32,
        stop: bool,
    },
    PairPhone,
    BluetoothPin,
    HandsFree,
    Dial,
    ForgetPhone(Option<u8>),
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
    wheel_page: u8,
    points: Vec<(i16, i16)>,
    fine_cal: bool,
    digits: String,
    pin_editor: pairing::PinEditor,
    dial: dial::DialEditor,
    forget_names: Option<alloc::boxed::Box<[[u8; 24]; 5]>>,
    forget_generation: u8,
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
    pub(crate) fn depth(&self) -> usize {
        self.stack.len()
    }
    fn push(&mut self, view: View) {
        if view == View::Leaf("wheel_learn") {
            self.wheel_page = 0;
        }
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
        _ => item(id).unwrap().options.to_vec(),
    }
}
pub(crate) const PCM_CONTROLS: [&str; 5] =
    ["pcm_hp", "pcm_shape", "pcm_slope", "pcm_left", "pcm_right"];

impl Panel {
    /// Only send effective settings. A change in receiver mode can take a
    /// stage out of circuit without discarding the user's preferred value.
    pub(crate) fn pcm_tuning(&self) -> (u32, i32) {
        let s = &self.settings;
        let mut packed = 0;
        if s.value("pcm_hp") > 0 && self.native_audio_blocked("pcm_hp").is_none() {
            packed = ((s.value("pcm_hp") as u32) << 15)
                | ((s.value("pcm_shape") as u32) << 19)
                | (u32::from(s.value("pcm_slope") == 1) << 20);
        }
        let delays = if self.native_audio_blocked("pcm_left").is_none() {
            (i32::from(s.value("pcm_left")) << 8) | (i32::from(s.value("pcm_right")) << 16)
        } else {
            0
        };
        (packed, delays)
    }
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
    pub(crate) fn camera_can_open(&self) -> bool {
        self.telemetry.as_ref().is_some_and(|t| {
            t.cam_en == 2
                && t.cam_allowed == 1
                && matches!(t.cam_mode, 0 | 2)
                && t.front_source != 7
        })
    }

    // Use the same receiver snapshot for hit testing and release. A saved
    // preference or an illustrated guide never authorizes a receiver edit.
    pub(crate) fn camera_toggle(&self, id: &str) -> Result<bool, &'static str> {
        let t = self.telemetry.as_ref().ok_or("Waiting for Pioneer")?;
        let value = match id {
            "camera_input" => t.cam_en,
            "guides" if t.cam_en == 2 => t.cam_guides,
            "guides" if t.cam_en == 1 => return Err("Camera off"),
            _ => return Err("Unavailable"),
        };
        if !matches!(value, 1 | 2) {
            return Err("Unavailable");
        }
        if t.cam_mode != 0 || t.front_source == 7 || t.parking_brake != 2 {
            return Err(if value == 2 {
                "On · Locked"
            } else {
                "Off · Locked"
            });
        }
        Ok(value == 2)
    }

    pub(crate) fn camera_choice(&self, id: &str) -> Result<i16, &'static str> {
        let t = self.telemetry.as_ref().ok_or("Waiting for Pioneer")?;
        if t.cam_en != 2 {
            return Err(if t.cam_en == 1 {
                "Camera off"
            } else {
                "Unavailable"
            });
        }
        if t.cam_mode != 0 || t.front_source == 7 || t.parking_brake != 2 {
            return Err("Locked by Pioneer");
        }
        match id {
            "polarity" if matches!(t.cam_polarity, 1 | 2) => Ok(i16::from(t.cam_polarity - 1)),
            "signal_camera" => crate::bridge::CAMERA_FORMATS
                .iter()
                .position(|&format| format == t.cam_signal)
                .map(|index| index as i16)
                .ok_or("Unavailable"),
            _ => Err("Unavailable"),
        }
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
        if cmd == Open(View::Dial) {
            return self.start_dial();
        }
        if self.menu.current() == Some(View::Dial) {
            self.cancel_dial();
            if cmd == Back {
                return;
            }
        }
        // A press or an open choice list may predate a change in receiver state.
        if let Tap(id)
        | Delta(id, _)
        | Slide(id)
        | Choose(id, _)
        | Open(View::Choices(id))
        | AcceptCode(id) = cmd
        {
            if let Some(reading) = self.input_control(id).or_else(|| self.tuner_control(id)) {
                // Only opening a verified choice list is local. Home owns the requests.
                if reading.is_err()
                    || !matches!(
                        id,
                        "signal_av"
                            | "signal_aux"
                            | "app_radio"
                            | "side"
                            | "mute"
                            | "keyboard_lang_id"
                            | "duration"
                            | "effect"
                            | "aspect"
                            | "subtitles"
                            | "dub"
                            | "dvd_menu"
                            | "interval"
                            | "zoom"
                            | "code_0"
                            | "code_1"
                            | "code_2"
                            | "fm_step"
                            | "am_step"
                            | "local_fm"
                            | "local_am"
                    )
                    || !matches!(cmd, Tap(_) | Open(View::Choices(_)))
                {
                    return;
                }
            }
            if self.factory_home
                && matches!(
                    id,
                    "illumination"
                        | "key_r"
                        | "key_g"
                        | "key_b"
                        | "key_mode"
                        | "key_tone"
                        | "key_level"
                        | "key_memo"
                        | "pattern"
                        | "flash_number"
                        | "random"
                        | "mix_flash"
                        | "mix_effect"
                )
            {
                return;
            }
            if self.factory_home
                && matches!(
                    id,
                    "cp_guidance" | "aa_guidance" | "guide_mute" | "app_volume" | "app_mute"
                )
            {
                return;
            }
            if self.factory_home
                && matches!(id, "camera_input" | "guides" | "radio_band" | "bsm" | "pty")
            {
                return;
            }
            if self.factory_home
                && matches!(id, "polarity" | "signal_camera")
                && (!matches!(cmd, Tap(_) | Open(View::Choices(_)))
                    || self.camera_choice(id).is_err())
            {
                return;
            }
            if (self.factory_home && (ta_channel(id).is_some() || id == "time_align"))
                || self.tone_blocked(id).is_some()
                || self.native_audio_blocked(id).is_some()
            {
                return;
            }
        }
        if self.factory_home {
            match cmd {
                Open(View::BluetoothPin) if !self.bt_pin_ready() => return,
                Back if self.menu.current() == Some(View::BluetoothPin) => {
                    return self.cancel_bt_pin()
                }
                Open(View::ForgetPhone(slot)) => return self.confirm_forget(slot),
                Tap("bt_purge") => return self.confirm_forget(None),
                Tap("bt_audio") if self.bt_blocked("bt_audio").is_some() => return,
                Back if matches!(self.menu.current(), Some(View::ForgetPhone(_))) => {
                    self.menu.forget_names = None;
                }
                _ => (),
            }
        }
        let preserve_slope = self.preserve_native_slope(cmd);
        let s = &mut self.settings;
        match cmd {
            Delta("wheel_page", delta) if self.factory_home => {
                if self.menu.current() == Some(View::Leaf("wheel_learn")) {
                    self.menu.wheel_page =
                        (i16::from(self.menu.wheel_page).saturating_add(delta)).clamp(0, 4) as u8;
                }
            }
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
            Slide("pcm_hp") => {
                s.set("pcm_hp", music::cutoff_at(x));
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
                if self.factory_home && id == "speaker_mode" {
                    return;
                }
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
                    "dolby_profile" => {
                        s.set(id, index);
                        if index == 0 {
                            s.set("dolby_enable", 0);
                        } else {
                            s.set("dolby_enable", 1);
                            if (1..=4).contains(&index) {
                                let preset =
                                    DolbyConfig::for_profile(DolbyProfile::from_index(index));
                                s.set("dolby_ieq", i16::from(preset.ieq.as_index()));
                                s.set("dolby_dialogue", i16::from(preset.dialogue));
                                // Preserve user's current Bass Enhancer toggle.
                                s.set("dolby_leveler", i16::from(preset.volume_leveler));
                                s.set("dolby_virtualizer", i16::from(preset.virtualizer));
                            }
                        }
                    }
                    _ => {
                        s.set(id, index);
                    }
                }
                // The native preset grid stays open for A/B listening.
                if !(self.factory_home
                    && id == "dolby_profile"
                    && self.menu.current() == Some(View::Leaf("joc_render")))
                {
                    self.menu.stack.pop();
                }
            }
            Tap(id) => {
                if self.factory_home && id == "speaker_mode" {
                    return;
                }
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
                    "pcm_reset" => {
                        for id in PCM_CONTROLS {
                            s.details.remove(id);
                        }
                    }
                    "restore_space" => {
                        for id in ["space", "seat", "rear_lag", "dolby_virtualizer"] {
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
                    "load_audio" if !self.factory_home && !s.has_sound() => (),
                    "save_audio" | "load_audio" | "reset_audio" | "reset_screen" | "reset_all" => {
                        self.menu.push(View::Reset(id))
                    }
                    _ if id == "slot" || id == "recipe" || r.kind == Kind::Choice => {
                        self.menu.push(View::Choices(id))
                    }
                    "log_clear" => {
                        self.debug_log.clear();
                        self.log_scroll = 0;
                    }
                    "export_logs" => {
                        self.export_requested = true;
                    }
                    "dolby_enable" => {
                        let next = 1 - s.value(id);
                        s.set(id, next);
                        if next == 1 && s.value("dolby_profile") == 0 {
                            s.set("dolby_profile", 1);
                            let preset = DolbyConfig::for_profile(DolbyProfile::Dynamic);
                            s.set("dolby_ieq", i16::from(preset.ieq.as_index()));
                            s.set("dolby_dialogue", i16::from(preset.dialogue));
                            // Preserve user's current Bass Enhancer toggle.
                            s.set("dolby_leveler", i16::from(preset.volume_leveler));
                            s.set("dolby_virtualizer", i16::from(preset.virtualizer));
                        }
                    }
                    _ if r.kind == Kind::Toggle => {
                        s.set(id, 1 - s.value(id));
                    }
                    _ => (),
                }
            }
            Confirm(id) => {
                // Native recall already has a receiver command. Replaying a
                // session copy as relative gain steps or output changes could
                // apply it twice, or to a different set of physical speakers.
                const LIVE_AUDIO: [Id; 13] = [
                    "balance",
                    "fader",
                    "speaker_mode",
                    "rear_output",
                    "seat",
                    "time_align",
                    "gain0",
                    "gain1",
                    "gain2",
                    "gain3",
                    "front_hp",
                    "rear_hp",
                    "hp_order",
                ];
                let live = (self.factory_home
                    && matches!(id, "load_audio" | "reset_audio" | "reset_all"))
                .then(|| {
                    let slope = preserve_slope.then(|| s.value("lp_order"));
                    let trim = self
                        .telemetry
                        .as_ref()
                        .and_then(active_sla_row)
                        .map(|key| (key, s.value(key)));
                    let audio = LIVE_AUDIO.map(|key| s.value(key));
                    (TONE_ROWS.map(|key| s.value(key)), audio, slope, trim)
                });
                match id {
                    "save_audio" => {
                        s.save_sound();
                        self.native_saved_slope_known = self.native_slope_known;
                    }
                    "load_audio" => {
                        if s.has_sound() {
                            s.load_sound();
                        }
                    }
                    "reset_audio" => s.reset_sound(),
                    "reset_screen" => s.clear_display(),
                    "reset_picture" => s.clear_picture(),
                    "reset_all" => {
                        // An unchanged receiver snapshot may not be sent again.
                        const INPUTS: [Id; 10] = [
                            "bt_audio",
                            "visible",
                            "auto_connect",
                            "answer",
                            "aux",
                            "camera_input",
                            "guides",
                            "polarity",
                            "signal_camera",
                            "usb_mtp",
                        ];
                        let inputs = self
                            .factory_home
                            .then(|| (s.mixer.active_source(), INPUTS.map(|key| s.value(key))));
                        *s = Default::default();
                        if let Some((active, values)) = inputs {
                            s.mixer.choose_source(usize::from(active));
                            for (key, value) in INPUTS.into_iter().zip(values) {
                                s.set(key, value);
                            }
                        }
                        self.native_saved_slope_known = false;
                        self.menu = Menu::default();
                        self.fine = false;
                    }
                    _ => (),
                }
                if let Some((tone, audio, slope, trim)) = live {
                    for (key, value) in TONE_ROWS
                        .into_iter()
                        .zip(tone)
                        .chain(LIVE_AUDIO.into_iter().zip(audio))
                        .chain(trim)
                    {
                        s.set(key, value);
                    }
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

// Retain the catalog IDs for existing favorites and persisted settings.
fn section_title(m: &Panel, p: &'static catalog::Page) -> &'static str {
    match (m.factory_home, p.id) {
        (true, "joc_render") => "Listening presets",
        (true, "formats") => "Phone audio",
        (true, "paired") => "Saved phones",
        (true, "pairing") => "Pairing",
        (true, "calls") => "Phone",
        _ => p.title,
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
                "Center resets balance, fader, listening position and ambience."
            }
        }
        "tone" if m.native_tone_valid & m.native_tone_editable & 0x0f == 0 => {
            "Pioneer tone controls are unavailable. Preamp is local to this session."
        }
        "tone" => "Enabled tone edits go to Pioneer. Preamp is local to this session.",
        "sources" | "other_levels" => "Only the active input can be adjusted. FM is the 0 dB reference.",
        "profiles" => "Save and load request Pioneer sound memory. Profile status is local.",
        "volume" => "One step per tap. Volume and mute follow receiver feedback.",
        "atmos" => "These effects adjust the stereo EQ and tone for all sources.",
        "stereo" => {
            "Rear delay is local. Open time alignment to adjust receiver distances."
        }
        "speakers" => "Speaker level edits go to Pioneer DSP. Use Subwoofer for live sub level.",
        "timing" | "distances" => m.ta_note(),
        "delayview" => "Estimated from receiver distances at 343 m/s. Excludes extra delays.",
        "measure" | "autoeq" => match m.telemetry.as_ref().map(|t| t.autoeq_status) {
            Some(2..=4) => "Auto EQ active. Use Stop on the Pioneer measurement screen to cancel.",
            Some(5) if m.autoeq_load_allowed() => {
                "Pioneer reports Auto EQ complete. A calibration is stored."
            }
            Some(5) => "Pioneer reports Auto EQ complete. No stored result confirmed.",
            Some(6) => "Auto EQ error. Check the mic, speakers and cabin noise before retrying.",
            Some(7) => "Pioneer returned to setup. Check the stored calibration before loading.",
            Some(1) if id == "measure" => {
                "Park, turn Source OFF and connect the Pioneer mic to the rear AUX input."
            }
            Some(1) if m.autoeq_load_allowed() => {
                "Auto EQ calibration stored. Open measurement to load or replace it."
            }
            Some(1) => "Park with Source OFF and connect a Pioneer measurement microphone.",
            _ => "Waiting for Pioneer Auto EQ status.",
        },
        "filters" if !m.settings.mixer.sub() => {
            "High-pass requires Standard mode. Turn the sub on to adjust cutoff and slope."
        }
        "filters" => "High-pass requires Standard mode. Sub and high-pass edits request DSP changes.",
        "speaker_output" => {
            "Mute level applies to navigation prompts. Speaker mode requires a Pioneer reset."
        }
        "network" => "Preview only. Never drives individual tweeters without hardware.",
        "brightness" if m.time_unset => {
            "Day and Night edits request a save. Schedule needs a valid clock."
        }
        "brightness" => {
            "Day and Night edits request a save. Schedule uses the Material clock."
        }
        "picture" | "source_picture" if m.settings.value("picture_source") != 0 => {
            "Local video preview. Dimmer overrides can change receiver brightness."
        }
        "picture" | "source_picture" => {
            "Picture edits target the current receiver input. Other banks are previews."
        }
        "theme" if m.prefs_kept => "Theme, accent and Home clock are kept across restarts.",
        "touch" if m.prefs_kept => "Touch filter and calibration are kept across restarts.",
        "theme" => "Theme, accent and Home clock apply now. Not saved across reboot.",
        "touch" => "Touch filter and calibration apply now. Not saved across reboot.",
        "screen" => "Screen fit applies to the current video input or USB photos.",
        "wallpaper" => "Background tint and clock style apply now. Image import is unavailable.",
        "projection" => "Driver position and auto-launch apply on the next phone connection.",
        "bluetooth" => {
            "Auto connect and Visibility apply directly to Pioneer. Tap Connection to manage devices."
        }
        "device" => "Live Bluetooth MAC, firmware and Wi-Fi status from Pioneer 8.11 telemetry.",
        "pairing" => "Search for the receiver from your phone. Check matching codes on both screens.",
        "bt_clear" => "Clear Bluetooth memory resets Pioneer's paired devices and Bluetooth PIN.",
        "input" => "Park to edit AV and AppRadio sound. AV changes follow receiver feedback.",
        "radio" => "Turn the source off to set tuning steps. Tune to FM or AM to adjust Local.",
        "rds" => "Tune to FM for RDS and traffic alerts. Turn the source off to set Auto PI.",
        "mix" => "Play USB audio while parked. Open Effect style to build a custom mix.",
        "interrupt" => "Tune to FM to change alerts. Reception depends on the station.",
        "stations" => "In Radio, tap a preset to tune or hold it for two seconds to save a station.",
        "rear" | "camera_view" => match &m.telemetry {
            Some(t) if t.cam_mode == 2 => "Camera View is on standby. Pioneer controls automatic return.",
            Some(t) if t.parking_brake != 2 => "Apply the parking brake to change camera settings.",
            Some(t) if t.cam_en == 1 => "Turn on rear camera input to use Live view and parking guides.",
            Some(t) if t.cam_en == 2 => "Pioneer displays the video. Guide layout edits only change the preview.",
            _ => "Waiting for Pioneer camera settings.",
        },
        "guide" | "parent" | "licence" => return None,
        "signal" => "Park and enable the input to change its Pioneer video format.",
        "dvd" => "Park and select Disc to edit DVD settings. Some discs override these choices.",
        "languages" => "Choose a language or enter a four-digit code. The disc must include that language.",
        "photos" => "The slideshow interval applies to all photos. Screen fit follows the active input.",
        "codes" => "Use two digits per letter, from 01 to 26. English is 0514.",
        "general" => "Park to edit receiver settings. Keyboard layout is local.",
        "info" => "Firmware update shows the running receiver version and USB update requirements.",
        "update" => "Park safely and turn Source OFF. You confirm installation in Pioneer after its USB check.",
        "diagnostics" => match m.source_settings {
            Some(Page::Phone(mode)) => {
                let report = m.wireless_report();
                if report.state == avh_state::wireless::UNKNOWN && report.error == 0 {
                    "No Wi-Fi data from the receiver. Bluetooth alone can’t confirm Wi-Fi."
                } else {
                    report.detail(mode)
                }
            }
            _ => "Receiver status and USB log export.",
        },
        "debug_log" => "Live controller event ring buffer (latest 32 events).",
        "reset" => "Resetting Material may change Pioneer brightness, EQ or subwoofer settings.",
        "date_time" if m.time_unset => "Waiting for a valid time from the receiver.",
        "date_time" => "Set date and time to adjust Material or update the receiver while parked.",
        "set_clock" => m.receiver_clock_note(),
        "keyboard_lang" => "Language applies to AppRadio on iPhone. Keyboard layout is local.",
        _ => return None,
    })
}

impl Frame {
    fn cmd(&mut self, r: Area, cmd: Command) {
        self.add(r, Act::Menu(cmd))
    }
    fn back_button(&mut self, native: bool) {
        let t = self.p.t;
        if native {
            self.p.dot(132, 39, 26., t.rail);
        }
        self.p.icon(Icon::Back, 132, 39, 28, t.key);
        self.cmd(Area(100, 5, 66, 68), Command::Back);
    }
    fn header(&mut self, title: &str, back: bool, native: bool) {
        let t = self.p.t;
        if back {
            self.back_button(native);
        }
        let x = if back { 170 } else { 116 };
        let end = if native && !back { 310 } else { 724 };
        self.p
            .text(Area(x, 7, end - x, 64), title, 28, t.text, true, false);
        if native && !back {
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
    fn tiles(
        &mut self,
        dense: bool,
        items: impl ExactSizeIterator<Item = (&'static str, &'static str, View)>,
    ) {
        // System, Speaker setup, and dense Favorites otherwise shrink to five or
        // six narrow rows. A three-column grid keeps every card >= 96 px tall.
        let cols = if dense { 3 } else { 2 };
        let rows = items.len().div_ceil(cols).max(1) as i32;
        let h = (388 / rows).min(if dense { 126 } else { 96 });
        for (i, (name, hex, view)) in items.enumerate() {
            let pitch = if dense { 236 } else { 360 };
            let hit = Area(
                112 + pitch * (i % cols) as i32,
                78 + h * (i / cols) as i32,
                if dense { 226 } else { 344 },
                h,
            );
            let (opacity, lift) = self.motion.settings_reveal(1 + i / cols);
            let t = self.p.t.reveal(opacity);
            let r = Area(hit.0, hit.1 + lift, hit.2, hit.3);
            let ch = match hex {
                "e869" => '\u{e8b8}',
                "e868" => '\u{e88e}',
                _ => u32::from_str_radix(hex, 16)
                    .ok()
                    .and_then(char::from_u32)
                    .unwrap_or('?'),
            };
            let category = matches!(view, View::Category(_) | View::Favorites);
            self.p
                .block(Area(r.0, r.1 + 4, r.2, h - 8), 20 + lift, t.rail);
            if dense {
                self.p.icon(Icon::Symbol(ch), r.cx(), r.cy() - 17, 29, t.key);
                let label = match name {
                    "Auto EQ & time alignment" => "Auto EQ & timing",
                    "Auto EQ & measurement" => "Auto EQ test",
                    "Hardware & radio test" => "Hardware test",
                    "Steering controls" => "Button assignments",
                    _ => name,
                };
                self.p
                    .label(Area(r.0 + 6, r.cy(), r.2 - 12, 39), label, 19, t.text);
                self.cmd(hit, Command::Open(view));
                continue;
            }
            if category {
                self.p.dot(r.0 + 38, r.cy(), 23., t.shade);
            }
            let ink = if category { t.on_shade } else { t.key };
            let inset = if category { 76 } else { 60 };
            self.p
                .icon(Icon::Symbol(ch), r.0 + inset / 2, r.cy(), 28, ink);
            self.p.left(
                Area(r.0 + inset, r.1, r.2 - inset - 42, h),
                name,
                if category { 22 } else { 19 },
                t.text,
            );
            self.p.icon(Icon::Next, r.0 + r.2 - 24, r.cy(), 22, t.hint);
            self.cmd(hit, Command::Open(view))
        }
    }
    fn choices(&mut self, m: &Panel, id: Id) {
        self.header(item(id).unwrap().label, true, m.factory_home);
        self.choice_grid(m, id);
    }
    fn choice_grid(&mut self, m: &Panel, id: Id) {
        if m.factory_home && id == "zoom" {
            self.screen_fit_choices(m);
            return;
        }
        if m.factory_home && id == "effect" {
            self.mix_effects(m);
            return;
        }
        if m.factory_home && video::language(id) {
            self.dvd_languages(m, id);
            return;
        }
        if m.factory_home && id == "keyboard_lang_id" {
            self.keyboard_choices(m);
            return;
        }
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
        let input = m.input_control(id).or_else(|| m.tuner_control(id));
        let selected = match id {
            _ if input.is_some() => input.and_then(Result::ok).unwrap_or(-1),
            "polarity" | "signal_camera" if m.factory_home => m.camera_choice(id).unwrap_or(-1),
            "recipe" => -1,
            "dolby_profile" if m.settings.value("dolby_enable") == 0 => 0,
            "lp_order" if m.factory_home && !m.native_slope_known => -1,
            "slot" => m.settings.mixer.slot() as i16,
            _ => m.settings.value(id),
        };
        let presets = id == "dolby_profile" && m.factory_home;
        let h = if presets {
            111
        } else {
            (388 / entries.len().div_ceil(2) as i32).min(93)
        };
        let choice_block = if let Some(reading) = input {
            reading.err()
        } else if m.factory_home && matches!(id, "polarity" | "signal_camera") {
            m.camera_choice(id).err()
        } else {
            m.tone_blocked(id).or_else(|| m.native_audio_blocked(id))
        };
        let time_choices_disabled =
            m.factory_home && m.time_unset && matches!(id, "clock" | "date_order" | "clock_style");
        for (i, name) in entries.iter().enumerate() {
            let hit = Area(116 + 360 * (i % 2) as i32, 78 + h * (i / 2) as i32, 336, h);
            let (opacity, lift) = self.motion.settings_reveal(1 + i / 2);
            let t = self.p.t.reveal(opacity);
            let r = Area(hit.0, hit.1 + lift, hit.2, hit.3);
            let disabled = choice_block.is_some()
                || time_choices_disabled
                || (m.factory_home && m.time_unset && id == "trigger" && i == 1);
            let on = selected == i as i16 && !disabled;
            let fill = if on { t.shade } else { t.rail };
            self.p
                .block(Area(r.0, r.1 + 4, r.2, r.3 - 8), 18 + lift, fill);
            if on {
                self.p.icon(Icon::Check, r.0 + 300, r.cy(), 24, t.on_shade);
            }
            let text = if m.factory_home && m.time_unset && id == "trigger" && i == 1 {
                "Schedule · No clock"
            } else if m.factory_home && matches!(id, "front_hp" | "rear_hp") && i == 0 {
                if m.settings.mixer.sub() {
                    "Use current sub cutoff"
                } else {
                    "Sub off · Full range"
                }
            } else if m.factory_home && id == "picture_source" && i == 0 {
                "Current input"
            } else {
                name
            };
            if presets {
                let hint = [
                    "Bypass preset effects",
                    "Balanced with leveling",
                    "Wide with clear speech",
                    "Balanced stereo",
                    "Emphasize voices",
                    "Use your current settings",
                ][i];
                self.p.note(Area(r.0 + 20, r.cy() + 2, 278, 36), hint, 16);
            }
            self.p.left(
                Area(
                    r.0 + if presets { 20 } else { 16 },
                    r.1 - if presets { 16 } else { 0 },
                    268,
                    r.3,
                ),
                text,
                if presets { 20 } else { 18 },
                if disabled {
                    t.hint
                } else if on {
                    t.on_shade
                } else {
                    t.text
                },
            );
            if !disabled {
                self.cmd(hit, Command::Choose(id, i as i16));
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
        } else if let Some(reason) = choice_block {
            self.p.note(Area(116, 428, 696, 39), reason, 15);
        } else if m.factory_home && id == "polarity" {
            self.p.note(
                Area(116, 428, 696, 39),
                "Match the reverse wire. Battery is positive and Ground is negative.",
                15,
            );
        } else if m.factory_home && id == "hp_order" {
            self.p.note(
                Area(116, 428, 696, 39),
                "Slope changes resend both high-pass settings. Check the cutoffs first.",
                15,
            );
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
        let id = r.id;
        if m.factory_home {
            match id {
                "monitor_db" => return self.receiver_volume_row(m, b),
                "monitor_mute" => return self.receiver_mute_row(m, b),
                _ => (),
            }
        }
        let input = m.input_control(id).or_else(|| m.tuner_control(id));
        let v = if let Some(reading) = input {
            reading.unwrap_or(0)
        } else if m.factory_home && matches!(id, "polarity" | "signal_camera") {
            m.camera_choice(id).unwrap_or(0)
        } else {
            s.value(id)
        };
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
            "measure_seat" if m.factory_home => "Mic placement guide",
            "run_measure" if m.factory_home => "Auto EQ measurement",
            "rear_lag" if m.factory_home => "Rear delay (local)",
            "subwoofer" if m.factory_home && m.menu.current() == Some(View::Leaf("timing")) => {
                "Extra sub delay (local)"
            }
            "guides" if m.factory_home => "Show guides in reverse",
            "guide" if m.factory_home => "Preview guide layout",
            "guide_default" if m.factory_home => "Reset guide preview",
            "source_picture"
                if m.factory_home && m.menu.current() == Some(View::Leaf("camera_view")) =>
            {
                "Camera picture (preview)"
            }
            "seat" if m.factory_home => "Listening position",
            "space" if m.factory_home => "Stereo ambience",
            "subwoofer" if m.factory_home && m.menu.current() == Some(View::Leaf("filters")) => {
                "Subwoofer cutoff & phase"
            }
            "frame_rate" if m.factory_home => "CarPlay frame rate",
            "resolution" if m.factory_home => "CarPlay resolution",
            "firmware" if m.factory_home => "Reference firmware (India)",
            "custom_ready" if m.factory_home => "Receiver status",
            "updater" if m.factory_home => "Pioneer System Information",
            "bt_pin" if m.bt_pin_ready() => "Change Bluetooth PIN",
            "bt_pin" if m.factory_home => "Pair with a PIN",
            "ssp" if m.factory_home => "Confirm matching codes",
            "bt_name" if m.factory_home => "Receiver model",
            "keyboard" if m.factory_home => "Keyboard layout (local)",
            "keyboard_lang_id" if m.factory_home => "AppRadio language",
            "sync_clock" if m.factory_home => "Use receiver clock",
            "atmos_mode" if m.receiver_build => "Decoded input",
            "raw_joc" if m.receiver_build => "Multichannel input",
            _ if s.value("speaker_mode") == 1 => match id {
                "gain0" | "dist0" | "lag0" => "High left",
                "gain1" | "dist1" | "lag1" => "High right",
                "gain2" | "dist2" | "lag2" => "Mid left",
                "gain3" | "dist3" | "lag3" => "Mid right",
                _ => r.label,
            },
            _ => r.label,
        };
        if m.factory_home {
            if let Some(ch) = ta_channel(id) {
                return self.ta_distance_row(m, b, id, label, ch);
            }
            if id == "time_align" && m.ta_request(Command::Tap(id)).is_some() {
                self.p.left(Area(122, y - 25, 365, 50), label, 18, t.text);
                self.switch(
                    778,
                    y,
                    m.telemetry.as_ref().is_some_and(|tel| tel.ta_mode == 2),
                );
                self.cmd(b, Command::Tap(id));
                return;
            }
        }
        let blocked = match id {
            _ if input.is_some() => input.and_then(Result::err),
            "polarity" | "signal_camera" if m.factory_home => m.camera_choice(id).err(),
            "camera_input" | "guides" if m.factory_home => match m.camera_toggle(id) {
                Ok(on) => {
                    self.p.left(Area(122, y - 25, 365, 50), label, 18, t.text);
                    self.switch(778, y, on);
                    self.cmd(b, Command::Tap(id));
                    return;
                }
                Err(reason) => Some(reason),
            },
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
            "auto_connect" | "visible" | "answer" | "bt_purge" | "bt_audio" if m.factory_home => {
                m.bt_blocked(id)
            }
            "time_align" if m.factory_home => match m.telemetry.as_ref().map(|t| t.ta_mode) {
                Some(1) => Some("Off · Locked"),
                Some(2) => Some("On · Locked"),
                _ => Some("Waiting for receiver"),
            },
            "speaker_mode" if m.factory_home => Some(match &m.telemetry {
                Some(tel) if tel.speaker_mode == 2 => "Network · Read-only",
                Some(tel) if tel.speaker_mode == 1 => "Standard · Read-only",
                _ => "Unknown · Read-only",
            }),
            "rear_output" | "fader" if s.value("speaker_mode") == 1 => Some("Standard mode only"),
            _ => m.tone_blocked(id).or_else(|| m.native_audio_blocked(id)),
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
            let height = b.3.min(68);
            // Area excludes its right edge. The drawn maximum at z must accept a tap.
            self.cmd(
                Area(a, y - height / 2, z - a + 1, height),
                Command::Slide(id),
            );
            for (x, d, i) in [(a - 34, -1, Icon::Minus), (z + 34, 1, Icon::Plus)] {
                let live = r.valid(v + d * r.step) && v + d * r.step <= max;
                let radius = ((height - 10) / 2).min(25);
                self.p
                    .dot(x, y, radius as f32, if live { t.shade } else { t.canvas });
                self.p
                    .icon(i, x, y, 28, if live { t.on_shade } else { t.edge });
                if live {
                    self.cmd(
                        Area(x - 32, y - height / 2, 64, height),
                        Command::Delta(id, d),
                    )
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
        if m.factory_home && id == "automatic" && m.autoeq_toggle_allowed() {
            self.switch(778, y, m.autoeq_is_on());
            self.cmd(b, Command::Tap(id));
            return;
        }
        if (r.kind == Kind::Toggle && !(m.factory_home && id == "time_align")) || id == "contrast" {
            self.switch(
                778,
                y,
                if id == "contrast" {
                    m.sunlight || s.contrast
                } else if m.factory_home && matches!(id, "auto_connect" | "visible" | "answer") {
                    m.bt_switch(id) == Some(true)
                } else {
                    v == 1
                },
            );
            self.cmd(b, Command::Tap(id));
            return;
        }
        let actual = m.menu_readout(r, v);
        let native_bt_action = m.factory_home
            && matches!(
                id,
                "bt_scan" | "bt_connect" | "bt_remove" | "bt_purge" | "bt_pin" | "ssp"
            );
        let native_autoeq_action = m.factory_home
            && ((id == "run_measure" && m.autoeq_setup_blocked().is_none())
                || (id == "autoeq_load" && m.autoeq_load_allowed()));
        let radio = m.factory_home && matches!(id, "radio_band" | "bsm" | "pty");
        let radio_action = radio.then(|| m.radio_action(id)).flatten();
        let active = ((!radio && r.kind != Kind::Read)
            || radio_action.is_some()
            || (id == "updater" && m.update_blocked().is_none())
            || native_bt_action
            || native_autoeq_action)
            && (id != "load_audio" || m.factory_home || s.has_sound())
            && (id != "undo" || s.mixer.undo_ready());
        if active {
            self.p.icon(Icon::Next, 794, y, 24, t.hint);
            self.add(b, radio_action.unwrap_or(Act::Menu(Command::Tap(id))))
        }
        let end = if active { 764 } else { 805 };
        let max_span = if id.starts_with("diag_") { 440 } else { 260 };
        let span = (actual.chars().count() as i32 * 9 + 16).min(max_span);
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
        let id = r.id;
        match id {
            "front_hp" | "rear_hp" if self.factory_home && v == 0 => "Use sub at edit".into(),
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
            "firmware" if self.factory_home => r.caption.into(),
            "version" if self.factory_home => match &self.telemetry {
                Some(t) if !t.fw_main_str().is_empty() && !t.fw_bt_str().is_empty() => {
                    format!("{} · BT {}", t.fw_main_str(), t.fw_bt_str())
                }
                Some(t) if !t.fw_main_str().is_empty() => t.fw_main_str().into(),
                _ => "Waiting for telemetry".into(),
            },
            "bt_name" if self.factory_home => r.caption.into(),
            "keyboard_lang_id" if self.factory_home => settings::keyboard_label(v).into(),
            "subtitles" | "dub" | "dvd_menu" | "code_0" | "code_1" | "code_2"
                if self.factory_home =>
            {
                self.dvd_label(id)
            }
            "bt_address" if self.factory_home => match &self.telemetry {
                Some(t) if !t.bt_local_mac_str().is_empty() => t.bt_local_mac_str().into(),
                _ => "Waiting for BT".into(),
            },
            "net_id" if self.factory_home => self.wireless_report().label().into(),
            "wifi" | "wifi_status" if self.factory_home || self.wireless.state != 0 => {
                self.wireless_report().label().into()
            }
            "paired" | "bt_list" | "bt_store" if self.factory_home => match &self.telemetry {
                Some(t) if !phone::active_name(t).is_empty() => {
                    format!("{} · {}/5", phone::active_name(t), t.bt_paired_count)
                }
                Some(t) => format!("{} / 5 paired", t.bt_paired_count),
                None if id == "paired" => "Manage devices".into(),
                None => "Waiting for BT".into(),
            },
            "bt_scan" if self.factory_home => "Pair phone".into(),
            "bt_connect" | "bt_remove" if self.factory_home => "Open BT devices".into(),
            "bt_purge" if self.factory_home => "Clear memory".into(),
            "bt_pin" if self.bt_pin_ready() => "1–8 digits".into(),
            "bt_pin" | "ssp" if self.factory_home => "Instructions".into(),
            "time_align" if self.factory_home => match self.telemetry.as_ref().map(|t| t.ta_mode) {
                Some(1) => "Off".into(),
                Some(2) => "On".into(),
                _ => "Waiting for receiver".into(),
            },
            "distances" if self.factory_home => "Receiver distances".into(),
            "delayview" if self.factory_home => "Estimate".into(),
            "automatic" if self.factory_home => match &self.telemetry {
                Some(t) if t.autoeq_en == 2 => "On".into(),
                Some(t) if t.autoeq_en == 1 && t.autoeq_measured == 2 => "Off · Measured".into(),
                Some(t) if t.autoeq_measured == 1 => "Not measured".into(),
                _ => "Waiting for DSP".into(),
            },
            "autoeq_load" if self.factory_home => match &self.telemetry {
                Some(_) if self.autoeq_load_allowed() => "Stored · Load".into(),
                Some(t) if t.autoeq_measured == 2 => "Stored".into(),
                Some(t) if t.autoeq_measured == 1 => "Not measured".into(),
                _ => "Waiting for DSP".into(),
            },
            "mic_check" | "measurement" if self.factory_home => match &self.telemetry {
                Some(t) if t.autoeq_mic == 2 => "Connected".into(),
                Some(t) if t.autoeq_mic == 1 => "Disconnected".into(),
                Some(_) => "Unknown".into(),
                None => "Requires Pioneer mic".into(),
            },
            "run_measure" if self.factory_home => {
                self.autoeq_setup_blocked().unwrap_or("Review setup").into()
            }
            "bsm" | "radio_band" | "pty" if self.factory_home => self.radio_readout(id),
            "updater" if self.factory_home && self.update_blocked().is_some() => "Locked".into(),
            "updater" if self.factory_home => "Review setup".into(),
            "diag_fw" => match &self.telemetry {
                Some(t) => {
                    let main = if t.fw_main_str().is_empty() {
                        "--"
                    } else {
                        t.fw_main_str()
                    };
                    let bt = if t.fw_bt_str().is_empty() {
                        "--"
                    } else {
                        t.fw_bt_str()
                    };
                    let mecha = if t.fw_mecha_str().is_empty() {
                        "--"
                    } else {
                        t.fw_mecha_str()
                    };
                    format!("M:{main}  B:{bt}  D:{mecha}")
                }
                None => "Waiting for telemetry".into(),
            },
            "diag_bt" => match &self.telemetry {
                Some(t) => {
                    let mac = t.bt_local_mac_str();
                    if t.bt_connected != 0 || t.bt_hfp_state != 0 {
                        let dev = match phone::active_name(t) {
                            "" => "Connected",
                            name => name,
                        };
                        if !mac.is_empty() {
                            format!("{dev} · {mac}")
                        } else {
                            format!("{dev} · {}/5 paired", t.bt_paired_count)
                        }
                    } else if !mac.is_empty() {
                        format!("{mac} · {}/5 paired", t.bt_paired_count)
                    } else {
                        format!(
                            "Idle · {}/5 paired · Audio {}",
                            t.bt_paired_count,
                            match t.bt_audio_en {
                                1 => "Off",
                                2 => "On",
                                _ => "--",
                            }
                        )
                    }
                }
                None => "Waiting for BT".into(),
            },
            "diag_wifi" => self.wireless_report().label().into(),
            "diag_proj" => match &self.telemetry {
                Some(t) => {
                    let sm = match t.smartphone_mode {
                        2 => "iPh",
                        3 => "And",
                        4 => "Oth",
                        _ => "--",
                    };
                    let mtp = match t.usb_mtp_mode {
                        2 => "On",
                        1 => "Off",
                        _ => "--",
                    };
                    let phone = t.proj_phone_name_str();
                    if !phone.is_empty() {
                        format!("{phone} · {sm} MTP:{mtp}")
                    } else {
                        format!(
                            "CP:{} AA:{}/{} {sm} MTP:{mtp} F:{:02x}",
                            t.carplay_raw, t.aap_connected, t.aap_allowed, t.proj_audio_focus
                        )
                    }
                }
                None => "No USB probe".into(),
            },
            "diag_hw" => match &self.telemetry {
                Some(t) => {
                    let vol = self.diagnostic_volume();
                    let zone = if t.thermal_zone < 8 {
                        format!("Z{}", t.thermal_zone)
                    } else {
                        "Z-".into()
                    };
                    let cap = if t.thermal_cap <= 100 {
                        format!("{}%", t.thermal_cap)
                    } else {
                        "--".into()
                    };
                    let disc = if t.disc_active() {
                        " Disc:Play"
                    } else if t.disc_avail != 0 {
                        " Disc:In"
                    } else {
                        ""
                    };
                    format!("{vol} {zone} {cap} H:{}K{disc}", t.stock_heap_free / 1024)
                }
                None if self.master_vol.is_some() || self.mute_mode != 0 => {
                    self.diagnostic_volume()
                }
                None => "Waiting for telemetry".into(),
            },
            "export_logs" => {
                if self.export_requested {
                    "Requested".into()
                } else {
                    "Send to USB".into()
                }
            }
            "update" if self.factory_home => match &self.telemetry {
                Some(t) if !t.fw_main_str().is_empty() => t.fw_main_str().into(),
                _ => "Check requirements".into(),
            },
            "custom_ready" if self.factory_home => self
                .update_blocked()
                .unwrap_or("Brake set · Source OFF")
                .into(),
            "firmware" if self.receiver_build => "8.11 reference".into(),
            "raw_joc" if self.receiver_build => "Decoded PCM".into(),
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
                if self.session_only() {
                    "Active (session)".into()
                } else {
                    "Saved".into()
                }
            }
            "calibrate" if s.calibration != [0; 4] => {
                if self.session_only() {
                    "Active (session)".into()
                } else {
                    "Saved".into()
                }
            }
            "load_audio" if self.factory_home && !s.has_sound() => "Pioneer memory".into(),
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
            "carplay" | "android" if self.factory_home => {
                let mode = if id == "carplay" {
                    Mode::Apple
                } else {
                    Mode::Android
                };
                match self.connection.filter(|conn| {
                    conn.active == Some(mode) && conn.step == avh_state::connection::Step::Transport
                }) {
                    Some(conn) if conn.allowed(mode) => "Session ready".into(),
                    Some(_) => "Session blocked".into(),
                    None => self.wireless_report().for_mode(mode).into(),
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
            k if k.starts_with("lag") => {
                let i = k[3..].parse::<usize>().unwrap();
                if self.factory_home {
                    self.ta_delay(i)
                } else {
                    format!("{:.2} ms", s.delay_ms(i))
                }
            }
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
    fn autoeq_review(&mut self, m: &Panel) {
        self.header("Auto EQ setup", true, m.factory_home);
        let t = self.p.t;
        let (position, select) = if m.settings.value("measure_seat") == 1 {
            (
                "Front right headrest",
                "Choose Front Right on the Pioneer screen.",
            )
        } else {
            (
                "Front left headrest",
                "Choose Front Left on the Pioneer screen.",
            )
        };
        let steps = [
            (
                position,
                "Center the mic on the headrest, facing forward.",
                select,
            ),
            (
                "Quiet cabin",
                "Disconnect your phone. Turn off the fan and close all windows.",
                "Check speaker wiring and amplifier levels before starting.",
            ),
            (
                "Loud test tones",
                "Start replaces prior Auto EQ settings and centers balance and fader.",
                "Exit and close the doors within 10 seconds of Start. Tap Stop to cancel.",
            ),
        ];
        for (i, (heading, line, detail)) in steps.into_iter().enumerate() {
            let y = 78 + i as i32 * 99;
            self.group_item(Area(106, y, 706, 95), i == 0, i == 2, t.rail);
            self.p.left(Area(128, y + 4, 664, 31), heading, 20, t.key);
            self.p.left(Area(128, y + 35, 664, 27), line, 17, t.text);
            self.p.left(Area(128, y + 62, 664, 27), detail, 17, t.text);
        }
        self.text_action(
            Area(110, 388, 206, 72),
            "Cancel",
            Act::Menu(Command::Back),
            false,
        );
        let next = Area(334, 388, 478, 72);
        if let Some(reason) = m.autoeq_setup_blocked() {
            self.p.label(next, reason, 18, t.hint);
        } else {
            self.text_action(next, "Open Pioneer setup", Act::AutoEqMeasure, true);
        }
    }
    fn update_review(&mut self, m: &Panel) {
        self.header("Firmware update", true, m.factory_home);
        let t = self.p.t;
        self.p.label(
            Area(114, 95, 694, 46),
            "Open Pioneer System Information?",
            25,
            t.text,
        );
        for (i, line) in [
            "Disconnect phones. Use only the official file for your model and region.",
            "Place it alone at the root of a FAT32 USB drive. Updates reset settings.",
            "Choose Firmware Update in Pioneer. Check model and version before Start.",
            "During the update, leave power and USB connected and avoid touching the screen.",
            "To cancel before Start, close Pioneer settings to return here.",
        ]
        .into_iter()
        .enumerate()
        {
            self.p
                .left(Area(126, 160 + i as i32 * 39, 676, 36), line, 17, t.text);
        }
        self.text_action(
            Area(110, 388, 206, 72),
            "Cancel",
            Act::Menu(Command::Back),
            false,
        );
        let open = Area(334, 388, 478, 72);
        if let Some(reason) = m.update_blocked() {
            self.p.label(open, reason, 18, t.hint);
        } else {
            self.text_action(
                open,
                "Open System Information",
                Act::Menu(Command::Confirm("updater")),
                true,
            );
        }
    }
    fn detail(&mut self, m: &Panel, id: Id) {
        if id == "stations" && self.radio_pty_panel(m) {
            return;
        }
        let p = page(id).unwrap();
        let t = self.p.t;
        let s = &m.settings;
        if id == "picture" {
            self.header(
                &format!(
                    "{} · {} · {}",
                    if m.factory_home && s.value("picture_source") != 0 {
                        "Preview"
                    } else {
                        "Picture"
                    },
                    s.picture_label(),
                    if s.mixer.night() { "Night" } else { "Day" }
                ),
                true,
                m.factory_home,
            )
        } else {
            self.header(section_title(m, p), true, m.factory_home)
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
            if pinned { t.on_shade } else { t.hint },
        );
        if !full {
            self.cmd(Area(star_x - 32, 7, 64, 64), Command::Pin(id))
        }
        if m.factory_home && id == "set_clock" {
            if m.review_clock().is_ok() {
                self.text_action(
                    Area(574, 10, 166, 60),
                    "Review",
                    Act::Menu(Command::Tap("apply_clock")),
                    true,
                );
            }
        } else if m.factory_home && matches!(id, "bluetooth" | "pairing") {
            let (name, view) = if id == "bluetooth" {
                ("Phone", View::HandsFree)
            } else {
                ("Pair phone", View::PairPhone)
            };
            self.text_action(
                Area(574, 10, 166, 60),
                name,
                Act::Menu(Command::Open(view)),
                true,
            );
        } else if m.factory_home && matches!(id, "camera_view" | "rear") {
            let r = Area(596, 10, 146, 60);
            if m.camera_can_open() {
                self.text_action(r, "Live view", Act::OpenCamera, true);
            } else {
                let status = match m.telemetry.as_ref().map(|t| t.cam_en) {
                    Some(1) => "Camera off",
                    Some(2) => "View locked",
                    _ => "Unavailable",
                };
                self.p.label(r, status, 16, t.hint);
            }
        } else if m.factory_home && id == "input" {
            if let Some(tel) = &m.telemetry {
                if tel.disc_avail != 0 || tel.front_source == 6 {
                    let r = Area(574, 10, 166, 60);
                    self.p.block(Area(r.0, r.cy() - 24, r.2, 48), 24, t.shade);
                    self.p.label(
                        r,
                        if tel.disc_active() {
                            "Disc · On"
                        } else {
                            "Open Disc"
                        },
                        17,
                        t.on_shade,
                    );
                    self.add(r, Act::DiscOpen);
                }
            }
        } else if m.factory_home && matches!(id, "distances" | "delayview" | "stereo") {
            self.text_action(
                Area(574, 10, 166, 60),
                "Time alignment",
                Act::Menu(Command::Open(View::Leaf("timing"))),
                true,
            );
        } else if m.factory_home
            && ((matches!(id, "speaker_output" | "measure")
                && m.telemetry
                    .as_ref()
                    .is_some_and(|tel| tel.front_source != 1))
                || m.demo_source_off().is_some()
                || m.tuner_source_off().is_some()
                || (id == "update" && m.update_source().is_ok_and(|source| source != 1)))
        {
            let r = Area(574, 10, 166, 60);
            self.p.block(Area(r.0, r.cy() - 24, r.2, 48), 24, t.rail);
            self.p.label(r, "Source OFF", 16, t.key);
            if let Some(tel) = &m.telemetry {
                self.add(r, Act::SourceOff(tel.front_source));
            }
        }
        if id == "music_filters" {
            self.music_filters(m, full);
            return;
        }
        if id == "debug_log" {
            self.debug_log_view(m, full);
            return;
        }
        if m.factory_home && id == "wheel_learn" {
            self.wheel_assignments(m);
            return;
        }
        if m.factory_home && id == "wheel" {
            self.steering_controls(m);
            return;
        }
        if m.factory_home && id == "calls" {
            self.hands_free(m);
            return;
        }
        if m.factory_home && id == "paired" {
            self.native_paired_view(m, full);
            return;
        }
        if m.factory_home && id == "guidance" {
            self.guidance(m, full);
            return;
        }
        if m.factory_home && id == "projection" {
            self.native_projection_view(m, full);
            return;
        }
        if m.factory_home && id == "joc_render" {
            self.choice_grid(m, "dolby_profile");
            self.p.note(
                Area(116, 424, 696, 40),
                "Presets change stereo EQ and tone across all sources.",
                16,
            );
            return;
        }
        if m.factory_home && id == "keys" {
            self.key_lights(m);
            return;
        }
        if m.factory_home && id == "flash" {
            self.mix_flash(m);
            return;
        }
        if m.factory_home && id == "formats" {
            self.phone_audio(m);
            return;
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
            self.p.t = t.reveal(self.motion.settings_reveal(i + 1).0);
            self.group_item(
                Area(x - 10, y + 2, 828 - x, h - 4),
                i == 0,
                i + 1 == p.rows.len(),
                self.p.t.rail,
            );
            self.row(m, r, Area(x, y, 812 - x, h));
            self.p.t = t;
            y += h;
        }
        self.p.note(
            Area(116, 428, 696, 39),
            if full && !(m.factory_home && matches!(id, "measure" | "autoeq" | "update")) {
                if m.session_only() {
                    "12 session favorites pinned. Unpin one to add another."
                } else {
                    "12 favorites saved. Unpin one to add another."
                }
            } else if m.factory_home {
                native_note(id, m).unwrap_or(p.note)
            } else if m.time_unset && id == "date_time" {
                "No board clock connected. Waiting for receiver time."
            } else if m.time_unset && id == "set_clock" {
                "No board RTC time reported yet."
            } else if m.receiver_build && id == "info" {
                "Display processor build. Installed firmware unknown."
            } else {
                p.note
            },
            15,
        )
    }
    fn phone_audio(&mut self, m: &Panel) {
        use crate::bridge::{AVH_PROJ_AA_MEDIA, AVH_PROJ_CP_AUDIO};
        let t = self.p.t;
        // Focus and BT pairing say nothing about the codec being played.
        // Show receiver capabilities independently from live activity.
        let tel = m.telemetry.as_ref();
        let focus = tel.map_or(0, |v| v.proj_audio_focus);
        for (i, (name, format, live)) in [
            ("Apple CarPlay", "Stereo", focus & AVH_PROJ_CP_AUDIO != 0),
            ("Android Auto", "Stereo PCM", focus & AVH_PROJ_AA_MEDIA != 0),
            (
                "Bluetooth",
                "Stereo · SBC / AAC",
                tel.is_some_and(|v| v.bt_connected != 0),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let (alpha, lift) = self.motion.settings_reveal(i + 1);
            let row = t.reveal(alpha);
            let y = 123 + i as i32 * 80 + lift;
            self.p.icon(Icon::Source(i as u8), 149, y, 28, row.key);
            self.p.left(Area(182, y - 28, 192, 56), name, 20, row.text);
            if live {
                let state = if i == 2 { "Connected" } else { "Audio focus" };
                self.p.label(Area(376, y - 24, 176, 48), state, 16, row.key);
            }
            self.p
                .right(Area(560, y - 28, 224, 56), format, 18, row.hint);
            if i < 2 {
                self.p.block(Area(182, y + 40, 602, 1), 0, row.edge);
            }
        }
        self.p.block(Area(116, 343, 692, 108), 24, t.rail);
        self.p
            .left(Area(140, 355, 640, 40), "Dolby Atmos", 20, t.text);
        self.p.note(
            Area(140, 395, 644, 38),
            "These inputs deliver stereo. The receiver can’t decode Atmos from them.",
            17,
        );
    }
    fn pair_phone(&mut self, m: &Panel) {
        self.header("Pair a phone", true, true);
        let t = self.p.t;
        let radio = m.telemetry.as_ref();
        let visible = radio.map(|v| v.bt_visibility);
        let full = radio.is_some_and(|v| v.bt_paired_count >= 5);
        let pairing = radio.is_some_and(|t| t.bt_pin_ready == 2);
        let busy = radio.is_some_and(phone::busy);
        let status = match visible {
            _ if pairing => "Pairing in progress",
            _ if busy => "Phone busy",
            _ if full => "Five saved phones",
            Some(1) => "Visible to nearby phones",
            Some(0) => "Bluetooth visibility is off",
            _ => "Waiting for Bluetooth",
        };
        self.p.block(Area(112, 82, 700, 104), 28, t.shade);
        self.p.icon(Icon::Source(2), 157, 134, 38, t.on_shade);
        self.p.left(Area(198, 91, 484, 46), status, 23, t.on_shade);
        let address = radio.map_or("", |v| v.bt_local_mac_str());
        self.p.left(
            Area(198, 136, 470, 32),
            if address.is_empty() {
                "AVH-Z5190BT"
            } else {
                address
            },
            16,
            t.on_shade,
        );
        if matches!(visible, Some(0 | 1)) && !busy && !full && !pairing {
            self.switch(751, 134, visible == Some(1));
            self.cmd(Area(112, 82, 700, 104), Command::Tap("visible"));
        }
        let steps = if pairing {
            [
                "A code appears here and on your phone. Pair only if they match.",
                "Accept only if they match and you started this pairing.",
            ]
        } else if busy {
            [
                "Wait for the current phone activity to finish.",
                "Then turn on visibility and search from your phone.",
            ]
        } else if full {
            [
                "Open Saved phones and remove an unused registration.",
                "Then return here to add your phone.",
            ]
        } else {
            [
                "Turn on visibility, then find the receiver in your phone’s Bluetooth list.",
                "Check that both screens show the same digits before accepting.",
            ]
        };
        for (i, step) in steps.iter().enumerate() {
            let y = 229 + i as i32 * 61;
            self.p.dot(139, y, 18., t.rail);
            self.p.label(
                Area(121, y - 18, 36, 36),
                if i == 0 { "1" } else { "2" },
                17,
                t.key,
            );
            self.p.left(Area(175, y - 26, 632, 52), step, 17, t.text);
        }
        self.p.note(
            Area(116, 321, 692, 50),
            if radio.is_some_and(|t| t.parking_brake == 1) {
                "Park and apply the parking brake to change the Bluetooth PIN."
            } else {
                "If your phone asks for a PIN, enter the receiver’s PIN on the phone."
            },
            16,
        );
        let r = if m.bt_pin_ready() {
            let edit = Area(470, 388, 342, 70);
            self.p.block(edit, 35, t.shade);
            self.p.label(edit, "Change PIN", 19, t.on_shade);
            self.cmd(edit, Command::Open(View::BluetoothPin));
            Area(112, 388, 342, 70)
        } else {
            Area(112, 388, 700, 70)
        };
        self.p.block(r, 35, t.key);
        self.p.label(
            r,
            &radio.map_or_else(
                || "Saved phones".into(),
                |v| format!("Saved phones   ·   {} / 5", v.bt_paired_count),
            ),
            19,
            t.on_key,
        );
        self.cmd(r, Command::Open(View::Leaf("paired")));
    }

    fn hands_free(&mut self, m: &Panel) {
        let t = self.p.t;
        let radio = m.telemetry.as_ref();
        let hfp = radio.map_or(0, |v| v.bt_hfp_state);
        let name = radio.map_or("", phone::hands_free_name);
        let status = match (radio, hfp) {
            (None, _) => "Waiting for Bluetooth",
            (Some(t), _) if phone::busy(t) => "Phone busy",
            (_, 0) => "No hands-free connection",
            _ => "Hands-free connected",
        };
        let can_dial = m.dial_ticket().is_some();
        let width = if can_dial { 382 } else { 550 };
        self.p.block(Area(112, 82, 700, 120), 32, t.shade);
        self.p
            .icon(Icon::Symbol('\u{e0cd}'), 167, 142, 38, t.on_shade);
        self.p.left(
            Area(217, 94, width, 53),
            if name.is_empty() { status } else { name },
            25,
            t.on_shade,
        );
        self.p.left(
            Area(217, 147, width, 34),
            if name.is_empty() {
                "Bluetooth hands-free"
            } else {
                status
            },
            17,
            t.on_shade,
        );
        if can_dial {
            self.text_action(
                Area(615, 104, 176, 76),
                "Dial pad",
                Act::Menu(Command::Open(View::Dial)),
                true,
            );
        }
        let answer = match m.bt_blocked("answer") {
            Some(reason) => Err(reason),
            None => Ok(m.bt_switch("answer") == Some(true)),
        };
        let ring = m
            .input_control("ring")
            .unwrap_or(Err("Unavailable"))
            .map(|v| v == 1);
        for (x, id, title, state) in [
            (112, "answer", "Auto answer", answer),
            (470, "ring", "Ring tone", ring),
        ] {
            let r = Area(x, 215, 342, 83);
            self.p.block(r, 24, t.rail);
            match state {
                Ok(enabled) => {
                    self.p.left(Area(x + 24, r.1, 195, r.3), title, 20, t.text);
                    self.switch(x + 282, r.cy(), enabled);
                    self.cmd(r, Command::Tap(id));
                }
                Err(reason) => {
                    self.p.left(Area(x + 24, 222, 294, 34), title, 19, t.text);
                    self.p.left(Area(x + 24, 257, 294, 32), reason, 16, t.hint);
                }
            }
        }
        for (x, label, view) in [
            (112, "Saved phones", View::Leaf("paired")),
            (470, "Pair phone", View::PairPhone),
        ] {
            let r = Area(x, 318, 342, 76);
            self.p.block(r, 28, t.shade);
            self.p.label(r, label, 19, t.on_shade);
            self.cmd(r, Command::Open(view));
        }
        self.text_action(
            Area(112, 407, 700, 60),
            "Phone & guidance audio",
            Act::Menu(Command::Open(View::Leaf("guidance"))),
            false,
        );
    }
    fn native_paired_view(&mut self, m: &Panel, full: bool) {
        use crate::bridge::{AVH_BT_CAP_AUDIO, AVH_BT_CAP_HFP};
        let t = self.p.t;
        let mut shown = 0usize;
        let saved_count = m
            .telemetry
            .as_ref()
            .map_or(0, |tel| (0..5).filter(|&i| !tel.bt_name_str(i).is_empty()).count());
        // Reserve a slim live-status banner above the cards and action bar below.
        let list_top = if saved_count >= 5 { 96 } else { 104 };
        let bottom = if saved_count >= 5 {
            378
        } else if full {
            364
        } else {
            392
        };
        if let Some(tel) = &m.telemetry {
            let audio_name = if tel.bt_connected != 0 && (1..=5).contains(&tel.bt_active_slot) {
                tel.bt_name_str(usize::from(tel.bt_active_slot - 1))
            } else {
                ""
            };
            let hfp_name = phone::hands_free_name(tel);
            let banner = if phone::busy(tel) {
                "Call or pairing in progress — wait before changing connections".into()
            } else if !audio_name.is_empty() && audio_name == hfp_name {
                format!("Connected: {audio_name} · Audio & Phone")
            } else if !audio_name.is_empty() && !hfp_name.is_empty() {
                format!("Audio: {audio_name} · Phone: {hfp_name}")
            } else if !audio_name.is_empty() {
                format!("Audio: {audio_name} · Phone not connected")
            } else if !hfp_name.is_empty() {
                format!("Phone: {hfp_name} · Audio not connected")
            } else {
                "Tap any saved phone to connect Audio & Phone".into()
            };
            self.p.text(
                Area(116, 70, 696, list_top - 72),
                &banner,
                16,
                if !audio_name.is_empty() || !hfp_name.is_empty() {
                    t.key
                } else {
                    t.hint
                },
                false,
                false,
            );
            let row = ((bottom - list_top) / saved_count.max(1) as i32).clamp(56, 92);
            for idx in 0..5 {
                let name = tel.bt_name_str(idx);
                if name.is_empty() {
                    continue;
                }
                let slot = (idx + 1) as u8;
                let y = list_top + row * shown as i32;
                let gap = if row > 64 { 4 } else { 2 };
                let audio_active = tel.bt_connected != 0 && tel.bt_active_slot == slot;
                let hfp_active = tel.bt_hfp_slot == slot && tel.bt_hfp_state != 0;
                let active = audio_active || hfp_active;
                let card_h = row - 2 * gap;
                self.p.block(
                    Area(112, y + gap, 700, card_h),
                    20,
                    if active { t.shade } else { t.rail },
                );
                // Leading Bluetooth status badge.
                let badge_cx = 144;
                let badge_cy = y + row / 2;
                self.p.dot(
                    badge_cx,
                    badge_cy,
                    18.,
                    if active { t.key } else { t.edge },
                );
                self.p.icon(
                    Icon::Symbol('\u{e1a7}'),
                    badge_cx,
                    badge_cy,
                    20,
                    if active { t.on_key } else { t.text },
                );
                let partial = audio_active != hfp_active;
                let info_w = if partial { 276 } else { 366 };
                let info_r = Area(112, y, info_w + 64, row);
                let top = y + row / 2 - 26;
                self.p.left(
                    Area(174, top, info_w, 30),
                    name,
                    21,
                    if active { t.on_shade } else { t.text },
                );
                let caps = tel.bt_slot_caps[idx];
                let sub = if audio_active && hfp_active {
                    "Audio & Phone connected".into()
                } else if audio_active {
                    "Audio connected · Phone off".into()
                } else if hfp_active {
                    "Phone connected · Audio off".into()
                } else {
                    let mut profs: Vec<&str> = Vec::new();
                    if (caps & AVH_BT_CAP_AUDIO) != 0 {
                        profs.push("Audio");
                    }
                    if (caps & AVH_BT_CAP_HFP) != 0 {
                        profs.push("Phone");
                    }
                    if profs.is_empty() {
                        format!("Slot {slot} · Tap to connect")
                    } else {
                        format!("Tap to connect · {}", profs.join(" + "))
                    }
                };
                self.p.text(
                    Area(174, top + 30, info_w, 22),
                    &sub,
                    14,
                    if active { t.on_shade } else { t.hint },
                    false,
                    false,
                );
                if phone::busy(tel) || tel.bt_generation == 0 {
                    let status = if phone::busy(tel) {
                        "Phone busy"
                    } else {
                        "Refreshing…"
                    };
                    self.p.label(Area(520, y, 286, row), status, 17, t.hint);
                    shown += 1;
                    continue;
                }
                let inner = (card_h - 12).max(40);
                let del_r = Area(714, y, 98, row);
                if !active {
                    // Whole card left of Delete connects both Audio & Phone.
                    let conn_r = Area(548, y, 160, row);
                    let pill = Area(conn_r.0, conn_r.cy() - inner / 2, conn_r.2, inner);
                    self.p.block(pill, inner / 2, t.key);
                    self.p.label(pill, "Connect", 19, t.on_key);
                    self.add(
                        Area(112, y, conn_r.0 + conn_r.2 - 112, row),
                        Act::BtConnect(slot),
                    );
                } else if partial {
                    // One profile connected: expose direct 1-tap connect for the
                    // missing profile plus Disconnect.
                    let add_r = Area(454, y, 118, row);
                    let add_pill = Area(add_r.0, add_r.cy() - inner / 2, add_r.2, inner);
                    self.p.block(add_pill, inner / 2, t.key);
                    self.p.label(
                        add_pill,
                        if !audio_active { "+ Audio" } else { "+ Phone" },
                        17,
                        t.on_key,
                    );
                    let add_act = if !audio_active {
                        Act::BtSelectDevice(slot)
                    } else {
                        Act::BtConnect(slot)
                    };
                    self.add(
                        Area(112, y, add_r.0 + add_r.2 - 112, row),
                        add_act,
                    );
                    let disc_r = Area(578, y, 132, row);
                    let disc_pill = Area(disc_r.0, disc_r.cy() - inner / 2, disc_r.2, inner);
                    self.p.block(disc_pill, inner / 2, t.rail);
                    self.p.label(disc_pill, "Disconnect", 16, t.text);
                    self.add(disc_r, Act::BtDisconnect(slot));
                } else {
                    // Both Audio & Phone connected.
                    let disc_r = Area(548, y, 160, row);
                    let disc_pill = Area(disc_r.0, disc_r.cy() - inner / 2, disc_r.2, inner);
                    self.p.block(disc_pill, inner / 2, t.key);
                    self.p.label(disc_pill, "Disconnect", 18, t.on_key);
                    self.add(info_r, Act::BtSelectDevice(slot));
                    self.add(disc_r, Act::BtDisconnect(slot));
                }
                self.p.label(
                    del_r,
                    "Delete",
                    17,
                    if active { t.on_shade } else { t.hint },
                );
                self.cmd(del_r, Command::Open(View::ForgetPhone(Some(slot))));
                shown += 1;
            }
        }
        if shown == 0 {
            self.p.icon(Icon::Source(2), 464, 152, 44, t.key);
            self.p.label(
                Area(116, 190, 696, 40),
                if m.telemetry.is_some() {
                    "No saved phones"
                } else {
                    "Loading saved phones…"
                },
                24,
                t.text,
            );
            self.p.text(
                Area(116, 234, 696, 36),
                "Tap Pair phone below, then select AVH-Z5190BT on your phone.",
                18,
                t.hint,
                false,
                true,
            );
        }
        let bar_h = if saved_count >= 5 { 64 } else { 72 };
        for (x, label, view) in [
            (112, "Pair phone", View::PairPhone),
            (348, "Pairing settings", View::Leaf("pairing")),
            (584, "Phone", View::HandsFree),
        ] {
            let r = Area(x, bottom + 4, 228, bar_h);
            let primary = view == View::PairPhone;
            self.p.block(
                r,
                if primary { bar_h / 2 } else { 24 },
                if primary { t.key } else { t.shade },
            );
            self.p
                .label(r, label, 20, if primary { t.on_key } else { t.on_shade });
            self.cmd(r, Command::Open(view));
        }
        if full {
            self.p.note(
                Area(116, bottom + bar_h + 6, 696, 30),
                "12 favorites pinned. Unpin one to add another.",
                15,
            );
        }
    }
    fn native_projection_view(&mut self, m: &Panel, full: bool) {
        let t = self.p.t;
        let cp_status = m.menu_readout(item("carplay").unwrap(), 0);
        let aa_status = m.menu_readout(item("android").unwrap(), 0);
        for (r, title, status, id) in [
            (
                Area(116, 78, 340, 62),
                "Apple CarPlay",
                cp_status,
                "carplay",
            ),
            (Area(472, 78, 340, 62), "Android Auto", aa_status, "android"),
        ] {
            let connected = status == "Session ready";
            self.p.block(
                Area(r.0, r.1 + 2, r.2, r.3 - 4),
                16,
                if connected { t.shade } else { t.rail },
            );
            self.p.left(
                Area(r.0 + 16, r.1 + 6, r.2 - 32, 26),
                title,
                17,
                if connected { t.on_shade } else { t.text },
            );
            self.p.text(
                Area(r.0 + 16, r.1 + 32, r.2 - 32, 24),
                &status,
                14,
                if connected { t.on_shade } else { t.hint },
                false,
                false,
            );
            self.cmd(r, Command::Tap(id));
        }

        // The stock label may contain a track title or device ID. Use the
        // confirmed projection mode for the session name.
        self.p.block(Area(116, 148, 696, 58), 14, t.rail);
        let (phone_label, focus_label, wifi_label, hfp_label) = match &m.telemetry {
            Some(tel) => {
                let active = m
                    .connection
                    .filter(|s| s.step == avh_state::connection::Step::Transport)
                    .and_then(|s| s.active.filter(|mode| s.allowed(*mode)));
                let p = match active {
                    Some(Mode::Apple) => "Apple CarPlay".to_string(),
                    Some(Mode::Android) => "Android Auto".to_string(),
                    None if !phone::active_name(tel).is_empty() => {
                        format!("Bluetooth · {}", phone::active_name(tel))
                    }
                    None if tel.bt_hfp_state != 0 => "Bluetooth hands-free".into(),
                    None => "No active phone session".into(),
                };
                let f = tel.proj_focus_summary();
                let w = tel.wifi_label().to_string();
                let h = match (tel.bt_hfp_state, tel.bt_hfp_slot) {
                    (0, _) => "Idle".into(),
                    (_, slot @ 1..=5) => format!("Active (Slot {slot})"),
                    _ => "Active".into(),
                };
                (p, f, w, h)
            }
            None => (
                "Waiting for phone status".into(),
                "Idle".into(),
                m.wireless_report().label().into(),
                "Unknown".into(),
            ),
        };
        self.p
            .left(Area(132, 152, 340, 26), &phone_label, 16, t.text);
        self.p
            .note(Area(132, 178, 340, 22), "Connected session", 13);
        self.p.label(
            Area(478, 150, 320, 54),
            &format!("Focus: {focus_label}"),
            15,
            t.key,
        );

        // Row 3: Smartphone setup (iPhone/CarPlay=2, Android=3, Other=4)
        let sm = if (2..=4).contains(&m.smartphone_mode) {
            m.smartphone_mode
        } else {
            m.telemetry.as_ref().map_or(0, |tel| tel.smartphone_mode)
        };
        self.p.text(
            Area(116, 220, 208, 52),
            "Smartphone setup",
            17,
            t.text,
            false,
            false,
        );
        for (r, label, mode) in [
            (Area(332, 216, 154, 60), "iPhone", 2u8),
            (Area(494, 216, 154, 60), "Android", 3u8),
            (Area(656, 216, 156, 60), "Other", 4u8),
        ] {
            let on = sm == mode;
            self.p.block(
                Area(r.0, r.cy() - 22, r.2, 44),
                22,
                if on { t.shade } else { t.rail },
            );
            self.p
                .label(r, label, 16, if on { t.on_shade } else { t.key });
            self.add(r, Act::SmartphoneMode(mode));
        }

        self.rule(284);
        self.projection_preferences(m);
        let mtp_r = Area(596, 286, 216, 60);
        self.p
            .left(Area(610, mtp_r.cy() - 22, 122, 44), "USB MTP", 17, t.text);
        self.switch(778, mtp_r.cy(), m.settings.value("usb_mtp") == 1);
        self.cmd(mtp_r, Command::Tap("usb_mtp"));
        self.rule(350);

        // Row 5: Wi-Fi & HFP status strip
        self.p.icon(Icon::Wireless, 140, 383, 22, t.hint);
        self.p.note(Area(166, 360, 336, 46), &wifi_label, 16);
        self.text_action(
            Area(510, 352, 294, 64),
            &format!("Phone · {hfp_label}"),
            Act::Menu(Command::Open(View::HandsFree)),
            true,
        );

        self.p.note(
            Area(116, 428, 696, 39),
            if full && m.session_only() {
                "12 session favorites pinned. Unpin one to add another."
            } else if full {
                "12 favorites saved. Unpin one to add another."
            } else {
                native_note("projection", m).unwrap_or("")
            },
            15,
        );
    }
    fn debug_log_view(&mut self, m: &Panel, full: bool) {
        let t = self.p.t;
        self.p.block(Area(116, 78, 696, 276), 12, t.rail);
        let total = m.debug_log.len();
        if total == 0 {
            self.p.label(
                Area(128, 194, 672, 44),
                "No debug events recorded yet",
                19,
                t.hint,
            );
        } else {
            let visible = 10usize;
            let max_off = total.saturating_sub(visible);
            let off = m.log_scroll.min(max_off);
            let end = total.saturating_sub(off);
            let start = end.saturating_sub(visible);
            for (row, line) in m.debug_log.iter().skip(start).take(end - start).enumerate() {
                self.p.text(
                    Area(130, 86 + 26 * row as i32, 668, 26),
                    line,
                    14,
                    t.text,
                    false,
                    false,
                );
            }
        }
        for (r, label, act, shaded) in [
            (Area(116, 362, 160, 60), "Newer", Act::LogScroll(-4), false),
            (Area(290, 362, 160, 60), "Older", Act::LogScroll(4), false),
            (
                Area(464, 362, 174, 60),
                "Export USB",
                Act::Menu(Command::Tap("export_logs")),
                true,
            ),
            (
                Area(652, 362, 160, 60),
                "Clear log",
                Act::Menu(Command::Tap("log_clear")),
                false,
            ),
        ] {
            self.p.block(
                Area(r.0, r.cy() - 24, r.2, 48),
                24,
                if shaded { t.shade } else { t.rail },
            );
            self.p
                .label(r, label, 16, if shaded { t.on_shade } else { t.key });
            self.add(r, act);
        }
        let footer = if full && m.session_only() {
            "12 session favorites pinned. Unpin one to add another.".into()
        } else if full {
            "12 favorites saved. Unpin one to add another.".into()
        } else {
            format!(
                "{total} / {} events buffered  ·  Scroll offset {}",
                crate::bridge::LOG_CAP,
                m.log_scroll
            )
        };
        self.p.note(Area(116, 428, 696, 39), &footer, 15);
    }
    pub fn menu(&mut self, m: &Panel) {
        let t = self.p.t;
        match m.menu.current() {
            None => {
                self.header("Settings", false, m.factory_home);
                if m.factory_home {
                    // Keep visual pill and hitbox inside the Volume HUD clear rect (x=102..624, y=0..66).
                    let r = Area(340, 10, 276, 56);
                    self.p.block(Area(r.0, r.cy() - 24, r.2, 48), 24, t.rail);
                    self.p.label(r, "Steering wheel", 20, t.key);
                    self.cmd(r, Command::Open(View::Leaf("wheel")));
                }
                self.tiles(
                    false,
                    (0..groups().len() + 1).map(|i| match groups().get(i) {
                        Some(g) => (g.title, g.icon, View::Category(i)),
                        None => ("Favorites", "f09a", View::Favorites),
                    }),
                )
            }
            Some(View::Category(i)) => {
                let g = &groups()[i];
                self.back_button(m.factory_home);
                self.p.left(Area(178, 6, 624, 36), g.title, 24, t.text);
                let summary = match (m.factory_home, g.id) {
                    (true, "spatial") => "Presets, stereo effects and phone audio",
                    (true, "phones") => "Phone, pairing and calls",
                    _ => g.summary,
                };
                self.p.note(Area(178, 41, 624, 30), summary, 16);
                self.tiles(
                    g.sections.len() > 8,
                    g.sections
                        .iter()
                        .map(|p| (section_title(m, p), p.icon, View::Leaf(p.id))),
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
                        if m.session_only() {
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
                        m.settings.favorites.len() > 8,
                        m.settings
                            .favorites
                            .iter()
                            .filter_map(|k| page(k))
                            .map(|p| (section_title(m, p), p.icon, View::Leaf(p.id)))
                            .collect::<Vec<_>>()
                            .into_iter(),
                    )
                }
            }
            Some(View::PairPhone) => self.pair_phone(m),
            Some(View::BluetoothPin) => self.bluetooth_pin(m),
            Some(View::Dial) => self.dial_pad(m),
            Some(View::HandsFree) => {
                self.header("Phone", true, true);
                self.hands_free(m);
            }
            Some(View::ForgetPhone(slot)) => self.forget_phone(m, slot),
            Some(View::AutoEqReview) => self.autoeq_review(m),
            Some(View::UpdateReview) => self.update_review(m),
            Some(View::ClockReview { expected, target }) => self.clock_review(m, expected, target),
            Some(View::WheelSetup(target)) => self.wheel_setup_page(m, target),
            Some(View::WheelKey {
                slot,
                mode,
                from,
                to,
            }) => self.wheel_key(m, slot, mode, from, to),
            Some(View::RadioScan { .. }) => self.radio_review(m),
            Some(View::Leaf(id)) => self.detail(m, id),
            Some(View::Choices(id)) => self.choices(m, id),
            Some(View::Reset(id)) => {
                self.header(item(id).unwrap().label, true, m.factory_home);
                let (title, detail, button) = match (m.factory_home, id) {
                    (true, "reset_picture") => (
                        "Clear this picture profile?",
                        "Clears day and night overrides and may change Pioneer brightness.",
                        "Clear",
                    ),
                    (true, "save_audio") => (
                        "Save to Pioneer sound memory?",
                        "Saves current sound settings to Pioneer memory and updates session copy.",
                        "Save",
                    ),
                    (true, "load_audio") => (
                        "Load saved Pioneer sound?",
                        "Loads saved sound settings from Pioneer memory (and session copy if set).",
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
                        if m.session_only() {
                            "Resets display and touch for this session and may change Pioneer brightness."
                        } else {
                            "Resets display and touch and may change Pioneer brightness."
                        },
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
                let disc = m.factory_home && matches!(id, "code_0" | "code_1" | "code_2");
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
                        11 => (
                            "Apply".into(),
                            Command::AcceptCode(id),
                            if disc {
                                m.language_entry(id).is_some()
                            } else {
                                digits.len() == 4
                            },
                        ),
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
                        if live && i == 11 {
                            t.on_shade
                        } else if live {
                            t.key
                        } else {
                            t.hint
                        },
                    );
                    if live {
                        self.cmd(r, cmd);
                    }
                }
                let prompt = if disc {
                    match m.video_control(id) {
                        Some(Err(reason)) => reason,
                        _ if digits.len() == 4 && m.language_entry(id).is_none() => {
                            "Use 01–26 per letter"
                        }
                        _ => "Language code",
                    }
                } else {
                    "Enter four digits"
                };
                self.p.label(Area(470, 138, 330, 45), prompt, 19, t.hint);
                self.p.label(
                    Area(470, 196, 330, 64),
                    &format!("{digits:_<4}"),
                    40,
                    t.text,
                );
                let current = if disc {
                    format!("Receiver   {}", m.dvd_label(id))
                } else {
                    let label = if m.factory_home {
                        "Session code"
                    } else {
                        "Saved code"
                    };
                    format!("{label}   {:04}", m.settings.value(id))
                };
                self.p.note(Area(485, 280, 320, 45), &current, 17);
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
                            if m.session_only() {
                                "Tap the center of each target · Active for this session only"
                            } else {
                                "Tap the center of each target · Kept across restarts"
                            },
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
                        if m.session_only() {
                            "Touch calibration active"
                        } else {
                            "Touch calibration saved"
                        },
                        23,
                        t.text,
                    );
                    if m.session_only() {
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
