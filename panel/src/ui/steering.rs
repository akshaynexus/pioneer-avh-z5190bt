//! Live receiver feedback. Stock handles physical keys once. These touch
//! actions use the same capabilities as the player and never replay a key.
use super::{Act, Area, Command, Frame, Panel, View};
#[cfg(any(test, target_os = "none"))]
use crate::bridge::NativeTelemetry;
use crate::media::{Transport::*, PLAYING};
use crate::ui::Page;
use alloc::{format, string::String};

// Window 65 records, in the same order as the receiver. Zero means no
// selection in this editor. The receiver's destructive N/A row is excluded.
const FUNCTIONS: [(u8, &str); 14] = [
    (1, "Source"),
    (0x3e, "Mute"),
    (4, "Volume up"),
    (3, "Volume down"),
    (0x3c, "Mode"),
    (8, "Left"),
    (9, "Right"),
    (6, "Up"),
    (7, "Down"),
    (0x13, "Band"),
    (0x58, "Voice"),
    (0x15, "Hang up"),
    (0x16, "Answer"),
    (0x14, "Phone"),
];

fn function(code: u8) -> Option<&'static str> {
    FUNCTIONS.iter().find(|p| p.0 == code).map(|p| p.1)
}

impl Panel {
    fn wheel_editable(&self, slot: u8, mode: u8, from: u8) -> bool {
        self.factory_home
            && self.page == Page::Settings
            && matches!(mode, 2 | 3)
            && function(from).is_some()
            && self.parked_receiver().is_ok_and(|t| {
                t.wheel_mode == mode && t.wheel_keys.get(slot as usize) == Some(&from)
            })
    }

    pub(crate) fn wheel_request(&self) -> Option<(i32, i32)> {
        let View::WheelKey {
            slot,
            mode,
            from,
            to,
        } = self.menu.current()?
        else {
            return None;
        };
        (self.wheel_editable(slot, mode, from) && to != from && function(to).is_some())
            .then_some((i32::from(to), i32::from_le_bytes([slot, from, mode, 0])))
    }

    #[cfg(any(test, target_os = "none"))]
    pub(crate) fn wheel_interrupted(&self, fresh: &NativeTelemetry) -> bool {
        self.page == Page::Settings
            && matches!(
                self.menu.current(),
                Some(View::WheelKey { .. } | View::Leaf("wheel_learn"))
            )
            && self.telemetry.as_ref().is_some_and(|t| {
                t.wheel_mode != fresh.wheel_mode
                    || t.wheel_keys != fresh.wheel_keys
                    || t.front_source != fresh.front_source
                    || t.parking_brake != fresh.parking_brake
                    || t.autoeq_status != fresh.autoeq_status
                    || t.top_window != fresh.top_window
                    || t.cam_mode != fresh.cam_mode
                    || t.ext_mode != fresh.ext_mode
                    || super::phone::busy(fresh)
            })
    }
}

impl Frame {
    pub(super) fn steering_controls(&mut self, m: &Panel) {
        let t = self.p.t;
        let front = m.telemetry.as_ref().map(|s| s.front_source);
        let (source, expected) = match front {
            Some(1) => ("Source off", 0),
            Some(2) => ("Radio", 3),
            Some(6) if m.telemetry.as_ref().is_some_and(|s| !s.disc_active()) => {
                ("Disc inactive", 0)
            }
            Some(6) => ("Disc", 4),
            Some(14) => ("AUX", 5),
            Some(16) => ("USB", 4),
            Some(22) => ("Bluetooth", 2),
            Some(7) => ("Phone call", 0),
            _ => ("Waiting for source", 0),
        };
        let live = m
            .now
            .as_ref()
            .filter(|n| n.state != 0 && n.source == expected);
        self.p.block(Area(106, 82, 706, 88), 24, t.rail);
        self.p.left(Area(126, 86, 220, 80), source, 21, t.key);
        if let Some(n) = live {
            let track = if n.source == 3 && n.band == 3 {
                format!("{} kHz", n.khz)
            } else if n.source == 3 {
                format!("{}.{:02} MHz", n.khz / 1000, n.khz / 10 % 100)
            } else if !n.title().is_empty() {
                let mut text: String = n.title().chars().take(32).collect();
                if n.title().len() > text.len() {
                    text.push('…');
                }
                text
            } else {
                match n.state {
                    PLAYING => "Playing",
                    crate::media::PAUSED => "Paused",
                    _ => "Ready",
                }
                .into()
            };
            self.p.left(Area(354, 86, 444, 80), &track, 21, t.text);
        }

        self.receiver_volume_row(m, Area(106, 176, 706, 80));
        self.rule(257);
        self.receiver_mute_row(m, Area(106, 260, 706, 76));
        if let Some(n) = live {
            let actions = if n.source == 3 {
                [("Seek down", ScanDown), ("Band", Band), ("Seek up", ScanUp)]
            } else {
                let middle = if n.state == PLAYING {
                    ("Pause", Pause)
                } else {
                    ("Play", Play)
                };
                [("Previous", Previous), middle, ("Next", Next)]
            };
            for (x, (label, action)) in [106, 346, 586].into_iter().zip(actions) {
                if n.command(action, 0).is_some() {
                    self.text_action(Area(x, 342, 226, 68), label, Act::Media(action), true);
                }
            }
        }
        let mode = m.telemetry.as_ref().map_or(0, |tel| tel.wheel_mode);
        let caption = match mode {
            1 => "External steering adapter",
            2 | 3 => "Direct steering controls",
            _ => "Press a button to check its response",
        };
        self.p.left(Area(124, 413, 422, 58), caption, 16, t.hint);
        self.text_action(
            Area(559, 414, 253, 56),
            "Button assignments",
            Act::Menu(Command::Open(View::Leaf("wheel_learn"))),
            false,
        );
    }

