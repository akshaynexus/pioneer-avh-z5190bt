//! Only the receiver's current band is addressable by the tuner commands.
//! Capture the session and full radio item before offering a BSM confirmation.
use super::{phone, Act, Area, Command, Frame, Panel, View};
use crate::media::{Now, Transport::*};
use alloc::{format, string::String};

#[path = "radio_pty.rs"]
mod pty;
pub use pty::PtySearch;

const BANDS: [&str; 4] = ["FM1", "FM2", "FM3", "AM"];

impl Panel {
    pub(crate) fn live_radio(&self) -> Option<&Now> {
        let t = self.telemetry.as_ref()?;
        if !self.factory_home
            || self.radio_pty_active()
            || self.settings.mixer.active_source() != 3
            || t.front_source != 2
            || t.top_window != 43
            || t.ext_mode != 0
            || t.cam_mode != 0
            || phone::busy(t)
        {
            return None;
        }
        self.now
            .as_ref()
            .filter(|n| n.source == 3 && n.state != 0 && n.valid())
    }

    pub(crate) fn radio_review(&self) -> Option<View> {
        let n = self.live_radio()?;
        let stop = n.command(CancelBestStations, 0).is_some();
        if !stop {
            n.command(BestStations, 0)?;
        }
        Some(View::RadioScan {
            session: n.session,
            item: n.item,
            stop,
        })
    }

    pub(super) fn radio_action(&self, id: &str) -> Option<Act> {
        match id {
            "radio_band" => self
                .live_radio()?
                .command(Band, 0)
                .map(|_| Act::Media(Band)),
            "bsm" => Some(Act::Menu(Command::Open(self.radio_review()?))),
            "pty" if self.radio_pty_request(Command::Tap("pty_open")).is_some() => {
                Some(Act::Menu(Command::Tap("pty_open")))
            }
            _ => None,
        }
    }

    pub(super) fn radio_readout(&self, id: &str) -> String {
        let Some(n) = self.live_radio() else {
            return "Select Radio on Home".into();
        };
        let band = BANDS[n.band as usize];
        match id {
            "radio_band" if n.command(Band, 0).is_some() => format!("{band} · Change band"),
            "radio_band" => band.into(),
            "pty" if n.band == 3 => "FM only".into(),
            "pty" if self.radio_action("pty").is_some() => {
                if n.artist().is_empty() {
                    "Search by type".into()
                } else {
                    format!("{} · Search", n.artist())
                }
            }
            "pty" if n.artist().is_empty() => "No program type".into(),
            "pty" => n.artist().into(),
            _ if n.command(CancelBestStations, 0).is_some() => format!("Stop {band} scan"),
            _ if n.command(BestStations, 0).is_some() => format!("Scan {band}"),
            _ => "Waiting for tuner".into(),
        }
    }
}

impl Frame {
    pub(super) fn radio_review(&mut self, m: &Panel) {
        self.header("Best stations memory", true, true);
        let t = self.p.t;
        let current = m.radio_review().filter(|v| Some(*v) == m.menu.current());
        let (Some(View::RadioScan { stop, .. }), Some(n)) = (current, m.live_radio()) else {
            self.p
                .label(Area(120, 176, 692, 52), "Tuner changed", 25, t.text);
            self.p.note(
                Area(120, 232, 692, 42),
                "Go back and review the current band.",
                18,
            );
            return;
        };
        let band = BANDS[n.band as usize];
        let (title, detail, button, control) = if stop {
            (
                format!("Stop scanning {band}?"),
                "Presets already changed by the scan will stay saved.",
                "Stop scan",
                CancelBestStations,
            )
        } else {
            (
                format!("Replace {band} presets?"),
                "Pioneer will scan this band and save up to six strong stations.",
                "Scan & replace",
                BestStations,
            )
        };
        let y = if stop { 150 } else { 100 };
        self.p.label(Area(120, y, 692, 52), &title, 26, t.text);
        self.p
            .text(Area(120, y + 56, 692, 44), detail, 18, t.hint, false, true);
        if !stop {
            self.radio_preset_summary(n);
        }
        self.text_action(
            Area(258, 328, 182, 68),
            "Back",
            Act::Menu(Command::Back),
            false,
        );
        self.text_action(Area(464, 328, 206, 68), button, Act::Media(control), true);
    }
}
