//! PTY search is driven by the receiver's live mode. Opening, changing,
//! searching, cancelling and closing each need their own tap.
use super::{Act, Area, Command, Frame, Panel, View};
use crate::{
    bridge::{NativeTelemetry, AVH_ACT_RADIO_PTY},
    menu::radio_settings::parked,
    ui::Page,
};
use alloc::format;

const READY: u8 = 1;
const PICKING: u8 = 145;
const SEARCHING: u8 = 9;
const GROUPS: [&str; 4] = ["News & info", "Popular", "Classics", "Others"];

fn route(t: &NativeTelemetry) -> bool {
    t.front_source == 2 && t.radio_family == 1 && (1..=3).contains(&t.radio_subband)
}

impl Panel {
    pub(crate) fn radio_pty_active(&self) -> bool {
        self.factory_home
            && self.telemetry.as_ref().is_some_and(|t| {
                route(t)
                    && (matches!(t.radio_pty_mode, PICKING | SEARCHING)
                        || (t.radio_pty_mode == READY && t.radio_pty_group == 0x80))
            })
    }

    pub(crate) fn radio_pty_request(&self, cmd: Command) -> Option<(u32, i32, i32)> {
        let t = self.telemetry.as_ref()?;
        let settings =
            self.page == Page::Settings && self.menu.current() == Some(View::Leaf("stations"));
        let player = self.page == Page::Player && self.settings.mixer.active_source() == 3;
        if !self.factory_home || (!settings && !player) || !route(t) || t.radio_pty_group > 4 {
            return None;
        }
        parked(t).ok()?;
        let Command::Tap(id) = cmd else { return None };
        let target = match (id, t.radio_pty_mode, t.radio_pty_group) {
            ("pty_open", READY, 0) if settings => {
                let n = self.live_radio()?;
                if n.band + 1 != u32::from(t.radio_subband)
                    || n.command(crate::media::Transport::Band, 0).is_none()
                {
                    return None;
                }
                1
            }
            ("pty_up", PICKING, 1..=4) if settings => 2,
            ("pty_down", PICKING, 1..=4) if settings => 3,
            ("pty_search", PICKING, 1..=4) if settings => 4,
            ("pty_cancel", SEARCHING, _) => 5,
            ("pty_close", PICKING, _) => 6,
            _ => return None,
        };
        let stamp = i32::from_le_bytes([
            t.front_source,
            t.radio_pty_mode,
            t.radio_subband,
            t.radio_pty_group,
        ]);
        Some((AVH_ACT_RADIO_PTY, target, stamp))
    }
}

impl Frame {
    pub(in crate::menu) fn radio_pty_panel(&mut self, m: &Panel) -> bool {
        if !m.radio_pty_active() {
            return false;
        }
        self.header("Program type", true, true);
        self.pty_body(m, false);
        true
    }

    pub(crate) fn radio_pty_player(&mut self, m: &Panel) -> bool {
        if !m.radio_pty_active() {
            return false;
        }
        self.pty_body(m, true);
        true
    }

    fn pty_button(&mut self, m: &Panel, area: Area, id: &'static str, title: &str, primary: bool) {
        let cmd = Command::Tap(id);
        let enabled = m.radio_pty_request(cmd).is_some();
        let t = self.p.t;
        let bg = if enabled && primary { t.key } else { t.rail };
        let ink = if !enabled {
            t.hint
        } else if primary {
            t.on_key
        } else {
            t.key
        };
        self.p
            .block(Area(area.0, area.cy() - 30, area.2, 60), 30, bg);
        self.p.label(area, title, 19, ink);
        if enabled {
            self.add(area, Act::Menu(cmd));
        }
    }

    fn pty_body(&mut self, m: &Panel, player: bool) {
        let Some(tel) = m.telemetry.as_ref() else {
            return;
        };
        let t = self.p.t;
        let searching = tel.radio_pty_mode == SEARCHING;
        let pending = tel.radio_pty_group & 0x80 != 0;
        let group = tel.radio_pty_group & 0x7f;
        let label = match group {
            1..=4 => GROUPS[group as usize - 1],
            _ => "Program type",
        };
        let opening = tel.radio_pty_mode == READY;
        let status = if opening {
            "Opening search"
        } else if searching {
            "Searching"
        } else {
            "Program type search"
        };
        self.p.block(Area(116, 90, 694, 196), 32, t.rail);
        self.p.label(
            Area(132, 111, 662, 38),
            &format!("FM{}  ·  {status}", tel.radio_subband),
            18,
            t.hint,
        );
        self.p.label(Area(136, 153, 654, 68), label, 36, t.text);
        let message = if let Err(reason) = parked(tel) {
            reason
        } else if pending || (group == 0 && !searching) {
            "Waiting for the receiver"
        } else if searching {
            "The tuner is looking for a matching station."
        } else if player {
            "Tap Resume to choose a category and search."
        } else {
            "Choose a category, then tap Search."
        };
        self.p.label(Area(145, 224, 642, 40), message, 17, t.hint);
        if opening {
            return;
        } else if searching {
            self.pty_button(
                m,
                Area(339, 312, 248, 80),
                "pty_cancel",
                "Cancel search",
                true,
            );
        } else if player {
            self.pty_button(
                m,
                Area(339, 312, 248, 80),
                "pty_close",
                "Close search",
                false,
            );
        } else {
            self.pty_button(m, Area(116, 312, 144, 80), "pty_close", "Close", false);
            self.pty_button(m, Area(290, 312, 142, 80), "pty_up", "Up", false);
            self.pty_button(m, Area(446, 312, 142, 80), "pty_down", "Down", false);
            self.pty_button(m, Area(610, 312, 200, 80), "pty_search", "Search", true);
        }
        if !player {
            self.p.label(
                Area(120, 419, 690, 44),
                "Back leaves the search available on Radio.",
                16,
                t.hint,
            );
        }
    }
}
