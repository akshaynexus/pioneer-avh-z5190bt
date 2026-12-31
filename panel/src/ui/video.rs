//! Receiver DVD and photo settings. The portable catalog stays independent.
//! Wire languages are two packed decimal letters, e.g. English = 05 14.
use super::{Area, Command, Frame, Icon, Id, Page, Panel, View};
use crate::bridge::*;
use alloc::{format, string::String};

const LANGUAGES: &[(u16, &str)] = &[
    (0x0514, "English"),
    (0x0618, "French"),
    (0x2608, "Chinese"),
    (0x1620, "Portuguese"),
    (0x1821, "Russian"),
    (0x0519, "Spanish"),
    (0x1001, "Japanese"),
    (0x0405, "German"),
    (0x0920, "Italian"),
    (0x1412, "Dutch"),
    (0x2008, "Thai"),
    (0x0118, "Arabic"),
    (0x0809, "Hindi"),
    (0x1115, "Korean"),
];
const CODE_IDS: [Id; 3] = ["code_0", "code_1", "code_2"];

// Translate portable choice indices to the stock Window 34 mode numbers.
const FIT_CODES: [u8; 4] = [2, 1, 3, 7];
const FIT_VIDEO: &[(usize, &str, &str)] = &[
    (0, "Full", "Fill the width"),
    (2, "Zoom", "Enlarge the picture"),
    (1, "Normal", "Keep proportions"),
];
const FIT_PHOTO: &[(usize, &str, &str)] = &[
    (1, "Normal", "Show the whole photo"),
    (3, "Trim", "Crop to fill"),
];

fn fit_mode(group: u8, mode: u8) -> bool {
    matches!((group, mode), (1, 1..=3) | (2, 1 | 7))
}

fn slot(id: &str) -> Option<usize> {
    match id {
        "subtitles" | "code_0" => Some(0),
        "dub" | "code_1" => Some(1),
        "dvd_menu" | "code_2" => Some(2),
        _ => None,
    }
}

pub(super) fn language(id: &str) -> bool {
    matches!(id, "subtitles" | "dub" | "dvd_menu")
}

fn valid_code(code: u16) -> bool {
    code.to_be_bytes()
        .iter()
        .all(|b| (1..=0x26).contains(b) && b & 15 < 10)
}

fn selected(code: u16) -> i16 {
    LANGUAGES
        .iter()
        .position(|v| v.0 == code)
        .unwrap_or(LANGUAGES.len()) as i16
}

impl Panel {
    fn fit_info(&self) -> Result<(u8, u8, &'static str), &'static str> {
        let t = self.parked_receiver()?;
        let [mode, group, form, front] = t.screen_fit.to_le_bytes();
        if front != t.front_source || !fit_mode(group, mode) {
            return Err("Play video or photos");
        }
        let source = match (front, group, form) {
            (6, 1, 7 | 9..=11 | 15..=18)
                if t.disc_form == form
                    && t.disc_avail == 1
                    && t.disc_active()
                    && !matches!(t.disc_state, 0 | 2 | 10 | 13) =>
            {
                "Disc video"
            }
            (13, 1, 0) => "AV video",
            (14, 1, 0) => "AUX video",
            (16, 1, 7 | 15..=20) => "USB video",
            (16, 2, 8) => "USB photos",
            _ => return Err("Waiting for video"),
        };
        Ok((mode, group, source))
    }

    fn video_value(&self, id: &str) -> Result<u16, &'static str> {
        let t = self.parked_receiver()?;
        let (value, max) = if id == "interval" {
            (t.photo_interval, 4)
        } else {
            if t.front_source != 6 {
                return Err("Select Disc");
            }
            if t.disc_avail != 1 || !t.disc_active() || matches!(t.disc_state, 0 | 2 | 10 | 13) {
                return Err("Disc not ready");
            }
            match id {
                "aspect" => (t.dvd_aspect, 3),
                "angle" => (t.dvd_angle, 2),
                "auto_dvd" => (t.dvd_auto, 2),
                _ => {
                    let code = t.dvd_lang[slot(id).ok_or("Unavailable")?];
                    return valid_code(code)
                        .then_some(code)
                        .ok_or("Waiting for language");
                }
            }
        };
        (1..=max)
            .contains(&value)
            .then_some(value.into())
            .ok_or("Waiting for setting")
    }

