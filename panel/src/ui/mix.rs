//! Physical button lights, MIXTRAX effects and flash patterns on the 8.11 receiver.
use super::{Act, Area, Command, Frame, Icon, Page, Panel, View};
use crate::bridge::{
    NativeTelemetry, AVH_ACT_KEY_LEVEL, AVH_ACT_KEY_MEMO, AVH_ACT_KEY_MODE, AVH_ACT_KEY_TONE,
    AVH_ACT_MIX_EFFECT, AVH_ACT_MIX_FLASH,
};
use alloc::format;

// Receiver mode + 1 in Pioneer's swatch order. The portable RGB editor uses
// different choices, including some colors the stock menu never sends.
const MODES: [(u8, &str, u32); 7] = [
    (4, "Blue", 0x4285f4),
    (1, "Red", 0xef5350),
    (2, "Orange", 0xff9800),
    (3, "Green", 0x33bf73),
    (5, "White", 0xffffff),
    (12, "Custom", 0),
    (13, "Rainbow", 0),
];

const PATTERNS: [&str; 16] = [
    "Sound 1", "Sound 2", "Sound 3", "Sound 4", "Sound 5", "Sound 6", "Bass 1", "Bass 2", "Bass 3",
    "Bass 4", "Bass 5", "Bass 6", "Random 1", "Random 2", "Random 3", "Off",
];

const START: i32 = 326;
const END: i32 = 706;

// Window 49 order and positions in the two MCU bytes.
const EFFECTS: [(&str, u8); 10] = [
    ("Cross fade", 7),
    ("Flanger 1", 5),
    ("Echo 1", 6),
    ("Loop", 4),
    ("Phaser", 10),
    ("Roll", 11),
    ("Turntable", 8),
    ("Flanger 2", 9),
    ("Reverb", 12),
    ("Echo 2", 13),
];
const CHANGED: u16 = 0x4000;
const WAIT: u16 = 0x8000;

impl Panel {
    fn effect_feedback(&self) -> Option<u16> {
        let t = self.parked_receiver().ok()?;
        (t.front_source == 16
            && (1..=3).contains(&t.mix_style)
            && (t.mix_effects >> 1) & 3 == u16::from(t.mix_style)
            && (t.mix_effects & CHANGED == 0 || t.mix_style == 3))
            .then_some(t.mix_effects)
    }

    #[cfg(any(test, target_os = "none"))]
    pub(crate) fn mix_interrupted(&self, new: &NativeTelemetry) -> bool {
        self.page == Page::Settings
            && self.menu.current() == Some(View::Choices("effect"))
            && self.telemetry.as_ref().is_some_and(|old| {
                (
                    old.front_source,
                    old.mix_style,
                    old.mix_effects,
                    old.parking_brake,
                ) != (
                    new.front_source,
                    new.mix_style,
                    new.mix_effects,
                    new.parking_brake,
                )
            })
    }