    pub(super) fn wheel_assignments(&mut self, m: &Panel) {
        let t = self.p.t;
        let tel = m.telemetry.as_ref();
        let mode = tel.map_or(0, |tel| tel.wheel_mode);
        let entries = tel
            .into_iter()
            .filter(|_| matches!(mode, 2 | 3))
            .flat_map(|s| s.wheel_keys.iter().copied().enumerate())
            .filter_map(|(i, code)| function(code).map(|name| (i as u8, code, name)));
        let count = entries.clone().count();
        if count == 0 {
            let (title, note) = match mode {
                1 => (
                    "External adapter",
                    "The adapter controls which buttons are assigned.",
                ),
                2 | 3 => (
                    "No learned buttons",
                    "Complete steering calibration before assigning functions.",
                ),
                _ => (
                    "No button map available",
                    "The receiver has not confirmed a direct steering connection.",
                ),
            };
            self.p.label(Area(122, 178, 684, 66), title, 26, t.text);
            self.p.note(Area(124, 244, 680, 56), note, 17);
            return;
        }
        let pages = count.div_ceil(8);
        let page = usize::from(m.menu.wheel_page).min(pages - 1);
        for (index, (slot, from, title)) in entries.skip(8 * page).take(8).enumerate() {
            let hit = Area(
                116 + (index % 2) as i32 * 352,
                82 + (index / 2) as i32 * 78,
                344,
                76,
            );
            let (opacity, lift) = self.motion.settings_reveal(1 + index / 2);
            let c = t.reveal(opacity);
            let r = Area(hit.0, hit.1 + 3 + lift, hit.2, 70);
            self.p.block(r, 18, c.rail);
            self.p.left(
                Area(r.0 + 18, r.1, 92, 70),
                &format!("Key {}", slot + 1),
                16,
                c.hint,
            );
            self.p
                .left(Area(r.0 + 112, r.1, 220, 70), title, 20, c.text);
            if m.wheel_editable(slot, mode, from) {
                self.cmd(
                    hit,
                    Command::Open(View::WheelKey {
                        slot,
                        mode,
                        from,
                        to: 0,
                    }),
                );
            }
        }
        if page > 0 {
            self.text_action(
                Area(116, 402, 162, 62),
                "Previous",
                Act::Menu(Command::Delta("wheel_page", -1)),
                false,
            );
        }
        if page + 1 < pages {
            self.text_action(
                Area(648, 402, 164, 62),
                "Next",
                Act::Menu(Command::Delta("wheel_page", 1)),
                false,
            );
        }
        let note = if m.parked_receiver().is_err() {
            "Park to edit assignments"
        } else {
            "Select a learned button"
        };
        self.p.note(Area(282, 402, 360, 62), note, 16);
    }

    pub(super) fn wheel_key(&mut self, m: &Panel, slot: u8, mode: u8, from: u8, to: u8) {
        self.header(&format!("Steering key {}", u16::from(slot) + 1), true, true);
        let t = self.p.t;
        if !m.wheel_editable(slot, mode, from) {
            self.p.note(
                Area(126, 208, 676, 64),
                "Button unavailable. Check the current assignments.",
                18,
            );
        } else if to == 0 {
            for (i, &(code, name)) in FUNCTIONS.iter().enumerate() {
                let r = Area(
                    116 + (i % 3) as i32 * 235,
                    84 + (i / 3) as i32 * 76,
                    226,
                    68,
                );
                if code == from {
                    self.p.block(r, 25, t.shade);
                    self.p.label(r, name, 18, t.on_shade);
                } else {
                    self.text_action(
                        r,
                        name,
                        Act::Menu(Command::Open(View::WheelKey {
                            slot,
                            mode,
                            from,
                            to: code,
                        })),
                        false,
                    );
                }
            }
        } else if m.wheel_request().is_some() {
            self.p.label(
                Area(120, 119, 690, 58),
                "Change button assignment?",
                25,
                t.text,
            );
            self.p.label(
                Area(120, 185, 690, 64),
                &format!("{}  →  {}", function(from).unwrap(), function(to).unwrap()),
                25,
                t.key,
            );
            self.p.note(
                Area(120, 253, 690, 48),
                "Only this steering button will change.",
                17,
            );
            self.text_action(
                Area(146, 344, 246, 72),
                "Cancel",
                Act::Menu(Command::Back),
                false,
            );
            self.text_action(
                Area(414, 344, 372, 72),
                "Hold 2 seconds to apply",
                Act::Menu(Command::Confirm("wheel_assign")),
                true,
            );
        }
    }
}
