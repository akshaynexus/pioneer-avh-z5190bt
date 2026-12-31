//! Receiver-only settings. Portable builds keep the local playback monitor.
use super::{Act, Area, Command, Frame, Icon, Panel};
use crate::bridge::{NativeTelemetry, AVH_MUTE_ATT, AVH_MUTE_CLEAR, AVH_MUTE_MUTED};
use alloc::{format, string::String};

fn android_level_lock(t: &NativeTelemetry) -> Option<&'static str> {
    if t.front_source != 16
        || t.aap_connected != 1
        || t.aap_allowed != 1
        || !matches!(t.carplay_raw, 0 | 3)
    {
        return Some("Play Android Auto");
    }
    if t.parking_brake != 2 {
        return Some("Park to edit");
    }
    if t.top_window != 43
        || t.cam_mode != 0
        || t.ext_mode != 0
        || t.vol_osd_active != 0
        || !t.autoeq_idle()
        || super::phone::busy(t)
        || t.proj_audio_focus != crate::bridge::AVH_PROJ_AA_MEDIA
    {
        return Some("Music only");
    }
    (!(-4..=4).contains(&t.sla_db)).then_some("Waiting for level")
}

/// SLA has a single current-input register. The catalog also lists inputs for
/// which the receiver does not expose an unambiguous audio source in telemetry.
/// IDs are Pioneer system sources (sources.h and docs/SOURCE-ROUTING.md).
pub(crate) fn active_sla_row(t: &NativeTelemetry) -> Option<&'static str> {
    if t.ext_mode != 0 || !(-4..=4).contains(&t.sla_db) {
        return None;
    }
    match t.front_source {
        2 if t.radio_family == 2
            && t.radio_subband <= 2
            && super::radio_settings::parked(t).is_ok() =>
        {
            Some("src_am")
        }
        6 if (2..=18).contains(&t.disc_form) => Some("src_disc"),
        13 => Some("src_av"),
        14 => Some("src5"),
        // The controller invalidates sla_db when the USB media type is ineligible.
        // usb_dev_type describes a different getter.
        16 if t.aap_connected == 0 => Some("src4"),
        16 if android_level_lock(t).is_none() => Some("src1"),
        22 => Some("src2"),
        _ => None,
    }
}

// Keyboard code order is independent of the portable language catalog.
// IDs and labels come from 0x20cd0070 and 0x20cd0090 in the stock UI.
const KEYBOARD_LANGUAGES: [(u8, &str); 20] = [
    (15, "Arabic"),
    (13, "Chinese (Simpl.)"),
    (14, "Chinese (Trad.)"),
    (6, "Dutch"),
    (4, "English"),
    (5, "English (UK)"),
    (10, "Finnish"),
    (0, "French"),
    (19, "French (Canada)"),
    (1, "German"),
    (2, "Greek"),
    (16, "Hebrew"),
    (7, "Italian"),
    (18, "Japanese"),
    (8, "Norwegian"),
    (12, "Portuguese"),
    (3, "Russian"),
    (11, "Spanish"),
    (9, "Swedish"),
    (17, "Thai"),
];

pub(super) fn keyboard_label(index: i16) -> &'static str {
    KEYBOARD_LANGUAGES
        .get(index as usize)
        .map_or("Unavailable", |&(_, label)| label)
}

fn input_wire(id: &str, index: i16) -> Option<i32> {
    let i = index as usize;
    match id {
        "signal_av" | "signal_aux" => crate::bridge::CAMERA_FORMATS.get(i).copied().map(i32::from),
        "keyboard_lang_id" => KEYBOARD_LANGUAGES
            .get(i)
            .map(|&(raw, _)| i32::from(raw) + 1),
        "mute" => [3, 2, 1].get(i).copied(),
        "duration" => [1, 2, 3, 4, 5, 6, 7].get(i).copied(),
        "effect" => [1, 2, 3].get(i).copied(),
        _ => [1, 2].get(i).copied(),
    }
}

