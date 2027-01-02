//! Receiver phone controls. Discovery is phone-initiated. Incoming calls and
//! pairing questions cover every page until the controller ends them.
use super::{Act, Area, Command, Frame, Panel, View};
use crate::bridge::{
    NativeTelemetry, PairPhase, AVH_ACT_BT_AUTOANSWER, AVH_ACT_BT_AUTOCONN, AVH_ACT_BT_CLEAR_MEM,
    AVH_ACT_BT_CONNECT, AVH_ACT_BT_DELETE, AVH_ACT_BT_DISCONNECT, AVH_ACT_BT_SELECT_DEV,
    AVH_ACT_BT_VISIBILITY, AVH_PROJ_AA_CALL,
};
use alloc::{boxed::Box, format};

pub(super) fn busy(t: &NativeTelemetry) -> bool {
    // All call phases block changes to paired phones and connection settings.
    t.bt_hfp_state >= 2
        || t.front_source == 7
        || t.proj_audio_focus & AVH_PROJ_AA_CALL != 0
        || t.bt_pin_ready == 2
}

pub(super) fn parked(t: &NativeTelemetry) -> bool {
    t.bt_pin_ready == 1
        && t.parking_brake == 2
        && !busy(t)
        && (1..=34).contains(&t.front_source)
        && t.top_window == 43
        && t.cam_mode == 0
        && t.proj_audio_focus == 0
        && t.ext_mode == 0
        && t.carplay_raw == 0
        && t.aap_connected == 0
}

pub(super) fn hands_free_name(t: &NativeTelemetry) -> &str {
    if t.bt_hfp_state != 0 && (1..=5).contains(&t.bt_hfp_slot) {
        t.bt_name_str(usize::from(t.bt_hfp_slot - 1))
    } else {
        ""
    }
}

pub(super) fn active_name(t: &NativeTelemetry) -> &str {
    if t.bt_connected != 0 && !t.bt_device_str().is_empty() {
        t.bt_device_str()
    } else {
        hands_free_name(t)
    }
}

fn registered(t: &NativeTelemetry, slot: u8) -> bool {
    (1..=5).contains(&slot) && !t.bt_name_str(usize::from(slot - 1)).is_empty()
}

impl Panel {
    pub(super) fn bt_switch(&self, id: &str) -> Option<bool> {
        let t = self.telemetry.as_ref()?;
        match id {
            "auto_connect" if t.bt_autoconn <= 1 => Some(t.bt_autoconn == 1),
            "visible" if t.bt_visibility <= 1 => Some(t.bt_visibility == 1),
            "answer" if matches!(t.bt_autoanswer, 1 | 2) => Some(t.bt_autoanswer == 2),
            "bt_audio" if matches!(t.bt_audio_en, 1 | 2) => Some(t.bt_audio_en == 2),
            _ => None,
        }
    }

