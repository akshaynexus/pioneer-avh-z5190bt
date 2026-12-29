//! Source-specific views. Playback, stations and capabilities are supplied
//! by the receiver. Level, mute and other tuning are local DSP controls.
use super::*;
use crate::{
    media::{self, Transport::*},
    menu::Command,
};

impl Panel {
    pub fn source_enabled(&self, id: u8) -> bool {
        match id {
            2 => self.settings.value("bt_audio") != 0,
            5 => self.settings.value("aux") != 0,
            _ => id < 6,
        }
    }
}
fn clock(ms: u32) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}
fn frequency(khz: u32) -> String {
    if khz == 0 {
        "—".into()
    } else if khz < 60000 {
        format!("{khz}")
    } else if khz.is_multiple_of(100) {
        format!("{}.{}", khz / 1000, khz / 100 % 10)
    } else {
        format!("{}.{:02}", khz / 1000, khz / 10 % 100)
    }
}
/// Avoid shrinking long names to illegible sizes on a seven inch panel.
fn short(s: &str, n: usize) -> String {
    if s.chars().count() > n {
        format!("{}…", s.chars().take(n - 1).collect::<String>())
    } else {
        s.into()
    }
}
impl Frame {
    pub(super) fn player(&mut self, m: &Panel) {
        let t = self.p.t;
        let src = m.settings.mixer.active_source();
        let (heading, options, page) = match src {
            2 => ("Bluetooth audio", "Devices", "bluetooth"),
            3 => ("Radio", "Tuner settings", "stations"),
            4 => ("USB audio", "Playback", "volume"),
            _ => ("AUX", "Input settings", "input"),
        };
        if m.factory_home {
            self.p.dot(135, 42, 22., t.rail);
        }
        self.p.icon(Icon::Back, 135, 42, 26, t.key);
        self.add(Area(104, 10, 64, 64), Act::Show(Page::Home));
        self.p
            .text(Area(178, 10, 415, 64), heading, 30, t.text, false, false);
        self.text_action(
            Area(620, 10, 192, 64),
            options,
            Act::OpenSourceSetting(page),
            false,
        );
        let live = m
            .now
            .as_ref()
            .filter(|v| v.state != 0 && v.source == u32::from(src));
        let slot = (0..6).find(|&i| m.settings.mixer.source_at(i) as u8 == src);
        match (src, live) {
            (3, Some(n)) if m.factory_home && n.caps == 0 => self.native_tuner(n, slot),
            (2 | 4, Some(n)) if m.factory_home && n.caps == 0 => self.native_track(src, n, slot),
            (5, Some(_)) if m.factory_home => {
                self.p.dot(464, 142, 38., t.rail);
                self.p.icon(Icon::Source(src), 464, 142, 40, t.key);
                self.p.text(
                    Area(126, 192, 676, 40),
                    "AUX active on Pioneer",
                    24,
                    t.text,
                    false,
                    true,
                );
                self.p.text(
                    Area(126, 236, 676, 38),
                    "Control playback on the connected device or in Pioneer.",
                    17,
                    t.hint,
                    false,
                    true,
                );
                self.native_player_actions("Open AUX", slot);
            }
            (3, Some(n)) => self.tuner(n),
            (2 | 4, Some(n)) => self.track(n),
            _ => {
                if m.factory_home && live.is_none() {
                    let reported_unavailable = m
                        .now
                        .as_ref()
                        .is_some_and(|v| v.state == 0 && v.source == u32::from(src));
                    let (title, note) = if reported_unavailable {
                        match src {
                            2 => (
                                "Bluetooth audio unavailable",
                                "Connect a Bluetooth device or enable BT audio in Pioneer.",
                            ),
                            3 => (
                                "Radio unavailable",
                                "Tuner is unavailable or locked out right now. Check Pioneer.",
                            ),
                            4 => (
                                "USB audio unavailable",
                                "Connect a USB drive not used by Android Auto, or check Pioneer.",
                            ),
                            _ => (
                                "AUX unavailable",
                                "AUX input is unavailable right now. Check cable or Pioneer.",
                            ),
                        }
                    } else {
                        (
                            "Waiting for Pioneer status",
                            "Opening source in Pioneer if available, or tap Pioneer below.",
                        )
                    };
                    self.p.dot(464, 142, 38., t.rail);
                    self.p.icon(Icon::Source(src), 464, 142, 40, t.key);
                    self.p
                        .text(Area(126, 192, 676, 40), title, 24, t.text, false, true);
                    self.p
                        .text(Area(126, 236, 676, 38), note, 17, t.hint, false, true);
                    self.native_player_actions("Try again", slot);
                } else {
                    let (title, note) = match (src, live) {
                        (5, Some(_)) => (
                            "Line input active",
                            "Use the connected device to control playback.",
                        ),
                        (5, _) => (
                            "No AUX signal reported",
                            "Check the cable and the volume on the source device.",
                        ),
                        (2, _) => (
                            "Waiting for Bluetooth audio",
                            "Choose an audio device to start playback.",
                        ),
                        (3, _) => (
                            "Tuner unavailable",
                            "Stations appear when the radio reports a signal.",
                        ),
                        _ => (
                            "Waiting for USB audio",
                            "Connect a compatible storage device to start playback.",
                        ),
                    };
                    self.p.dot(464, 160, 46., t.rail);
                    self.p.icon(Icon::Source(src), 464, 160, 48, t.key);
                    self.p
                        .text(Area(126, 219, 676, 48), title, 26, t.text, false, true);
                    self.p
                        .text(Area(126, 268, 676, 44), note, 18, t.hint, false, true);
                }
            }
        }
        self.rule(383);
        let muted = m.settings.value("monitor_mute") != 0;
        let level = m.settings.value("monitor_db");
        if m.factory_home {
            self.p
                .left(Area(116, 396, 150, 38), "Local level", 18, t.text);
            self.p.note(Area(116, 434, 150, 26), "Not amp volume", 14);
        } else {
            self.p
                .left(Area(118, 394, 170, 70), "Media level", 19, t.text);
        }
        for (delta, x, icon) in [(-1, 312, Icon::Minus), (1, 532, Icon::Plus)] {
            let enabled = (-60..=0).contains(&(level + delta));
            if m.factory_home && enabled {
                self.p.dot(x, 431, 22., t.rail);
            }
            self.p
                .icon(icon, x, 431, 29, if enabled { t.key } else { t.edge });
            if enabled {
                self.add(Area(x - 42, 395, 84, 72), Act::Level(delta));
            }
        }
        self.p
            .label(Area(354, 395, 136, 72), &format!("{level} dB"), 23, t.text);
        let mute_area = if m.factory_home {
            Area(634, 395, 174, 72)
        } else {
            Area(638, 395, 174, 72)
        };
        self.text_action(
            mute_area,
            if muted { "Unmute" } else { "Mute" },
            Act::Menu(Command::Tap("monitor_mute")),
            muted,
        );
    }