    pub(super) fn video_control(&self, id: &str) -> Option<Result<i16, &'static str>> {
        if self.factory_home && id == "zoom" {
            return Some(self.fit_info().and_then(|(mode, _, _)| {
                FIT_CODES
                    .iter()
                    .position(|&v| v == mode)
                    .map(|i| i as i16)
                    .ok_or("Waiting for video")
            }));
        }
        if !self.factory_home
            || (slot(id).is_none() && !matches!(id, "aspect" | "angle" | "auto_dvd" | "interval"))
        {
            return None;
        }
        Some(self.video_value(id).map(|value| {
            if slot(id).is_some() {
                selected(value)
            } else {
                value as i16 - 1
            }
        }))
    }

    pub(super) fn dvd_label(&self, id: &str) -> String {
        match self.video_value(id) {
            Err(reason) => reason.into(),
            Ok(code) if language(id) && (selected(code) as usize) < LANGUAGES.len() => {
                LANGUAGES[selected(code) as usize].1.into()
            }
            Ok(code) => format!("{code:04x}"),
        }
    }

    pub(super) fn language_entry(&self, id: &str) -> Option<u16> {
        let digits = &self.menu.digits;
        if digits.len() != 4 || self.video_value(id).is_err() {
            return None;
        }
        u16::from_str_radix(digits, 16)
            .ok()
            .filter(|&code| valid_code(code))
    }

    // Only a live, explicit command can queue a receiver write. The "Other"
    // choice opens the keypad without committing any code.
    pub(crate) fn video_request(&mut self, cmd: Command) -> Option<(u32, i32, i32)> {
        if !self.factory_home || self.page != Page::Settings {
            return None;
        }
        let (id, choice) = match (self.menu.current()?, cmd) {
            (View::Leaf("dvd"), Command::Tap(id @ ("angle" | "auto_dvd"))) => (id, None),
            (View::Choices(open), Command::Choose(id, index)) if open == id => (id, Some(index)),
            (View::Code(open), Command::AcceptCode(id)) if open == id && CODE_IDS.contains(&id) => {
                (id, None)
            }
            _ => return None,
        };
        if id == "zoom" {
            let (mode, group, _) = self.fit_info().ok()?;
            let code = *FIT_CODES.get(usize::try_from(choice?).ok()?)?;
            if !fit_mode(group, code) {
                return None;
            }
            let stamp = self.telemetry.as_ref()?.screen_fit;
            self.menu.stack.pop();
            return (mode != code).then_some((AVH_ACT_SCREEN_FIT, code.into(), stamp as i32));
        }
        let current = self.video_value(id).ok()?;
        let (op, value) = match (id, choice) {
            ("angle", None) => (AVH_ACT_DVD_ANGLE, 3 - current),
            ("auto_dvd", None) => (AVH_ACT_DVD_AUTO, 3 - current),
            ("aspect", Some(i @ 0..=2)) => (AVH_ACT_DVD_ASPECT, i as u16 + 1),
            ("interval", Some(i @ 0..=3)) => (AVH_ACT_PHOTO_INTERVAL, i as u16 + 1),
            _ => {
                let channel = slot(id)?;
                let code = match choice {
                    Some(i) if language(id) && i as usize == LANGUAGES.len() => {
                        self.menu.stack.pop();
                        self.menu.digits.clear();
                        self.menu.push(View::Code(CODE_IDS[channel]));
                        return None;
                    }
                    Some(i) if language(id) => LANGUAGES.get(i as usize)?.0,
                    None => self.language_entry(id)?,
                    _ => return None,
                };
                (AVH_ACT_DVD_SUBTITLE + channel as u32, code)
            }
        };
        let t = self.telemetry.as_ref()?;
        let form = if id == "interval" { 0 } else { t.disc_form };
        let stamp =
            i32::from(current) | (i32::from(t.front_source) << 16) | (i32::from(form) << 24);
        if choice.is_some() || matches!(cmd, Command::AcceptCode(_)) {
            self.menu.digits.clear();
            self.menu.stack.pop();
        }
        (value != current).then_some((op, value.into(), stamp))
    }

    #[cfg(any(test, target_os = "none"))]
    pub(crate) fn clear_disc_code(&mut self) {
        if matches!(
            self.menu.current(),
            Some(View::Code("code_0" | "code_1" | "code_2"))
        ) {
            self.menu.digits.clear();
        }
    }

    #[cfg(any(test, target_os = "none"))]
    pub(crate) fn video_interrupted(&self, new: &NativeTelemetry) -> bool {
        self.page == Page::Settings
            && matches!(
                self.menu.current(),
                Some(
                    View::Leaf("dvd" | "languages" | "photos" | "screen" | "codes")
                        | View::Choices(
                            "aspect" | "subtitles" | "dub" | "dvd_menu" | "interval" | "zoom"
                        )
                        | View::Code("code_0" | "code_1" | "code_2")
                )
            )
            && self.telemetry.as_ref().is_some_and(|old| old != new)
    }
}