    pub(super) fn bt_blocked(&self, id: &str) -> Option<&'static str> {
        match &self.telemetry {
            Some(t) if busy(t) => Some("Phone busy"),
            Some(t) if id == "bt_purge" && t.bt_generation != 0 => None,
            Some(_) if self.bt_switch(id).is_some() => None,
            _ => Some("Awaiting status"),
        }
    }

    pub(super) fn confirm_forget(&mut self, slot: Option<u8>) {
        let Some(t) = &self.telemetry else { return };
        if busy(t) || t.bt_generation == 0 || slot.is_some_and(|s| !registered(t, s)) {
            return;
        }
        // Slots can be reassigned while the confirmation is visible. Bind
        // consent to the displayed list, not just its count or a slot index.
        self.menu.forget_names = Some(Box::new(t.bt_names));
        self.menu.forget_generation = t.bt_generation;
        self.menu.push(View::ForgetPhone(slot));
    }

    fn can_forget(&self, slot: Option<u8>) -> bool {
        self.menu.current() == Some(View::ForgetPhone(slot))
            && self.telemetry.as_ref().is_some_and(|t| {
                !busy(t)
                    && t.bt_generation != 0
                    && self.menu.forget_generation == t.bt_generation
                    && self.menu.forget_names.as_deref() == Some(&t.bt_names)
            })
    }

    // Recheck the action at dispatch. Keep the displayed switch and settings
    // mirror on the last confirmed value if a busy controller rejects a request.
    pub(crate) fn native_bt_request(&mut self, act: Act) -> Option<(u32, i32)> {
        let t = self.telemetry.as_ref()?;
        if !self.factory_home || busy(t) {
            return None;
        }
        let (op, arg) = match act {
            Act::Menu(Command::Tap(id)) => {
                let op = match id {
                    "visible" => AVH_ACT_BT_VISIBILITY,
                    "auto_connect" => AVH_ACT_BT_AUTOCONN,
                    "answer" => AVH_ACT_BT_AUTOANSWER,
                    _ => return None,
                };
                if id == "visible"
                    && self.menu.current() == Some(View::PairPhone)
                    && t.bt_paired_count >= 5
                {
                    return None;
                }
                (op, i32::from(!self.bt_switch(id)?))
            }
            Act::BtSelectDevice(slot) | Act::BtConnect(slot) | Act::BtDisconnect(slot)
                if t.bt_generation != 0
                    && registered(t, slot)
                    && self.menu.current() == Some(View::Leaf("paired")) =>
            {
                let audio_active = t.bt_connected != 0 && t.bt_active_slot == slot;
                let hfp_active = t.bt_hfp_state != 0 && t.bt_hfp_slot == slot;
                let active = audio_active || hfp_active;
                let op = match act {
                    Act::BtSelectDevice(_) => AVH_ACT_BT_SELECT_DEV,
                    Act::BtConnect(_) if !(audio_active && hfp_active) => AVH_ACT_BT_CONNECT,
                    Act::BtDisconnect(_) if active => AVH_ACT_BT_DISCONNECT,
                    _ => return None,
                };
                (op, i32::from(slot))
            }
            Act::BtDelete(slot) if self.can_forget(Some(slot)) => {
                self.menu_action(Command::Back, 0);
                (AVH_ACT_BT_DELETE, i32::from(slot))
            }
            Act::BtClearMem if self.can_forget(None) => {
                self.menu_action(Command::Back, 0);
                (AVH_ACT_BT_CLEAR_MEM, 0)
            }
            _ => return None,
        };
        Some((op, arg))
    }
}

impl Frame {
    /// Draw into an empty frame. No rail or player hit targets survive a call.
    pub(crate) fn hfp_screen(&mut self, tel: &NativeTelemetry, pending: bool) {
        use crate::icons::Icon;
        let t = self.p.t;
        let token = tel.bt_call_token;
        let ringing = tel.bt_hfp_state == 2;
        // This is the paired hands-free device, never the caller's identity.
        let name = hands_free_name(tel);
        let line = if name.is_empty() {
            "Bluetooth hands-free".into()
        } else {
            format!("Bluetooth  ·  {name}")
        };
        if ringing {
            self.p.dot(420, 131, 64., t.rail);
        }
        self.p.dot(420, 131, 51., t.shade);
        self.p
            .icon(Icon::Symbol('\u{e0cd}'), 420, 131, 54, t.on_shade);
        self.p.label(
            Area(64, 201, 712, 60),
            if ringing {
                "Incoming call"
            } else {
                "Phone call"
            },
            38,
            t.text,
        );
        self.p
            .text(Area(64, 261, 712, 38), &line, 21, t.hint, false, true);
        if pending {
            self.p
                .label(Area(64, 320, 712, 88), "Waiting for phone…", 23, t.hint);
            return;
        }
        let end = if ringing { 176 } else { 420 };
        let r = Area(end - 116, 320, 232, 88);
        self.p.block(r, 44, 0xb3261e);
        self.p
            .icon(Icon::Symbol('\u{e14c}'), end - 70, r.cy(), 32, 0xffffff);
        self.p.label(
            Area(r.0 + 62, r.1, 148, r.3),
            if ringing { "Decline" } else { "Hang up" },
            25,
            0xffffff,
        );
        self.add(r, Act::BtHangUp(token));
        if ringing {
            // Keep Answer disjoint from Hang up even across a rapid second tap.
            let r = Area(548, 320, 232, 88);
            self.p.block(r, 44, 0x146c43);
            self.p
                .icon(Icon::Symbol('\u{e0b0}'), 594, r.cy(), 32, 0xffffff);
            self.p
                .label(Area(r.0 + 62, r.1, 148, r.3), "Answer", 25, 0xffffff);
            self.add(r, Act::BtAnswer(token));
        }
    }