    fn native_player_actions(&mut self, retry_label: &str, slot: Option<usize>) {
        let t = self.p.t;
        if let Some(i) = slot {
            self.text_action(
                Area(196, 294, 240, 64),
                retry_label,
                Act::Source(i),
                true,
            );
            let r = Area(456, 294, 260, 64);
            self.p.block(Area(r.0 + 4, r.cy() - 26, r.2 - 8, 52), 26, t.key);
            self.p.icon(Icon::Back, r.0 + 34, r.cy(), 22, t.on_key);
            self.p.label(
                Area(r.0 + 48, r.1, r.2 - 58, r.3),
                "Return to Pioneer",
                18,
                t.on_key,
            );
            self.add(r, Act::Pioneer);
        } else {
            let r = Area(314, 294, 300, 64);
            self.p.block(Area(r.0 + 6, r.cy() - 26, r.2 - 12, 52), 26, t.key);
            self.p.icon(Icon::Back, r.0 + 40, r.cy(), 22, t.on_key);
            self.p.label(
                Area(r.0 + 54, r.1, r.2 - 64, r.3),
                "Return to Pioneer",
                18,
                t.on_key,
            );
            self.add(r, Act::Pioneer);
        }
    }

    fn native_track(&mut self, src: u8, n: &Now, slot: Option<usize>) {
        let t = self.p.t;
        let state_text = if n.state == media::PLAYING {
            "Playing on Pioneer"
        } else if n.state == media::PAUSED {
            "Paused on Pioneer"
        } else {
            "Ready on Pioneer"
        };
        let fallback_title = if src == 2 {
            "Bluetooth audio"
        } else {
            "USB audio"
        };
        let title = if n.title().is_empty() {
            fallback_title
        } else {
            n.title()
        };
        self.p.text(
            Area(132, 92, 664, 52),
            &short(title, 36),
            29,
            t.text,
            true,
            true,
        );
        let subtitle = if !n.artist().is_empty() {
            short(n.artist(), 48)
        } else {
            state_text.into()
        };
        self.p.text(
            Area(132, 146, 664, 40),
            &subtitle,
            20,
            t.hint,
            false,
            true,
        );
        let note = if !n.artist().is_empty() {
            format!("{state_text} · Control playback in Pioneer")
        } else {
            "Read-only status · Control playback in Pioneer".into()
        };
        self.p
            .text(Area(126, 206, 676, 40), &note, 17, t.hint, false, true);
        self.native_player_actions("Open in Pioneer", slot);
    }

    fn native_tuner(&mut self, n: &Now, slot: Option<usize>) {
        let t = self.p.t;
        let band = ["FM1", "FM2", "FM3", "AM"][n.band as usize];
        let unit = if n.band == 3 { "kHz" } else { "MHz" };
        let title = if n.title().is_empty() {
            format!("{band}  ·  {unit}")
        } else {
            format!("{}  ·  {unit}", short(n.title(), 26))
        };
        self.p
            .text(Area(224, 81, 480, 40), &title, 19, t.hint, false, true);
        self.p
            .label(Area(302, 119, 324, 91), &frequency(n.khz), 67, t.text);
        self.p.text(
            Area(126, 224, 676, 38),
            "Read-only tuner status · Control tuning in Pioneer",
            17,
            t.hint,
            false,
            true,
        );
        self.native_player_actions("Open Radio", slot);
    }

