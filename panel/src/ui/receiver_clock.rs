//! Editing the running Material clock never writes the receiver. Only a
//! parked, reviewed change can leave the panel as a hardware request.
use super::{Act, Area, Command, Frame, Panel};
use avh_state::clock::Date;

impl Panel {
    pub(crate) fn review_clock(&self) -> Result<(u32, u32), &'static str> {
        if self.time_unset {
            return Err("Waiting for receiver time");
        }
        let edit = self.settings.receiver_clock_edit().ok_or_else(|| {
            if self.settings.clock().0[0] < 2000 {
                "Receiver years are 2000–2099"
            } else {
                "Showing receiver time"
            }
        })?;
        self.update_source()?;
        if self.telemetry.as_ref().is_none_or(|t| !t.autoeq_idle()) {
            return Err("Waiting for the audio processor");
        }
        Ok(edit)
    }

    pub(super) fn receiver_clock_note(&self) -> &'static str {
        match self.review_clock() {
            Ok(_) => "Material time adjusted. Review to set the receiver too.",
            Err(reason) => reason,
        }
    }
}

impl Frame {
    pub(super) fn clock_review(&mut self, m: &Panel, expected: u32, target: u32) {
        self.header("Set receiver clock", true, true);
        let t = self.p.t;
        for (x, label, stamp) in [(112, "Receiver", expected), (468, "New time", target)] {
            let Some(date) = Date::from_minutes(stamp) else {
                return;
            };
            let style = if m.settings.value("clock") == 1 { 1 } else { 2 };
            let order = if m.settings.value("date_order") == 2 {
                2
            } else {
                1
            };
            self.p.block(Area(x, 100, 340, 184), 26, t.rail);
            self.p.label(Area(x, 114, 340, 36), label, 18, t.hint);
            self.p
                .label(Area(x, 154, 340, 70), &date.time(style), 40, t.text);
            self.p
                .label(Area(x, 230, 340, 36), &date.date(order), 19, t.key);
        }
        self.p.label(
            Area(110, 300, 700, 56),
            "After applying, Material will follow the receiver clock.",
            18,
            t.text,
        );
        self.text_action(
            Area(112, 378, 340, 76),
            "Keep local",
            Act::Menu(Command::Back),
            false,
        );
        let apply = Area(468, 378, 340, 76);
        match m.review_clock() {
            Ok(edit) if edit == (expected, target) => self.text_action(
                apply,
                "Set receiver",
                Act::Menu(Command::Confirm("apply_clock")),
                true,
            ),
            Ok(_) => self
                .p
                .label(apply, "Time changed. Review again.", 17, t.hint),
            Err(reason) => self.p.label(apply, reason, 17, t.hint),
        }
    }
}