    /// Numeric comparison. Nothing else on the screen can be touched.
    pub(crate) fn pair_screen(&mut self, ticket: u32, phase: PairPhase, code: u32, pending: bool) {
        use crate::icons::Icon;
        let t = self.p.t;
        self.p.dot(420, 92, 44., t.shade);
        self.p
            .icon(Icon::Symbol('\u{e1a7}'), 420, 92, 46, t.on_shade);
        let numeric = code <= 999_999;
        let (title, line) = match phase {
            PairPhase::Confirm if numeric => (
                "Pair this phone?",
                "Only pair if your phone shows the same code.",
            ),
            PairPhase::Confirm => (
                "Pair this phone?",
                "Only pair if you started this on your phone.",
            ),
            PairPhase::Working => ("Pairing\u{2026}", "Keep your phone nearby."),
            PairPhase::Done => ("Phone paired", "It is now in Saved phones."),
            PairPhase::Failed => ("Couldn\u{2019}t pair", "Start again from your phone."),
        };
        let confirm = phase == PairPhase::Confirm;
        let y = if confirm { 148 } else { 190 };
        self.p.label(Area(64, y, 712, 48), title, 34, t.text);
        let code_row = confirm && numeric;
        if code_row {
            let code = format!("{:03} {:03}", code / 1000, code % 1000);
            self.p.label(Area(64, 198, 712, 76), &code, 60, t.text);
        }
        let y = if code_row { 276 } else { y + 54 };
        self.p
            .text(Area(64, y, 712, 36), line, 21, t.hint, false, true);
        if !confirm {
            return;
        }
        if pending {
            self.p.label(
                Area(64, 336, 712, 108),
                "Sending answer\u{2026}",
                23,
                t.hint,
            );
            return;
        }
        for (x, icon, label, color, accept) in [
            (
                60,
                Icon::Symbol('\u{e14c}'),
                "Don\u{2019}t pair",
                0xb3261e,
                false,
            ),
            (472, Icon::Check, "Pair", 0x146c43, true),
        ] {
            let r = Area(x, 336, 308, 108);
            self.p.block(r, 54, color);
            self.p.icon(icon, x + 64, r.cy(), 38, 0xffffff);
            self.p
                .label(Area(x + 88, r.1, 196, r.3), label, 29, 0xffffff);
            self.add(r, Act::BtPair(ticket, accept));
        }
    }