    fn track(&mut self, n: &Now) {
        let t = self.p.t;
        let play = n.state == media::PLAYING;
        let title = if n.title().is_empty() {
            "Audio track"
        } else {
            n.title()
        };
        self.p.text(
            Area(132, 89, 664, 56),
            &short(title, 36),
            31,
            t.text,
            true,
            true,
        );
        let caption = if !n.artist().is_empty() {
            n.artist()
        } else if play {
            "Playing"
        } else if n.state == media::PAUSED {
            "Paused"
        } else {
            "Ready"
        };
        self.p.text(
            Area(132, 143, 664, 44),
            &short(caption, 48),
            21,
            t.hint,
            false,
            true,
        );
        if n.duration_ms != 0 {
            let fill = (640 * u64::from(n.position_ms) / u64::from(n.duration_ms)) as i32;
            self.p.block(Area(144, 218, 640, 8), 4, t.track);
            if fill > 0 {
                self.p.block(Area(144, 218, fill, 8), 4, t.key);
            }
            if n.command(Seek, 144).is_some() {
                self.p.block(Area(141 + fill, 205, 6, 34), 3, t.key);
                self.add(Area(120, 191, 688, 86), Act::Media(Seek));
            }
            self.p
                .note(Area(144, 237, 176, 36), &clock(n.position_ms), 16);
            self.p
                .label(Area(671, 237, 126, 36), &clock(n.duration_ms), 16, t.hint);
        } else {
            self.p.text(
                Area(170, 201, 588, 62),
                "Live audio",
                18,
                t.key,
                false,
                true,
            );
        }
        for (x, name, control, on) in [
            (120, "Shuffle", Shuffle, n.modes & media::SHUFFLE != 0),
            (674, "Repeat", Repeat, n.modes & media::REPEAT != 0),
        ] {
            let r = Area(x, 284, 134, 82);
            if n.command(control, 0).is_some() {
                self.text_action(r, name, Act::Media(control), on);
            }
        }
        for (x, icon, control) in [(309, Icon::Previous, Previous), (619, Icon::Next, Next)] {
            if n.command(control, 0).is_some() {
                self.p.block(Area(x - 38, 295, 76, 60), 30, t.rail);
                self.p.icon(icon, x, 325, 35, t.key);
                self.add(Area(x - 48, 282, 96, 86), Act::Media(control));
            }
        }
        let toggle = if play { Pause } else { Play };
        if n.command(toggle, 0).is_some() {
            self.p.block(Area(376, 292, 176, 66), 33, t.key);
            self.p.label(
                Area(376, 282, 176, 86),
                if play { "Pause" } else { "Play" },
                22,
                t.on_key,
            );
            self.add(Area(366, 282, 196, 86), Act::Media(toggle));
        } else {
            self.p.label(
                Area(366, 282, 196, 86),
                if play {
                    "Playing"
                } else if n.state == media::PAUSED {
                    "Paused"
                } else {
                    "Ready"
                },
                21,
                t.hint,
            );
        }
    }
    fn tuner(&mut self, n: &Now) {
        let t = self.p.t;
        let band = ["FM1", "FM2", "FM3", "AM"][n.band as usize];
        let unit = if n.band == 3 { "kHz" } else { "MHz" };
        let title = if n.title().is_empty() {
            format!("{band}  ·  {unit}")
        } else {
            format!("{}  ·  {unit}", short(n.title(), 26))
        };
        self.p
            .text(Area(224, 81, 480, 40), &title, 19, t.hint, false, true);
        self.p
            .label(Area(302, 119, 324, 91), &frequency(n.khz), 67, t.text);
        for (x, icon, control) in [(228, Icon::Minus, Down), (700, Icon::Plus, Up)] {
            if n.command(control, 0).is_some() {
                self.p.dot(x, 163, 32., t.rail);
                self.p.icon(icon, x, 163, 35, t.key);
                self.add(Area(x - 52, 119, 104, 88), Act::Media(control));
            }
        }
        for (x, label, control) in [
            (128, "Seek down", ScanDown),
            (368, band, Band),
            (608, "Seek up", ScanUp),
        ] {
            if n.command(control, 0).is_some() {
                self.text_action(
                    Area(x, 211, 192, 68),
                    label,
                    Act::Media(control),
                    control == Band,
                );
            }
        }
        for (slot, &khz) in n.presets.iter().enumerate() {
            let x = 116 + 117 * slot as i32;
            let active = khz == n.khz;
            let ink = if active { t.on_shade } else { t.text };
            self.p.block(
                Area(x, 288, 110, 79),
                20,
                if active { t.shade } else { t.rail },
            );
            self.p.label(
                Area(x, 294, 110, 27),
                &format!("P{}", slot + 1),
                14,
                if active { t.on_shade } else { t.hint },
            );
            self.p
                .label(Area(x, 319, 110, 41), &frequency(khz), 20, ink);
            let control = Recall(slot as u8);
            if n.command(control, 0).is_some() {
                self.add(Area(x, 288, 110, 79), Act::Media(control));
            }
        }
    }
}