/// Input switches and choices always render the confirmed snapshot. A local
/// preference, profile load or reset cannot supply the value for a write.
impl Panel {
    pub(super) fn input_control(&self, id: &str) -> Option<Result<i16, &'static str>> {
        if let Some(value) = self.video_control(id) {
            return Some(value);
        }
        if !self.factory_home
            || !matches!(
                id,
                "av_input"
                    | "beep"
                    | "ring"
                    | "signal_av"
                    | "signal_aux"
                    | "app_radio"
                    | "auto_mix"
                    | "demo"
                    | "side"
                    | "aa_launch"
                    | "mute"
                    | "keyboard_lang_id"
                    | "duration"
                    | "mix_display"
                    | "cut_in"
                    | "effect"
            )
        {
            return None;
        }
        Some(self.input_index(id))
    }

    fn input_index(&self, id: &str) -> Result<i16, &'static str> {
        let index = self.parked_input_index(id)?;
        if id == "demo" && self.telemetry.as_ref().is_some_and(|t| t.front_source != 1) {
            return Err("Source OFF required");
        }
        Ok(index)
    }

    fn parked_input_index(&self, id: &str) -> Result<i16, &'static str> {
        let t = self.telemetry.as_ref().ok_or("Waiting for Pioneer")?;
        let value = match id {
            "av_input" if t.av_input == 3 => return Err("Second camera"),
            "av_input" if t.av_input == 4 => return Err("Source · Pioneer"),
            "av_input" => t.av_input,
            "beep" => t.beep,
            "ring" => t.bt_ring,
            "auto_mix" => t.auto_mix,
            "demo" => t.demo,
            "signal_av" if t.av_input != 2 => return Err("AV input required"),
            "signal_aux" if t.aux_en != 2 => return Err("AUX input required"),
            "signal_av" => t.av_signal,
            "signal_aux" => t.aux_signal,
            "app_radio" | "aa_launch" if t.smartphone_mode != 3 => return Err("Select Android"),
            "app_radio" => t.app_radio,
            "side" if !matches!(t.smartphone_mode, 2 | 3) => return Err("Select phone type"),
            "side" => t.driver_side,
            "aa_launch" => t.aa_launch,
            "mute" => t.mute_level,
            "keyboard_lang_id" if t.smartphone_mode != 2 => return Err("Select iPhone"),
            "keyboard_lang_id" => t.keyboard_lang,
            "duration" | "mix_display" | "cut_in" | "effect" if t.front_source != 16 => {
                return Err("Play USB audio")
            }
            "duration" | "mix_display" | "cut_in" | "effect" if t.mix_effects & 0x8000 != 0 => {
                return Err("Waiting for effects")
            }
            "duration" => t.mix_duration,
            "mix_display" => t.mix_display,
            "cut_in" => t.mix_cut,
            "effect" => t.mix_style,
            _ => return Err("Unavailable"),
        };
        let index = (0..KEYBOARD_LANGUAGES.len() as i16)
            .find(|&i| input_wire(id, i) == Some(i32::from(value)))
            .ok_or("Unavailable")?;
        if t.parking_brake != 2 {
            return Err(match id {
                "signal_av" | "signal_aux" | "app_radio" | "side" | "mute" | "keyboard_lang_id"
                | "duration" | "effect" => "Park to edit",
                _ if index == 1 => "On · Park to edit",
                _ => "Off · Park to edit",
            });
        }
        self.parked_receiver()?;
        if id == "ring" && t.bt_pin_ready != 1 {
            return Err("Locked by Pioneer");
        }
        if id == "av_input" && t.front_source == 13 {
            return Err("AV is playing");
        }
        Ok(index)
    }

    pub(super) fn parked_receiver(&self) -> Result<&NativeTelemetry, &'static str> {
        let t = self.telemetry.as_ref().ok_or("Waiting for Pioneer")?;
        if t.parking_brake != 2 {
            return Err("Park to edit");
        }
        if super::phone::busy(t)
            || !t.autoeq_idle()
            || !(1..=34).contains(&t.front_source)
            || t.top_window != 43
            || t.cam_mode != 0
            || t.ext_mode != 0
            || !matches!(t.carplay_raw, 0 | 3)
            || t.aap_connected != 0
        {
            return Err("Locked by Pioneer");
        }
        Ok(t)
    }

    pub(crate) fn demo_source_off(&self) -> Option<u8> {
        if self.menu.current() != Some(super::View::Leaf("general")) {
            return None;
        }
        self.parked_input_index("demo").ok()?;
        let front = self.telemetry.as_ref()?.front_source;
        (front != 1).then_some(front)
    }

    pub(crate) fn input_request(&self, cmd: Command) -> Option<(u32, i32, i32)> {
        use super::View;
        use crate::bridge::{
            AVH_ACT_AA_LAUNCH, AVH_ACT_APP_RADIO, AVH_ACT_AUTO_MIX, AVH_ACT_AUX_SIGNAL,
            AVH_ACT_AV_INPUT, AVH_ACT_AV_SIGNAL, AVH_ACT_BEEP, AVH_ACT_BT_RING, AVH_ACT_DEMO,
            AVH_ACT_DRIVER_SIDE, AVH_ACT_KEYBOARD_LANG, AVH_ACT_MIX_CUT, AVH_ACT_MIX_DISPLAY,
            AVH_ACT_MIX_DURATION, AVH_ACT_MIX_STYLE, AVH_ACT_MUTE_LEVEL,
        };
        if !self.factory_home || self.page != crate::ui::Page::Settings {
            return None;
        }
        let (id, op, choice) = match (self.menu.current()?, cmd) {
            (View::Leaf("input"), Command::Tap("av_input")) => ("av_input", AVH_ACT_AV_INPUT, None),
            (View::Leaf("general" | "speaker_output"), Command::Tap("beep")) => {
                ("beep", AVH_ACT_BEEP, None)
            }
            (View::Leaf("general"), Command::Tap("demo")) => ("demo", AVH_ACT_DEMO, None),
            (View::Leaf("mix"), Command::Tap("mix_display")) => {
                ("mix_display", AVH_ACT_MIX_DISPLAY, None)
            }
            (View::Leaf("mix"), Command::Tap("cut_in")) => ("cut_in", AVH_ACT_MIX_CUT, None),
            (View::Leaf("projection"), Command::Tap("aa_launch")) => {
                ("aa_launch", AVH_ACT_AA_LAUNCH, None)
            }
            (View::Leaf("speaker_output"), Command::Tap("auto_mix")) => {
                ("auto_mix", AVH_ACT_AUTO_MIX, None)
            }
            (View::Leaf("calls") | View::HandsFree, Command::Tap("ring")) => {
                ("ring", AVH_ACT_BT_RING, None)
            }
            (View::Choices(open), Command::Choose(id, index)) if open == id => {
                let op = match id {
                    "app_radio" => AVH_ACT_APP_RADIO,
                    "signal_av" => AVH_ACT_AV_SIGNAL,
                    "signal_aux" => AVH_ACT_AUX_SIGNAL,
                    "side" => AVH_ACT_DRIVER_SIDE,
                    "mute" => AVH_ACT_MUTE_LEVEL,
                    "duration" => AVH_ACT_MIX_DURATION,
                    "effect" => AVH_ACT_MIX_STYLE,
                    "keyboard_lang_id" => AVH_ACT_KEYBOARD_LANG,
                    _ => return None,
                };
                (id, op, Some(index))
            }
            _ => return None,
        };
        let current = self.input_index(id).ok()?;
        let target = choice.unwrap_or(1 - current);
        if id == "effect" && target == 2 && self.telemetry.as_ref()?.mix_needs_cut != 0 {
            return None;
        }
        Some((op, input_wire(id, target)?, input_wire(id, current)?))
    }
}