    pub(super) fn forget_phone(&mut self, m: &Panel, slot: Option<u8>) {
        self.header("Bluetooth memory", true, true);
        let t = self.p.t;
        let available = m.can_forget(slot);
        let (title, detail, label, act) = if let Some(s) = slot {
            let name = m
                .telemetry
                .as_ref()
                .filter(|_| available)
                .map_or("", |tel| tel.bt_name_str(usize::from(s.saturating_sub(1))));
            (
                "Delete this saved phone?",
                format!("Slot {s} · {name}"),
                "Delete",
                Act::BtDelete(s),
            )
        } else {
            (
                "Clear Bluetooth memory?",
                "Removes all saved phones and resets the Bluetooth PIN.".into(),
                "Clear all",
                Act::BtClearMem,
            )
        };
        self.p.label(Area(120, 152, 692, 48), title, 25, t.text);
        self.p.text(
            Area(120, 210, 692, 46),
            if available {
                &detail
            } else {
                "Bluetooth status changed. Go back and check the saved phones."
            },
            17,
            t.hint,
            false,
            true,
        );
        self.text_action(
            Area(270, 286, 180, 62),
            "Cancel",
            Act::Menu(Command::Back),
            false,
        );
        if available {
            self.text_action(Area(478, 286, 180, 62), label, act, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::Page;
    use avh_state::catalog::item;

    fn phone_panel(view: View) -> Panel {
        let mut t = NativeTelemetry {
            bt_paired_count: 2,
            bt_generation: 1,
            bt_hfp_state: 1,
            bt_hfp_slot: 3,
            bt_visibility: 0,
            bt_autoconn: 1,
            bt_autoanswer: 1,
            bt_audio_en: 2,
            ..Default::default()
        };
        t.bt_names[0][..5].copy_from_slice(b"Pixel");
        t.bt_names[2][..6].copy_from_slice(b"iPhone");
        t.bt_connected = 1;
        t.bt_active_slot = 3;
        t.bt_device[..6].copy_from_slice(b"iPhone");
        let mut p = Panel {
            factory_home: true,
            page: Page::Settings,
            telemetry: Some(t),
            ..Default::default()
        };
        p.menu_action(Command::Open(view), 0);
        p
    }

    fn reachable(f: &Frame, act: Act) {
        let (x, y) = f.center(act).unwrap_or_else(|| panic!("missing {act:?}"));
        assert_eq!(f.pick(x, y), Some(act));
    }

    #[test]
    fn pairing_and_phone_entry_points_use_live_receiver_identity() {
        let mut p = phone_panel(View::Leaf("bluetooth"));
        let phone = Command::Open(View::HandsFree);
        let pair = Command::Open(View::PairPhone);
        reachable(&p.render(), Act::Menu(phone));
        assert_eq!(p.menu_readout(item("bt_name").unwrap(), 0), "AVH-Z5190BT");
        assert!(p
            .menu_readout(item("paired").unwrap(), 0)
            .contains("iPhone"));
        for view in [View::HandsFree, View::Leaf("calls"), View::Leaf("pairing")] {
            p.menu_action(Command::Open(view), 0);
            let f = p.render();
            reachable(&f, Act::Menu(pair));
            assert!(f.center(Act::Pioneer).is_none());
            assert!(f.center(Act::Menu(Command::Tap("private_call"))).is_none());
        }
        p.menu_action(pair, 0);
        let visible = Act::Menu(Command::Tap("visible"));
        reachable(&p.render(), visible);
        p.telemetry.as_mut().unwrap().bt_paired_count = 5;
        assert!(p.render().center(visible).is_none());
        assert_eq!(p.native_bt_request(visible), None);
        reachable(&p.render(), Act::Menu(Command::Open(View::Leaf("paired"))));
    }

    #[test]
    fn hands_free_and_music_can_use_different_devices() {
        let mut p = phone_panel(View::Leaf("paired"));
        let t = p.telemetry.as_mut().unwrap();
        t.bt_hfp_slot = 1;
        assert_eq!(hands_free_name(t), "Pixel");
        assert_eq!(active_name(t), "iPhone");
        t.bt_connected = 0;
        assert_eq!(active_name(t), "Pixel");
        t.bt_hfp_slot = 0;
        assert_eq!(active_name(t), "");
        t.bt_hfp_slot = 3;
        t.bt_hfp_state = 0;
        assert_eq!(active_name(t), "");
        t.bt_audio_en = 0;
        assert!(p
            .menu_readout(item("diag_bt").unwrap(), 0)
            .ends_with("Audio --"));
    }

    #[test]
    fn reset_preserves_receiver_bluetooth_settings() {
        let mut p = phone_panel(View::Leaf("input"));
        p.settings.set("bt_audio", 0);
        p.settings.set("visible", 1);
        p.menu_action(Command::Confirm("reset_all"), 0);
        assert_eq!(p.settings.value("bt_audio"), 0);
        assert_eq!(p.settings.value("visible"), 1);
    }

    #[test]
    fn toggles_follow_readback_even_if_a_request_is_rejected() {
        for (view, id, op, target) in [
            (
                View::Leaf("bluetooth"),
                "auto_connect",
                AVH_ACT_BT_AUTOCONN,
                0,
            ),
            (View::Leaf("pairing"), "visible", AVH_ACT_BT_VISIBILITY, 1),
            (View::Leaf("calls"), "answer", AVH_ACT_BT_AUTOANSWER, 1),
            (View::HandsFree, "answer", AVH_ACT_BT_AUTOANSWER, 1),
        ] {
            let mut p = phone_panel(view);
            p.settings.set(id, target);
            let tap = Act::Menu(Command::Tap(id));
            let f = p.render();
            reachable(&f, tap);
            let area = f.hits.iter().find(|(_, a)| *a == tap).unwrap().0;
            assert_eq!(f.switch_in(area).unwrap().2, target == 0);
            for _ in 0..2 {
                assert_eq!(p.native_bt_request(tap), Some((op, i32::from(target))));
            }
            let t = p.telemetry.as_mut().unwrap();
            t.bt_visibility = 1;
            t.bt_autoconn = 0;
            t.bt_autoanswer = 2;
            assert_eq!(p.native_bt_request(tap), Some((op, i32::from(1 - target))));
            for unknown in [Some(NativeTelemetry::default()), None] {
                p.telemetry = unknown;
                assert!(p.render().center(tap).is_none());
                assert_eq!(p.native_bt_request(tap), None);
            }
        }
    }

    #[test]
    fn call_and_projection_priority_reject_stale_device_actions() {
        let mut p = phone_panel(View::Leaf("paired"));
        let f = p.render();
        let delete = Act::Menu(Command::Open(View::ForgetPhone(Some(1))));
        for act in [
            Act::BtSelectDevice(3),
            Act::BtConnect(1),
            Act::BtDisconnect(3),
            delete,
        ] {
            reachable(&f, act);
        }
        // Any point left of Delete connects an idle phone.
        for x in [120, 300, 500, 680] {
            assert_eq!(f.pick(x, 120), Some(Act::BtConnect(1)));
        }
        for act in [
            Act::BtConnect(0),
            Act::BtSelectDevice(2),
            Act::BtDisconnect(1),
            Act::BtConnect(3),
            Act::BtSelectDevice(6),
        ] {
            assert_eq!(p.native_bt_request(act), None);
        }
        for (hfp, source, projection) in
            [(2, 22, 0), (7, 0, 0), (0, 7, 0), (1, 22, AVH_PROJ_AA_CALL)]
        {
            let t = p.telemetry.as_mut().unwrap();
            t.bt_hfp_state = hfp;
            t.front_source = source;
            t.proj_audio_focus = projection;
            let f = p.render();
            for act in [
                Act::BtSelectDevice(1),
                Act::BtConnect(1),
                Act::BtDisconnect(3),
                delete,
                Act::Menu(Command::Tap("answer")),
                Act::Menu(Command::Tap("visible")),
            ] {
                assert!(f.center(act).is_none());
                assert_eq!(p.native_bt_request(act), None);
            }
            p.menu_action(Command::Open(View::ForgetPhone(Some(1))), 0);
            assert_eq!(p.menu.current(), Some(View::Leaf("paired")));
        }
        p.menu_action(Command::Open(View::Leaf("input")), 0);
        for status in [p.telemetry, Some(NativeTelemetry::default()), None] {
            p.telemetry = status;
            let before = p.settings.value("bt_audio");
            assert!(p
                .render()
                .center(Act::Menu(Command::Tap("bt_audio")))
                .is_none());
            p.menu_action(Command::Tap("bt_audio"), 0);
            assert_eq!(p.settings.value("bt_audio"), before);
        }
    }

    #[test]
    fn delete_and_clear_require_distinct_current_confirmations() {
        for (leaf, prompt, act, request) in [
            (
                "paired",
                Command::Open(View::ForgetPhone(Some(1))),
                Act::BtDelete(1),
                (AVH_ACT_BT_DELETE, 1),
            ),
            (
                "bt_clear",
                Command::Tap("bt_purge"),
                Act::BtClearMem,
                (AVH_ACT_BT_CLEAR_MEM, 0),
            ),
        ] {
            let mut p = phone_panel(View::Leaf(leaf));
            reachable(&p.render(), Act::Menu(prompt));
            assert_eq!(p.native_bt_request(act), None);
            p.menu_action(prompt, 0);
            reachable(&p.render(), act);
            assert_eq!(p.native_bt_request(Act::BtDelete(3)), None);
            // Same display names, different underlying registrations.
            p.telemetry.as_mut().unwrap().bt_generation = 2;
            assert_eq!(p.native_bt_request(act), None);
            assert!(p.render().center(act).is_none());
            p.menu_action(Command::Back, 0);
            assert_eq!(p.native_bt_request(act), None);
            p.menu_action(prompt, 0);
            p.telemetry.as_mut().unwrap().bt_names[0][..5].copy_from_slice(b"Nokia");
            assert!(p.render().center(act).is_none());
            assert_eq!(p.native_bt_request(act), None);
            p.menu_action(Command::Back, 0);
            p.menu_action(prompt, 0);
            assert_eq!(p.native_bt_request(act), Some(request));
            assert_eq!(p.menu.current(), Some(View::Leaf(leaf)));
            assert_eq!(p.native_bt_request(act), None);
        }
    }

    #[test]
    fn partial_bt_connection_exposes_missing_profile_action() {
        // Slot 3 has Phone (HFP) connected but Audio disconnected -> exposes + Audio (BtSelectDevice) and Disconnect.
        let mut p = phone_panel(View::Leaf("paired"));
        p.telemetry.as_mut().unwrap().bt_connected = 0;
        let f = p.render();
        reachable(&f, Act::BtSelectDevice(3));
        reachable(&f, Act::BtDisconnect(3));
        assert_eq!(
            p.native_bt_request(Act::BtSelectDevice(3)),
            Some((AVH_ACT_BT_SELECT_DEV, 3))
        );
        // Slot 3 has Audio connected but Phone disconnected -> exposes + Phone (BtConnect) and Disconnect.
        let t = p.telemetry.as_mut().unwrap();
        t.bt_connected = 1;
        t.bt_hfp_state = 0;
        let f = p.render();
        reachable(&f, Act::BtConnect(3));
        reachable(&f, Act::BtDisconnect(3));
        assert_eq!(
            p.native_bt_request(Act::BtConnect(3)),
            Some((AVH_ACT_BT_CONNECT, 3))
        );
    }
}