impl Frame {
    pub(super) fn screen_fit_choices(&mut self, m: &Panel) {
        let (mode, group, source) = match m.fit_info() {
            Ok(value) => value,
            Err(reason) => {
                self.p.note(Area(122, 182, 684, 64), reason, 21);
                return;
            }
        };
        let t = self.p.t;
        self.p.left(Area(122, 94, 680, 44), source, 20, t.key);
        let entries = if group == 2 { FIT_PHOTO } else { FIT_VIDEO };
        let stride = 704 / entries.len() as i32;
        for (i, &(index, name, note)) in entries.iter().enumerate() {
            let on = mode == FIT_CODES[index];
            let hit = Area(114 + i as i32 * stride, 154, stride - 12, 214);
            let (opacity, lift) = self.motion.settings_reveal(1 + i);
            let c = t.reveal(opacity);
            let r = Area(hit.0, hit.1 + lift, hit.2, hit.3);
            self.p.block(r, 26, if on { c.shade } else { c.rail });
            let ink = if on { c.on_shade } else { c.text };
            if on {
                self.p.icon(Icon::Check, r.0 + r.2 - 26, r.1 + 26, 24, ink);
            }
            let cx = r.0 + r.2 / 2;
            self.p.block(Area(cx - 58, r.1 + 34, 116, 70), 9, ink);
            let w = if index == 1 { 74 } else { 106 };
            self.p.block(
                Area(cx - w / 2, r.1 + 39, w, 60),
                5,
                if on { c.shade } else { c.rail },
            );
            self.p
                .dot(cx, r.1 + 69, if index >= 2 { 24. } else { 14. }, ink);
            self.p.label(Area(r.0, r.1 + 113, r.2, 46), name, 23, ink);
            self.p.label(
                Area(r.0, r.1 + 156, r.2, 36),
                note,
                16,
                if on { ink } else { c.hint },
            );
            self.cmd(hit, Command::Choose("zoom", index as i16));
        }
    }

    pub(super) fn dvd_languages(&mut self, m: &Panel, id: Id) {
        let value = m.video_value(id).map(selected);
        for i in 0..=LANGUAGES.len() {
            let hit = Area(
                112 + 236 * (i % 3) as i32,
                82 + 68 * (i / 3) as i32,
                226,
                68,
            );
            let (opacity, lift) = self.motion.settings_reveal(1 + i / 3);
            let t = self.p.t.reveal(opacity);
            let r = Area(hit.0, hit.1 + 4 + lift, hit.2, hit.3 - 8);
            let on = value == Ok(i as i16);
            self.p.block(r, 18, if on { t.shade } else { t.rail });
            if on {
                self.p.icon(Icon::Check, r.0 + 198, r.cy(), 22, t.on_shade);
            }
            let name = LANGUAGES.get(i).map_or("Other code", |x| x.1);
            self.p.left(
                Area(r.0 + 16, r.1, 166, r.3),
                name,
                18,
                if value.is_err() {
                    t.hint
                } else if on {
                    t.on_shade
                } else {
                    t.text
                },
            );
            if value.is_ok() {
                self.cmd(hit, Command::Choose(id, i as i16));
            }
        }
        self.p.note(
            Area(118, 427, 682, 40),
            value
                .err()
                .unwrap_or("If a language is missing, the disc uses its default."),
            16,
        );
    }
}