    fn flash_selection(&self) -> Result<u8, &'static str> {
        let t = self.parked_receiver()?;
        if t.front_source != 16 {
            return Err("Play USB audio to set the flash pattern.");
        }
        if !(1..=16).contains(&t.mix_flash) {
            return Err("Flash patterns unavailable. Check USB audio playback.");
        }
        Ok(t.mix_flash)
    }

    #[cfg(any(test, target_os = "none"))]
    pub(crate) fn key_memo_interrupted(&self, new: &NativeTelemetry) -> bool {
        let state = |t: &NativeTelemetry| {
            (
                t.front_source,
                t.parking_brake,
                t.top_window,
                t.cam_mode,
                t.ext_mode,
                t.autoeq_status,
                t.carplay_raw,
                t.aap_connected,
                super::phone::busy(t),
                t.key_mode,
                t.key_tone,
                t.key_level,
            )
        };
        self.page == Page::Settings
            && self.menu.current() == Some(View::Leaf("keys"))
            && self
                .telemetry
                .as_ref()
                .is_some_and(|old| state(old) != state(new))
    }

    fn key_settings(&self) -> Result<&NativeTelemetry, &'static str> {
        let t = self.parked_receiver()?;
        if !MODES.iter().any(|&(v, _, _)| v == t.key_mode)
            || !(1..=112).contains(&t.key_tone)
            || !(1..=20).contains(&t.key_level)
        {
            return Err("Waiting for key illumination settings from Pioneer.");
        }
        Ok(t)
    }

    pub(crate) fn mix_request(&self, cmd: Command, x: i32) -> Option<(u32, i32, i32)> {
        if !self.factory_home || self.page != Page::Settings {
            return None;
        }
        match (self.menu.current()?, cmd) {
            (View::Choices("effect"), Command::Choose("mix_effect", i @ 0..=10)) => {
                let stamp = self.effect_feedback()?;
                (stamp & WAIT == 0 && (i < 10 || stamp & CHANGED != 0)).then_some((
                    AVH_ACT_MIX_EFFECT,
                    i32::from(i) + 1,
                    stamp.into(),
                ))
            }
            (View::Leaf("flash"), Command::Choose("mix_flash", i @ 0..=15)) => Some((
                AVH_ACT_MIX_FLASH,
                i32::from(i) + 1,
                self.flash_selection().ok()?.into(),
            )),
            (View::Leaf("keys"), Command::Choose("key_memo", save @ 0..=1)) => {
                let t = self.key_settings().ok()?;
                let stamp = i32::from(t.key_mode)
                    | (i32::from(t.key_tone) << 8)
                    | (i32::from(t.key_level) << 16);
                (t.key_mode == 12).then_some((AVH_ACT_KEY_MEMO, i32::from(save) + 1, stamp))
            }
            (View::Leaf("keys"), Command::Choose("key_mode", i)) => {
                let mode = MODES.get(i as usize)?.0;
                Some((
                    AVH_ACT_KEY_MODE,
                    mode.into(),
                    self.key_settings().ok()?.key_mode.into(),
                ))
            }
            (View::Leaf("keys"), Command::Tap(id) | Command::Delta(id, _)) => {
                let t = self.key_settings().ok()?;
                if t.key_mode != 12 {
                    return None;
                }
                let (op, expected, max) = match id {
                    "key_tone" => (AVH_ACT_KEY_TONE, i32::from(t.key_tone), 112),
                    "key_level" => (AVH_ACT_KEY_LEVEL, i32::from(t.key_level), 20),
                    _ => return None,
                };
                let target = match cmd {
                    Command::Delta(_, d @ (-1 | 1)) => expected + i32::from(d),
                    Command::Tap(_) if (START..=END).contains(&x) => {
                        1 + ((x - START) * (max - 1) + (END - START) / 2) / (END - START)
                    }
                    _ => return None,
                };
                (1..=max)
                    .contains(&target)
                    .then_some((op, target, expected))
            }
            _ => None,
        }
    }
}