impl Frame {
    pub(super) fn keyboard_choices(&mut self, m: &Panel) {
        let id = "keyboard_lang_id";
        let selected = m.input_index(id);
        for (i, &(_, label)) in KEYBOARD_LANGUAGES.iter().enumerate() {
            let hit = Area(
                116 + 176 * (i % 4) as i32,
                78 + 68 * (i / 4) as i32,
                168,
                68,
            );
            let (opacity, lift) = self.motion.settings_reveal(1 + i / 4);
            let t = self.p.t.reveal(opacity);
            let r = Area(hit.0, hit.1 + 4 + lift, hit.2, hit.3 - 8);
            let on = selected == Ok(i as i16);
            self.p.block(r, 18, if on { t.shade } else { t.rail });
            let ink = if on {
                t.on_shade
            } else if selected.is_ok() {
                t.text
            } else {
                t.hint
            };
            self.p.label(r, label, 16, ink);
            if selected.is_ok() {
                self.cmd(hit, Command::Choose(id, i as i16));
            }
        }
        self.p.note(
            Area(116, 428, 696, 39),
            selected
                .err()
                .unwrap_or("Match the AppRadio keyboard to your iPhone language."),
            15,
        );
    }

    pub(super) fn projection_preferences(&mut self, m: &Panel) {
        let t = self.p.t;
        let side = Area(116, 286, 220, 60);
        self.p
            .left(Area(128, 286, 204, 30), "Driver position", 17, t.text);
        let value = match m.input_index("side") {
            Ok(i) => {
                self.cmd(side, Command::Tap("side"));
                self.p.icon(Icon::Next, 312, side.cy(), 21, t.key);
                if i == 0 {
                    "Left"
                } else {
                    "Right"
                }
            }
            Err(reason) => reason,
        };
        self.p.left(Area(128, 314, 178, 30), value, 15, t.hint);

        let launch = Area(346, 286, 240, 60);
        self.p
            .left(Area(356, 286, 148, 30), "Android Auto", 17, t.text);
        let value = match m.input_index("aa_launch") {
            Ok(i) => {
                self.cmd(launch, Command::Tap("aa_launch"));
                self.switch(546, launch.cy(), i == 1);
                "Auto-launch"
            }
            Err(reason) => reason,
        };
        self.p.left(Area(356, 314, 222, 30), value, 15, t.hint);
    }
}

