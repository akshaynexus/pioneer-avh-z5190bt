//! Parked direct dial. Only a fresh, unambiguous hands-free route can
//! open the editor, review a number and hand it to Task 31 once.
use super::{phone, Act, Area, Command, Frame, Panel, View};
use crate::bridge::NativeTelemetry;

#[derive(Default, PartialEq)]
enum Stage {
    #[default]
    Enter,
    Review,
    Submitted(bool),
}

#[derive(Default)]
pub(super) struct DialEditor {
    // Task 31 adds a zero byte. Pioneer copies all 33 bytes before putting
    // the selected registration in the last byte of the outbound packet.
    number: [u8; 32],
    len: usize,
    ticket: u32,
    stage: Stage,
}

// Preview copies, snapshots and the generic action queue never carry digits.
impl Clone for DialEditor {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl DialEditor {
    fn clear(&mut self) {
        super::pairing::wipe(&mut self.number);
        self.len = 0;
        self.ticket = 0;
        self.stage = Stage::Enter;
    }
}

impl Drop for DialEditor {
    fn drop(&mut self) {
        self.clear();
    }
}

fn ticket(t: &NativeTelemetry) -> Option<u32> {
    let key = t.bt_call_token;
    (phone::parked(t)
        && t.bt_hfp_state == 1
        && !phone::hands_free_name(t).is_empty()
        && t.bt_generation != 0
        && (1..=0x7fff).contains(&(key >> 16))
        && (key >> 8) as u8 == t.bt_generation
        && key as u8 == t.bt_hfp_slot)
        .then_some(key)
}

impl Panel {
    pub(super) fn dial_ticket(&self) -> Option<u32> {
        if !self.factory_home || self.page != super::Page::Settings {
            return None;
        }
        ticket(self.telemetry.as_ref()?)
    }

    pub(super) fn start_dial(&mut self) {
        if !matches!(
            self.menu.current(),
            Some(View::HandsFree | View::Leaf("calls"))
        ) {
            return;
        }
        let Some(ticket) = self.dial_ticket() else {
            return;
        };
        self.menu.push(View::Dial);
        if self.menu.current() == Some(View::Dial) {
            self.menu.dial.clear();
            self.menu.dial.ticket = ticket;
        }
    }

    #[cfg(any(test, target_os = "none"))]
    pub(crate) fn dial_interrupted(&self, snap: &NativeTelemetry) -> bool {
        self.menu.current() == Some(View::Dial) && ticket(snap) != Some(self.menu.dial.ticket)
    }

    pub(crate) fn cancel_dial(&mut self) {
        if self.menu.current() == Some(View::Dial) {
            self.menu.dial.clear();
            self.menu.stack.pop();
        }
    }

    pub(crate) fn edit_dial(&mut self, act: Act) {
        if self.menu.current() != Some(View::Dial)
            || self.dial_ticket() != Some(self.menu.dial.ticket)
        {
            self.cancel_dial();
            return;
        }
        let d = &mut self.menu.dial;
        match (&d.stage, act) {
            (Stage::Enter, Act::DialDigit(i @ 0..=9)) if d.len < d.number.len() => {
                d.number[d.len] = b'0' + i;
                d.len += 1;
            }
            (Stage::Enter, Act::DialErase) if d.len != 0 => {
                d.len -= 1;
                super::pairing::wipe(&mut d.number[d.len..]);
            }
            (Stage::Enter, Act::DialClear) => {
                super::pairing::wipe(&mut d.number);
                d.len = 0;
            }
            (Stage::Enter, Act::DialReview) if d.len >= 2 => d.stage = Stage::Review,
            (Stage::Review, Act::DialEdit) => d.stage = Stage::Enter,
            (Stage::Review, Act::DialSend) => d.stage = Stage::Submitted(true),
            _ => (),
        }
    }

    #[cfg(any(test, target_os = "none"))]
    pub(crate) fn take_dial(&mut self, transfer: impl FnOnce(&[u8; 32])) -> u32 {
        if self.menu.dial.stage != Stage::Submitted(true) {
            return 0;
        }
        let key = self.menu.dial.ticket;
        if self.menu.current() != Some(View::Dial) || self.dial_ticket() != Some(key) {
            self.menu.dial.clear();
            return 0;
        }
        let d = &mut self.menu.dial;
        transfer(&d.number);
        super::pairing::wipe(&mut d.number);
        d.len = 0;
        d.stage = Stage::Submitted(false);
        key
    }
}

impl Frame {
    pub(super) fn dial_pad(&mut self, m: &Panel) {
        let d = &m.menu.dial;
        let t = self.p.t;
        let review = d.stage == Stage::Review;
        self.header(if review { "Review call" } else { "Dial pad" }, true, true);
        let ready = m.dial_ticket() == Some(d.ticket);
        if !ready || matches!(d.stage, Stage::Submitted(_)) {
            self.p.label(
                Area(120, 150, 690, 64),
                if ready {
                    "Check your phone"
                } else {
                    "Dial pad unavailable"
                },
                26,
                t.text,
            );
            self.p.note(
                Area(120, 217, 690, 60),
                "No call has been confirmed by the phone.",
                18,
            );
            self.text_action(
                Area(355, 312, 216, 68),
                "Back",
                Act::Menu(Command::Back),
                false,
            );
            return;
        }
        let name = m.telemetry.as_ref().map_or("", phone::hands_free_name);
        let digits = core::str::from_utf8(&d.number[..d.len]).unwrap_or_default();
        if review {
            self.p.label(Area(118, 103, 694, 46), name, 21, t.hint);
            self.p.label(Area(118, 158, 694, 65), digits, 29, t.text);
            self.text_action(Area(178, 250, 270, 72), "Edit number", Act::DialEdit, false);
            // Keep confirmation clear of the keyboard and Review target.
            self.text_action(Area(482, 250, 270, 72), "Place call", Act::DialSend, true);
            self.p.note(
                Area(118, 349, 694, 60),
                "The receiver saves the last dialed number.",
                17,
            );
            return;
        }
        for (i, label) in [
            "1", "2", "3", "4", "5", "6", "7", "8", "9", "Erase", "0", "Clear",
        ]
        .iter()
        .enumerate()
        {
            let x = 120 + 112 * (i as i32 % 3);
            let y = 84 + 92 * (i as i32 / 3);
            let (act, enabled) = match i {
                9 => (Act::DialErase, d.len != 0),
                11 => (Act::DialClear, d.len != 0),
                _ => (
                    Act::DialDigit(if i == 10 { 0 } else { i as u8 + 1 }),
                    d.len < 32,
                ),
            };
            let r = Area(x, y, 104, 80);
            self.p.block(r, 22, t.rail);
            self.p.label(
                r,
                label,
                if i == 9 || i == 11 { 17 } else { 24 },
                if enabled { t.key } else { t.hint },
            );
            if enabled {
                self.add(r, act);
            }
        }
        self.p.label(Area(458, 100, 354, 55), name, 20, t.hint);
        if digits.is_empty() {
            self.p
                .label(Area(458, 190, 354, 60), "Enter a number", 22, t.text);
        } else {
            let (first, second) = digits.split_at(digits.len().min(16));
            self.p.label(Area(458, 170, 354, 45), first, 25, t.text);
            self.p.label(Area(458, 217, 354, 45), second, 25, t.text);
        }
        if d.len >= 2 {
            self.text_action(Area(482, 350, 270, 78), "Review", Act::DialReview, true);
        } else {
            self.p.note(
                Area(458, 330, 354, 74),
                "Enter 2 to 32 digits before review.",
                17,
            );
        }
    }
}
