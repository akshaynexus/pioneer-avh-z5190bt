//! Live receiver feedback. Stock handles physical keys once. These touch
//! actions use the same capabilities as the player and never replay a key.
use super::{Act, Area, Frame, Panel};
use crate::media::{Transport::*, PLAYING};
use alloc::{format, string::String};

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
        let live = m.now.as_ref().filter(|n| n.state != 0 && n.source == expected);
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
                }.into()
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
                let middle = if n.state == PLAYING { ("Pause", Pause) } else { ("Play", Play) };
                [("Previous", Previous), middle, ("Next", Next)]
            };
            for (x, (label, action)) in [106, 346, 586].into_iter().zip(actions) {
                if n.command(action, 0).is_some() {
                    self.text_action(Area(x, 342, 226, 68), label, Act::Media(action), true);
                }
            }
        }
        self.p.note(
            Area(116, 420, 696, 48),
            "Press a steering button to see the result here. Button assignments stay with Pioneer.",
            16,
        );
    }
}