// Live time alignment is deliberately separate from the portable integer-cm
// calculator. Only AVH readback can provide half-centimetres and channel locks.
pub(super) fn ta_channel(id: &str) -> Option<usize> {
    ["dist0", "dist1", "dist2", "dist3", "dist4"]
        .iter()
        .position(|&row| row == id)
}

fn distance(t: &NativeTelemetry, ch: usize) -> Option<u8> {
    let step = *t.ta_steps.get(ch)?;
    (t.ta_mask & (1 << ch) != 0
        && step <= 140
        && matches!(t.speaker_mode, 1 | 2)
        && matches!(t.listen_pos, 1 | 2)
        && !(matches!(ch, 2 | 3) && t.speaker_mode == 1 && t.rear_out != 1))
        .then_some(step)
}

impl Panel {
    pub(crate) fn ta_request(&self, cmd: Command) -> Option<(u32, i32, i32)> {
        use crate::bridge::{AVH_ACT_TA_SET, AVH_ACT_TA_STEP};
        let t = self.telemetry.as_ref()?;
        if !self.factory_home
            || !t.autoeq_idle()
            || t.ta_mask & 0x80 == 0
            || t.ext_mode != 0
            || !matches!(t.speaker_mode, 1 | 2)
            || !matches!(t.listen_pos, 1 | 2)
            || self.settings.value("seat") != i16::from(t.listen_pos)
        {
            return None;
        }
        let context = (i32::from(t.speaker_mode) << 16) | (i32::from(t.listen_pos) << 8);
        match (self.menu.current(), cmd) {
            (Some(super::View::Leaf("timing")), Command::Tap("time_align"))
                if matches!(t.ta_mode, 1 | 2) =>
            {
                let mode = i32::from(t.ta_mode);
                Some((AVH_ACT_TA_SET, 3 - mode, context | mode))
            }
            (Some(super::View::Leaf("distances")), Command::Delta(id, d @ (-1 | 1)))
                if t.ta_mode == 2 =>
            {
                let ch = ta_channel(id)?;
                let step = distance(t, ch)?;
                if !(0..=140).contains(&(i16::from(step) + d)) {
                    return None;
                }
                let code = 2 * ch as i32 + i32::from(d > 0);
                Some((AVH_ACT_TA_STEP, code, context | i32::from(step)))
            }
            _ => None,
        }
    }