impl Frame {
    pub(super) fn mix_effects(&mut self, m: &Panel) {
        let style = m.input_control("effect").and_then(Result::ok);
        let feedback = m.effect_feedback();
        let flags = feedback.unwrap_or(0);
        let busy = flags & WAIT != 0;
        let changed = flags & CHANGED != 0;
        let needs_cut = m.telemetry.as_ref().is_some_and(|t| t.mix_needs_cut != 0);
        for (i, name) in ["Standard", "Simple", "Custom", "Save custom"]
            .iter()
            .enumerate()
        {
            let hit = Area(116 + 176 * i as i32, 76, 168, 62);
            let (opacity, lift) = self.motion.settings_reveal(1);
            let t = self.p.t.reveal(opacity);
            let r = Area(hit.0, hit.1 + 4 + lift, hit.2, hit.3 - 8);
            let selected = style == Some(i as i16);
            let enabled = style.is_some() && !busy && (i < 3 || changed) && (i != 2 || !needs_cut);
            self.p.block(r, 27, if selected { t.shade } else { t.rail });
            let ink = if selected {
                t.on_shade
            } else if enabled {
                t.text
            } else {
                t.hint
            };
            self.p.label(r, name, 17, ink);
            if enabled {
                self.cmd(
                    hit,
                    if i < 3 {
                        Command::Choose("effect", i as i16)
                    } else {
                        Command::Choose("mix_effect", 10)
                    },
                );
            }
        }
        for (i, &(name, bit)) in EFFECTS.iter().enumerate() {
            let row = i / 2;
            let hit = Area(116 + 352 * (i % 2) as i32, 146 + 58 * row as i32, 344, 58);
            let (opacity, lift) = self.motion.settings_reveal(2 + row);
            let t = self.p.t.reveal(opacity);
            let r = Area(hit.0, hit.1 + lift + 2, hit.2, hit.3 - 4);
            self.p.block(r, 15, t.rail);
            let enabled = feedback.is_some() && !busy;
            self.p.left(
                Area(r.0 + 18, r.1, 222, r.3),
                name,
                18,
                if enabled { t.text } else { t.hint },
            );
            if feedback.is_some() {
                self.switch(r.0 + r.2 - 44, r.cy(), flags & (1 << bit) != 0);
            }
            if enabled {
                self.cmd(hit, Command::Choose("mix_effect", i as i16));
            }
        }
        let note = match feedback {
            None => "Park and play USB audio to edit effects.",
            Some(_) if busy => "Waiting for the receiver to confirm the change…",
            Some(_) if changed => "Changes are live. Save custom to recall this mix later.",
            Some(_) if needs_cut => "Enable Cut-in effects to recall the saved custom mix.",
            _ => "Tap an effect to customize the mix.",
        };
        self.p.note(Area(116, 439, 696, 34), note, 15);
    }

    pub(super) fn mix_flash(&mut self, m: &Panel) {
        let selection = m.flash_selection();
        // Keep the six Sound and six Bass patterns in matching pairs.
        let order = [0, 1, 6, 7, 2, 3, 8, 9, 4, 5, 10, 11, 12, 13, 14, 15];
        for (cell, i) in order.into_iter().enumerate() {
            let label = PATTERNS[i];
            let hit = Area(
                116 + 176 * (cell % 4) as i32,
                78 + 86 * (cell / 4) as i32,
                168,
                86,
            );
            let (opacity, lift) = self.motion.settings_reveal(1 + cell / 4);
            let t = self.p.t.reveal(opacity);
            let r = Area(hit.0, hit.1 + 4 + lift, hit.2, hit.3 - 8);
            let on = selection == Ok(i as u8 + 1);
            self.p.block(r, 18, if on { t.shade } else { t.rail });
            let ink = if on {
                t.on_shade
            } else if selection.is_ok() {
                t.text
            } else {
                t.hint
            };
            let offset = if on {
                self.p.icon(Icon::Check, r.0 + 21, r.cy(), 22, ink);
                16
            } else {
                0
            };
            self.p
                .label(Area(r.0 + offset, r.1, r.2 - offset, r.3), label, 18, ink);
            if selection.is_ok() {
                self.cmd(hit, Command::Choose("mix_flash", i as i16));
            }
        }
        let note = match selection {
            Err(reason) => reason,
            Ok(13) => "Random 1 chooses from both Sound and Bass patterns.",
            Ok(14) => "Random 2 chooses from the six Sound patterns.",
            Ok(15) => "Random 3 chooses from the six Bass patterns.",
            _ => "Sound follows volume. Bass follows low frequencies.",
        };
        self.p.note(Area(116, 428, 696, 39), note, 15);
    }

