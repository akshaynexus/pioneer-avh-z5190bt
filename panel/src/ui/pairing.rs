//! Editing the receiver's legacy pairing PIN is separate from numeric
//! comparison. Only the stock popup knows which request it is answering.
use super::{phone, Act, Area, Command, Frame, Page, Panel, View};

#[derive(Default, PartialEq)]
enum Stage {
    #[default]
    Enter,
    Repeat,
    Mismatch,
    Submitted(bool),
}

/// Private, transient input. No Debug, settings, String, or action queue.
/// Render previews clone the panel, so their copy must always start empty.
#[derive(Default)]
pub(super) struct PinEditor {
    stage: Stage,
    first: [u8; 8],
    input: [u8; 8],
    len: usize,
}

impl Clone for PinEditor {
    fn clone(&self) -> Self {
        Self::default()
    }
}

fn wipe(bytes: &mut [u8]) {
    for byte in bytes {
        // SAFETY: each byte is exclusively borrowed and valid for writes.
        unsafe { core::ptr::write_volatile(byte, 0) };
    }
}

impl PinEditor {
    fn clear(&mut self) {
        wipe(&mut self.first);
        wipe(&mut self.input);
        self.len = 0;
        self.stage = Stage::Enter;
    }
}

impl Drop for PinEditor {
    fn drop(&mut self) {
        self.clear();
    }
}

impl Panel {
    pub(crate) fn bt_pin_ready(&self) -> bool {
        self.factory_home
            && self.page == Page::Settings
            && self.telemetry.as_ref().is_some_and(|t| {
                t.bt_pin_ready == 1
                    && t.parking_brake == 2
                    && !phone::busy(t)
                    && (1..=34).contains(&t.front_source)
                    && t.top_window == 43
                    && t.cam_mode == 0
                    && t.proj_audio_focus == 0
                    && t.ext_mode == 0
                    && t.carplay_raw == 0
                    && t.aap_connected == 0
            })
    }

    pub(crate) fn cancel_bt_pin(&mut self) {
        if self.menu.current() == Some(View::BluetoothPin) {
            self.menu.pin_editor.clear();
            self.menu.stack.pop();
        }
    }

    pub(crate) fn edit_bt_pin(&mut self, act: Act) {
        if self.menu.current() != Some(View::BluetoothPin) || !self.bt_pin_ready() {
            self.cancel_bt_pin();
            return;
        }
        let pin = &mut self.menu.pin_editor;
        if matches!(pin.stage, Stage::Submitted(_)) {
            return;
        }
        match act {
            Act::BtPinDigit(d @ 0..=9) if pin.len < 8 => {
                if pin.stage == Stage::Mismatch {
                    pin.stage = Stage::Enter;
                }
                pin.input[pin.len] = b'0' + d;
                pin.len += 1;
            }
            Act::BtPinErase if pin.len != 0 => {
                pin.len -= 1;
                wipe(&mut pin.input[pin.len..]);
            }
            Act::BtPinNext if pin.len != 0 && pin.stage == Stage::Enter => {
                pin.first.copy_from_slice(&pin.input);
                wipe(&mut pin.input);
                pin.len = 0;
                pin.stage = Stage::Repeat;
            }
            Act::BtPinSet if pin.len != 0 && pin.stage == Stage::Repeat => {
                if pin.first == pin.input {
                    wipe(&mut pin.first);
                    pin.len = 0;
                    pin.stage = Stage::Submitted(true);
                } else {
                    pin.clear();
                    pin.stage = Stage::Mismatch;
                }
            }
            _ => (),
        }
    }

    #[cfg(any(test, target_os = "none"))]
    pub(crate) fn take_bt_pin(&mut self, transfer: impl FnOnce(&[u8; 8])) -> bool {
        if self.menu.pin_editor.stage != Stage::Submitted(true) {
            return false;
        }
        if self.menu.current() != Some(View::BluetoothPin) || !self.bt_pin_ready() {
            self.menu.pin_editor.clear();
            return false;
        }
        let pin = &mut self.menu.pin_editor;
        transfer(&pin.input);
        pin.clear();
        pin.stage = Stage::Submitted(false);
        true
    }
}

impl Frame {
    pub(super) fn bluetooth_pin(&mut self, m: &Panel) {
        self.header("Bluetooth PIN", true, true);
        let t = self.p.t;
        let pin = &m.menu.pin_editor;
        if !m.bt_pin_ready() || matches!(pin.stage, Stage::Submitted(_)) {
            self.p.label(
                Area(114, 160, 692, 56),
                if !m.bt_pin_ready() {
                    "PIN editing unavailable"
                } else {
                    "PIN change unconfirmed"
                },
                24,
                t.text,
            );
            self.p.note(
                Area(114, 223, 692, 56),
                "Check the PIN next time a phone asks for it during pairing.",
                17,
            );
            self.text_action(
                Area(358, 304, 200, 68),
                "Back",
                Act::Menu(Command::Back),
                true,
            );
            return;
        }
        let repeat = pin.stage == Stage::Repeat;
        let labels = [
            "1",
            "2",
            "3",
            "4",
            "5",
            "6",
            "7",
            "8",
            "9",
            "Erase",
            "0",
            if repeat { "Set PIN" } else { "Next" },
        ];
        for (i, label) in labels.iter().enumerate() {
            let i = i as i32;
            let r = Area(120 + 112 * (i % 3), 84 + 92 * (i / 3), 104, 80);
            let (act, enabled) = match i {
                9 => (Act::BtPinErase, pin.len > 0),
                11 => (
                    if repeat {
                        Act::BtPinSet
                    } else {
                        Act::BtPinNext
                    },
                    pin.len > 0,
                ),
                _ => (
                    Act::BtPinDigit(if i == 10 { 0 } else { i as u8 + 1 }),
                    pin.len < 8,
                ),
            };
            let primary = enabled && i == 11;
            self.p.block(r, 22, if primary { t.key } else { t.rail });
            self.p.label(
                r,
                label,
                if i == 9 || i == 11 { 17 } else { 24 },
                if primary {
                    t.on_key
                } else if enabled {
                    t.key
                } else {
                    t.hint
                },
            );
            if enabled {
                self.add(r, act);
            }
        }
        self.p.label(
            Area(460, 112, 350, 52),
            if repeat {
                "Repeat the new PIN"
            } else {
                "New pairing PIN"
            },
            23,
            t.text,
        );
        for i in 0..8 {
            self.p.dot(
                512 + i * 35,
                205,
                9.,
                if (i as usize) < pin.len {
                    t.key
                } else {
                    t.rail
                },
            );
        }
        self.p.note(
            Area(460, 243, 350, 54),
            if pin.stage == Stage::Mismatch {
                "PINs didn’t match. Start again."
            } else if repeat {
                "Set PIN replaces the receiver’s PIN."
            } else {
                "Enter 1 to 8 digits."
            },
            16,
        );
        self.text_action(
            Area(534, 337, 200, 68),
            "Cancel",
            Act::Menu(Command::Back),
            true,
        );
    }
}