    pub(super) fn ta_note(&self) -> &'static str {
        match self.telemetry.as_ref() {
            Some(t) if matches!(t.autoeq_status, 2..=4) => {
                "Auto EQ is measuring. Wait for Pioneer to finish."
            }
            Some(t) if t.ext_mode != 0 => "Exit external mode to adjust time alignment.",
            Some(t) if !matches!(t.listen_pos, 1 | 2) => {
                "Select Front left or Front right in Time alignment to adjust distances."
            }
            Some(t) if t.ta_mode == 1 && t.ta_mask & 0x80 != 0 => {
                "Turn on time alignment to adjust speaker distances."
            }
            Some(t) if t.ta_mode == 2 && t.ta_mask & 0x80 != 0 => {
                "Each tap requests 2.5 cm. Values follow the receiver."
            }
            _ => "Waiting for Pioneer time alignment controls.",
        }
    }

    pub(super) fn ta_delay(&self, ch: usize) -> String {
        let Some(t) = self.telemetry.as_ref().filter(|t| t.ta_mode == 2) else {
            return "Unavailable".into();
        };
        let Some(step) = distance(t, ch) else {
            return "Unavailable".into();
        };
        let far = (0..5).filter_map(|i| distance(t, i)).max().unwrap_or(step);
        let ms = f32::from(far - step) * 25.0 / 343.0;
        format!("{ms:.2} ms")
    }

    /// Check both when rendering and on release, including an already open list.
    pub(super) fn native_audio_blocked(&self, id: &str) -> Option<&'static str> {
        if super::PCM_CONTROLS.contains(&id) {
            return self.music_lock(id).map(super::music::MusicLock::reason);
        }
        if !self.factory_home {
            return None;
        }
        let t = self.telemetry.as_ref();
        match id {
            "src0" | "src_app" => Some("No verified input"),
            "src1" => t.map_or(Some("Play Android Auto"), android_level_lock),
            "src_am" => match t {
                Some(t) if t.front_source == 2 && t.radio_family == 2 && t.radio_subband <= 2 => {
                    super::radio_settings::parked(t)
                        .err()
                        .or_else(|| (active_sla_row(t) != Some(id)).then_some("Waiting for level"))
                }
                _ => Some("Tune to AM"),
            },
            "src2" | "src4" | "src5" | "src_disc" | "src_av" => {
                (t.and_then(active_sla_row) != Some(id)).then_some("Active input only")
            }
            "front_hp" | "rear_hp" | "hp_order" => match t {
                Some(t) if t.speaker_mode == 2 => Some("Standard mode only"),
                Some(t) if t.speaker_mode == 1 => {
                    (id == "rear_hp" && t.rear_out != 1).then_some("Rear output required")
                }
                _ => Some("Waiting for unit"),
            },
            "gain0" | "gain1" | "gain2" | "gain3" => {
                let channel = usize::from(id.as_bytes()[4] - b'0');
                match t {
                    Some(t) if t.speaker_mode == 1 && channel >= 2 && t.rear_out != 1 => {
                        Some("Rear output required")
                    }
                    Some(t)
                        if matches!(t.speaker_mode, 1 | 2)
                            && (-24..=10).contains(&t.spk_levels[channel]) =>
                    {
                        None
                    }
                    _ => Some("Waiting for unit"),
                }
            }
            "rear_output" if !self.rear_output_allowed() => match t {
                Some(t) if t.speaker_mode == 2 => Some("Standard mode only"),
                Some(t) if t.ext_mode != 0 => Some("Exit CarPlay/AA first"),
                Some(t) if t.front_source != 1 => Some("Source OFF required"),
                _ => Some("Standard + Source OFF"),
            },
            _ => None,
        }
    }

    pub(super) fn diagnostic_volume(&self) -> String {
        let level = self
            .master_vol
            .map_or_else(|| "--".into(), |v| format!("{v}"));
        let state = match self.mute_mode {
            AVH_MUTE_CLEAR => "",
            AVH_MUTE_MUTED => " Mute",
            AVH_MUTE_ATT => " ATT",
            _ => " ?",
        };
        format!("Vol:{level}{state}")
    }
}

impl Frame {
    pub(super) fn ta_distance_row(
        &mut self,
        m: &Panel,
        b: Area,
        id: &'static str,
        label: &str,
        ch: usize,
    ) {
        let t = self.p.t;
        let y = b.cy();
        self.p.left(Area(122, y - 25, 300, 50), label, 18, t.text);
        let step = m
            .telemetry
            .as_ref()
            .filter(|tel| tel.ta_mode == 2)
            .and_then(|tel| distance(tel, ch));
        let Some(step) = step else {
            self.p
                .label(Area(575, y - 25, 230, 50), "Unavailable", 16, t.hint);
            return;
        };
        for (x, icon, delta) in [(474, Icon::Minus, -1), (766, Icon::Plus, 1)] {
            let cmd = Command::Delta(id, delta);
            let live = m.ta_request(cmd).is_some();
            self.p.dot(x, y, 25., if live { t.shade } else { t.canvas });
            self.p
                .icon(icon, x, y, 28, if live { t.on_shade } else { t.edge });
            if live {
                self.cmd(Area(x - 38, y - 32, 76, 64), cmd);
            }
        }
        let mm = u16::from(step) * 25;
        self.p.label(
            Area(522, y - 28, 196, 56),
            &format!("{}.{} cm", mm / 10, mm % 10),
            22,
            t.key,
        );
    }