    pub(super) fn key_lights(&mut self, m: &Panel) {
        let settings = m.key_settings();
        for (i, &(mode, label, color)) in MODES.iter().enumerate() {
            let hit = Area(116 + 100 * i as i32, 78, 96, 118);
            let (opacity, lift) = self.motion.settings_reveal(1);
            let t = self.p.t.reveal(opacity);
            let r = Area(hit.0, hit.1 + 4 + lift, hit.2, hit.3 - 8);
            let on = settings.is_ok_and(|s| s.key_mode == mode);
            let ink = if on {
                t.on_shade
            } else if settings.is_ok() {
                t.text
            } else {
                t.hint
            };
            self.p.block(r, 18, if on { t.shade } else { t.rail });
            let (x, y) = (r.0 + 48, r.1 + 42);
            let swatch = |c| crate::draw::tint(c, t.canvas, if t.contrast { 100 } else { opacity });
            if mode == 12 {
                self.p.icon(Icon::Edit, x, y, 32, ink);
            } else if mode == 13 {
                for (j, &c) in [0xef5350, 0xff9800, 0x33bf73, 0x4285f4].iter().enumerate() {
                    self.p.dot(x - 15 + 10 * j as i32, y, 9., swatch(c));
                }
            } else {
                self.p.dot(x, y, 22., t.edge);
                self.p.dot(x, y, 20., swatch(color));
            }
            if on {
                self.p.icon(Icon::Check, r.0 + 77, r.1 + 17, 20, ink);
            }
            self.p.label(Area(r.0, r.1 + 70, r.2, 32), label, 16, ink);
            if settings.is_ok() {
                self.cmd(hit, Command::Choose("key_mode", i as i16));
            }
        }
        let custom = settings.is_ok_and(|s| s.key_mode == 12);
        if custom {
            self.text_action(
                Area(574, 10, 166, 60),
                "Memo",
                Act::Menu(Command::Tap("key_memo")),
                true,
            );
        }
        for (i, (id, label, max)) in [("key_tone", "Color", 112), ("key_level", "Brightness", 20)]
            .into_iter()
            .enumerate()
        {
            let y = 252 + i as i32 * 108;
            let t = self.p.t.reveal(self.motion.settings_reveal(i + 2).0);
            let ink = if custom { t.text } else { t.hint };
            self.p.block(Area(116, y - 48, 696, 96), 20, t.rail);
            self.p.left(Area(132, y - 24, 126, 48), label, 18, ink);
            self.p
                .block(Area(START, y - 6, END - START, 12), 6, t.track);
            if let Ok(s) = settings {
                let v = i32::from(if i == 0 { s.key_tone } else { s.key_level });
                let marker = START + (v - 1) * (END - START) / (max - 1);
                self.p.block(
                    Area(START, y - 6, marker - START, 12),
                    6,
                    if custom { t.key } else { t.edge },
                );
                self.p.block(
                    Area(marker - 3, y - 18, 6, 36),
                    3,
                    if custom { t.key } else { t.hint },
                );
                let value = if i == 0 { v - 1 } else { v };
                self.p
                    .label(Area(766, y - 22, 46, 44), &format!("{value}"), 17, ink);
            }
            // Register a release tap, so a drag cannot queue intermediate requests.
            if custom {
                self.cmd(Area(START, y - 36, END - START + 1, 72), Command::Tap(id));
            }
            for (x, d, icon) in [(START - 34, -1, Icon::Minus), (END + 32, 1, Icon::Plus)] {
                let cmd = Command::Delta(id, d);
                let enabled = m.mix_request(cmd, x).is_some();
                self.p
                    .dot(x, y, 24., if enabled { t.shade } else { t.canvas });
                self.p
                    .icon(icon, x, y, 26, if enabled { t.on_shade } else { t.edge });
                if enabled {
                    self.cmd(Area(x - 30, y - 36, 60, 72), cmd);
                }
            }
        }
        let note = match settings {
            Err(reason) => reason,
            Ok(_) if custom => {
                "Tap Memo to recall. Hold for 2 seconds to save. No save confirmation."
            }
            Ok(_) => "Choose Custom to change button color and brightness.",
        };
        self.p.note(Area(116, 428, 696, 39), note, 15);
    }
}