    pub(super) fn receiver_volume_row(&mut self, m: &Panel, b: Area) {
        let t = self.p.t;
        let y = b.cy();
        self.p
            .left(Area(122, y - 25, 260, 50), "Master volume", 18, t.text);
        let Some(level) = m.master_vol.filter(|&v| v <= 40) else {
            self.p
                .label(Area(575, y - 25, 230, 50), "Waiting for unit", 17, t.hint);
            return;
        };
        for (x, icon, delta, live) in [
            (474, Icon::Minus, -1, level > 0),
            (766, Icon::Plus, 1, level < 40),
        ] {
            self.p.dot(x, y, 26., if live { t.shade } else { t.canvas });
            self.p
                .icon(icon, x, y, 28, if live { t.on_shade } else { t.edge });
            if live {
                self.add(Area(x - 38, y - 34, 76, 68), Act::MasterVol(delta));
            }
        }
        self.p.label(
            Area(522, y - 28, 196, 56),
            &format!("{level} / 40"),
            24,
            t.key,
        );
    }

    pub(super) fn receiver_mute_row(&mut self, m: &Panel, b: Area) {
        let t = self.p.t;
        let y = b.cy();
        let state = match m.mute_mode {
            AVH_MUTE_CLEAR => "Sound on",
            AVH_MUTE_MUTED => "Muted",
            AVH_MUTE_ATT => "Attenuated",
            _ => "Mute state unknown",
        };
        self.p.left(Area(122, y - 25, 350, 50), state, 18, t.text);
        if matches!(m.mute_mode, AVH_MUTE_CLEAR | AVH_MUTE_MUTED | AVH_MUTE_ATT) {
            let label = if m.mute_mode == AVH_MUTE_MUTED {
                "Unmute"
            } else {
                "Mute"
            };
            self.text_action(
                Area(620, y - 32, 180, 64),
                label,
                Act::MasterMute(m.mute_mode),
                true,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        menu::{Command, View},
        ui::Page,
    };
    use avh_state::catalog::item;

    fn native_page(id: &'static str) -> Panel {
        let mut p = Panel {
            factory_home: true,
            page: Page::Settings,
            ..Panel::default()
        };
        p.menu_action(Command::Open(View::Leaf(id)), 0);
        p
    }

    #[test]
    fn playback_volume_uses_master_actions_only_with_readback() {
        let mut p = native_page("volume");
        for (level, mute, down, up) in [
            (None, 0, false, false),
            (Some(0), AVH_MUTE_CLEAR, false, true),
            (Some(16), AVH_MUTE_MUTED, true, true),
            (Some(40), AVH_MUTE_ATT, true, false),
        ] {
            p.master_vol = level;
            p.mute_mode = mute;
            let f = p.render();
            for (act, enabled) in [
                (Act::MasterVol(-1), down),
                (Act::MasterVol(1), up),
                (Act::MasterMute(mute), mute != 0),
                (Act::Menu(Command::Slide("monitor_db")), false),
                (Act::Menu(Command::Tap("monitor_mute")), false),
                (Act::Menu(Command::Tap("guidance")), true),
                (Act::Menu(Command::Tap("sources")), true),
            ] {
                assert_eq!(f.center(act).is_some(), enabled, "{level:?} {act:?}");
                if let Some((x, y)) = f.center(act) {
                    assert_eq!(f.pick(x, y), Some(act));
                }
            }
        }
        p.factory_home = false;
        let f = p.render();
        assert!(!f.hits.iter().any(|(_, a)| matches!(a, Act::MasterMute(_))));
        assert!(f.center(Act::Menu(Command::Slide("monitor_db"))).is_some());
        assert!(f.center(Act::Menu(Command::Tap("monitor_mute"))).is_some());
    }

    #[test]
    fn diagnostics_prioritize_live_volume_and_distinguish_reference_version() {
        let mut p = native_page("diagnostics");
        let mut t = NativeTelemetry {
            master_vol: 3,
            mute_state: AVH_MUTE_CLEAR,
            ..Default::default()
        };
        t.fw_main[..4].copy_from_slice(b"8.13");
        p.telemetry = Some(t);
        p.master_vol = Some(24);
        for (mode, expected) in [
            (AVH_MUTE_ATT, "Vol:24 ATT"),
            (AVH_MUTE_MUTED, "Vol:24 Mute"),
        ] {
            p.mute_mode = mode;
            assert!(p
                .menu_readout(item("diag_hw").unwrap(), 0)
                .starts_with(expected));
        }
        p.master_vol = None;
        assert!(p
            .menu_readout(item("diag_hw").unwrap(), 0)
            .starts_with("Vol:--"));
        assert_eq!(p.menu_readout(item("firmware").unwrap(), 0), "8.11");
        assert_eq!(p.menu_readout(item("version").unwrap(), 0), "8.13");
    }

    #[test]
    fn source_trim_requires_verified_current_input_even_on_release() {
        let mut p = native_page("sources");
        let mut t = NativeTelemetry {
            sla_db: -4,
            disc_form: 2,
            ..Default::default()
        };
        for (source, row) in [
            (6, "src_disc"),
            (13, "src_av"),
            (14, "src5"),
            (16, "src4"),
            (22, "src2"),
        ] {
            t.front_source = source;
            assert_eq!(active_sla_row(&t), Some(row));
            assert_eq!(active_sla_row(&NativeTelemetry { ext_mode: 3, ..t }), None);
            assert_eq!(active_sla_row(&NativeTelemetry { sla_db: 127, ..t }), None);
        }
        for source in [0, 1, 2, 7, 34, 255] {
            t.front_source = source;
            assert_eq!(active_sla_row(&t), None);
        }
        t.front_source = 6;
        for form in [0, 1, 19] {
            t.disc_form = form;
            assert_eq!(active_sla_row(&t), None);
        }
        t.front_source = 16;
        t.sla_db = 4;
        t.aap_connected = 1;
        assert_eq!(active_sla_row(&t), None);
        t.aap_connected = 0;
        p.telemetry = Some(t);
        let f = p.render();
        assert!(f.center(Act::Menu(Command::Slide("src4"))).is_some());
        assert!(f.center(Act::Menu(Command::Slide("src5"))).is_none());
        p.telemetry.as_mut().unwrap().front_source = 14;
        p.menu_action(Command::Slide("src4"), 672);
        p.menu_action(Command::Delta("src4", 1), 0);
        assert_eq!(p.settings.value("src4"), 0);
        p.menu_action(Command::Delta("src5", 1), 0);
        assert_eq!(p.settings.value("src5"), 1);
    }

    #[test]
    fn speaker_locks_follow_mode_rear_assignment_and_missing_levels() {
        let mut p = native_page("filters");
        let mut t = NativeTelemetry {
            speaker_mode: 1,
            rear_out: 1,
            front_source: 1,
            ..Default::default()
        };
        p.telemetry = Some(t);
        p.menu_action(Command::Delta("gain0", 1), 0);
        assert_eq!(p.settings.value("gain0"), 0);
        p.menu_action(Command::Tap("rear_hp"), 0);
        assert_eq!(p.menu.current(), Some(View::Choices("rear_hp")));
        t.rear_out = 2;
        t.spk_levels = [0; 4];
        p.telemetry = Some(t);
        let choice = Command::Choose("rear_hp", 4);
        assert!(p.render().center(Act::Menu(choice)).is_none());
        p.menu_action(choice, 0);
        assert_eq!(p.settings.value("rear_hp"), 0);
        p.menu_action(Command::Delta("gain2", 1), 0);
        assert_eq!(p.settings.value("gain2"), 0);
        t.speaker_mode = 2;
        p.telemetry = Some(t);
        p.menu_action(Command::Delta("gain2", 1), 0);
        assert_eq!(p.settings.value("gain2"), 1);
        for id in ["rear_hp", "front_hp", "hp_order", "rear_output"] {
            assert!(p.native_audio_blocked(id).is_some());
        }
        p.settings.save_sound();
        p.settings.set("speaker_mode", 1);
        p.settings.set("rear_output", 1);
        p.settings.set("gain0", -8);
        p.settings.set("rear_hp", 3);
        p.settings.set("seat", 1);
        p.telemetry.as_mut().unwrap().front_source = 14;
        p.telemetry.as_mut().unwrap().sla_db = -2;
        p.settings.set("src5", -2);
        for id in ["load_audio", "reset_audio", "reset_all"] {
            p.menu_action(Command::Confirm(id), 0);
            assert_eq!(p.settings.value("speaker_mode"), 1);
            assert_eq!(p.settings.value("rear_output"), 1);
            assert_eq!(p.settings.value("gain0"), -8);
            assert_eq!(p.settings.value("rear_hp"), 3);
            assert_eq!(p.settings.value("seat"), 1);
            assert_eq!(p.settings.value("src5"), -2);
        }
    }

    #[test]
    fn receiver_delays_use_only_reported_active_channels_and_keep_half_steps() {
        let mut p = native_page("delayview");
        p.settings.set("dist0", 343);
        p.settings.set("rear_lag", 3);
        assert_eq!(p.ta_delay(1), "Unavailable");
        p.telemetry = Some(NativeTelemetry {
            speaker_mode: 1,
            listen_pos: 1,
            ta_mode: 2,
            rear_out: 1,
            ta_steps: [41, 40, 0, 0, 140],
            ta_mask: 0x8f,
            ..Default::default()
        });
        assert_eq!(p.menu_readout(item("lag1").unwrap(), 0), "0.07 ms");
        assert_eq!(p.menu_readout(item("lag2").unwrap(), 0), "2.99 ms");
        assert_eq!(p.menu_readout(item("lag4").unwrap(), 0), "Unavailable");
        p.telemetry.as_mut().unwrap().ta_mode = 1;
        assert_eq!(p.ta_delay(2), "Unavailable");
        p.factory_home = false;
        assert_eq!(p.menu_readout(item("lag1").unwrap(), 0), "0.00 ms");
    }

    #[test]
    fn receiver_distances_require_live_channel_permission_and_direction() {
        let mut p = native_page("distances");
        p.settings.set("seat", 2);
        let mut t = NativeTelemetry {
            speaker_mode: 1,
            listen_pos: 2,
            ta_mode: 2,
            rear_out: 2,
            autoeq_status: 1,
            ta_steps: [0, 140, 25, 141, 30],
            ta_mask: 0x8f,
            ..Default::default()
        };
        p.telemetry = Some(t);
        let f = p.render();
        for (id, down, up) in [
            ("dist0", false, true),
            ("dist1", true, false),
            ("dist2", false, false),
            ("dist3", false, false),
            ("dist4", false, false),
        ] {
            assert!(f.center(Act::Menu(Command::Slide(id))).is_none());
            for (delta, allowed) in [(-1, down), (1, up)] {
                let cmd = Command::Delta(id, delta);
                assert_eq!(f.center(Act::Menu(cmd)).is_some(), allowed);
                assert_eq!(p.ta_request(cmd).is_some(), allowed);
            }
        }
        t.speaker_mode = 2;
        p.telemetry = Some(t);
        assert_eq!(
            p.ta_request(Command::Delta("dist2", -1)),
            Some((crate::bridge::AVH_ACT_TA_STEP, 4, 0x020219))
        );
        assert!(p.ta_request(Command::Delta("dist2", 2)).is_none());
        assert!(p.ta_request(Command::Delta("dist3", -1)).is_none());
        for blocked in [
            NativeTelemetry {
                speaker_mode: 0,
                ..t
            },
            NativeTelemetry { ta_mode: 1, ..t },
            NativeTelemetry { ta_mask: 0x1f, ..t },
            NativeTelemetry {
                autoeq_status: 3,
                ..t
            },
            NativeTelemetry { listen_pos: 1, ..t },
            NativeTelemetry { listen_pos: 3, ..t },
            NativeTelemetry { ext_mode: 1, ..t },
        ] {
            p.telemetry = Some(blocked);
            assert!(p.ta_request(Command::Delta("dist0", 1)).is_none());
        }
    }
}
