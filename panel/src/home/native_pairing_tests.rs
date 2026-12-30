use super::{material_native_action_take, push_telemetry};
use crate::{
    bridge::{NativeTelemetry, AVH_ACT_BT_PIN_SET},
    home::{
        abi::{APP, TEST_APP_LOCK},
        tests::{assert_compact_frame_clean, native_opened},
        Home, Input, STALE,
    },
    menu::{Command, View},
    ui::{Act, Page},
};

fn parked() -> NativeTelemetry {
    NativeTelemetry {
        bt_pin_ready: 1,
        parking_brake: 2,
        top_window: 43,
        cam_mode: 0,
        front_source: 1,
        bt_visibility: 1,
        ..Default::default()
    }
}

fn pairing() -> Home {
    let mut m = native_opened();
    let f = m.focus;
    m.apply(Act::Show(Page::Settings), 0, 0);
    m.apply(Act::Menu(Command::Open(View::PairPhone)), 0, 0);
    push_telemetry(&mut m, f, parked()).unwrap();
    m
}

fn tap(m: &mut Home, act: Act, ms: u32) {
    let frame = m.frame.as_ref().unwrap();
    assert_compact_frame_clean(frame, "Bluetooth PIN");
    let (x, y) = frame.center(act).expect("missing PIN control");
    assert_eq!(frame.pick(x, y), Some(act));
    let f = m.focus;
    m.input(f, Input::Down(x as u16, y as u16), ms).unwrap();
    m.input(f, Input::Up(x as u16, y as u16), ms + 15).unwrap();
}

const EDIT: Act = Act::Menu(Command::Open(View::BluetoothPin));

#[test]
fn pin_is_masked_bound_to_focus_and_transferred_once_outside_the_queue() {
    let mut m = pairing();
    let f = m.focus;
    let before = m.snapshot().unwrap();
    tap(&mut m, EDIT, 20);
    assert_eq!(m.panel.menu.current(), Some(View::BluetoothPin));
    assert!(m.frame.as_ref().unwrap().center(Act::BtPinNext).is_none());
    tap(&mut m, Act::BtPinDigit(3), 80);
    let painted = m.frame.as_ref().unwrap().p.pixels.data().to_vec();
    tap(&mut m, Act::BtPinErase, 140);
    tap(&mut m, Act::BtPinDigit(0), 200);
    assert!(painted == m.frame.as_ref().unwrap().p.pixels.data());
    for i in 1..8 {
        tap(&mut m, Act::BtPinDigit(i), 200 + u32::from(i) * 60);
    }
    assert!(m
        .frame
        .as_ref()
        .unwrap()
        .center(Act::BtPinDigit(7))
        .is_none());
    tap(&mut m, Act::BtPinNext, 700);
    assert!(m.frame.as_ref().unwrap().center(Act::BtPinSet).is_none());
    for i in 0..8 {
        tap(&mut m, Act::BtPinDigit(i), 760 + u32::from(i) * 60);
    }
    assert!(!m.panel.take_bt_pin(|_| panic!("missing consent")));
    tap(&mut m, Act::BtPinSet, 1300);
    assert!(m.native_actions.is_empty());
    assert!(!m.panel.clone().take_bt_pin(|_| panic!("cloned secret")));
    assert!(m.snapshot().unwrap() == before);
    assert!(m.panel.debug_log.is_empty());

    let _serial = TEST_APP_LOCK.lock().unwrap();
    struct Clear;
    impl Drop for Clear {
        fn drop(&mut self) {
            *APP.lock() = None;
        }
    }
    let _clear = Clear;
    *APP.lock() = Some(alloc::boxed::Box::new(m));
    let (mut op, mut a, mut b) = (0, 0, 0);
    // SAFETY: distinct writable, aligned ABI outputs, serialized global fixture.
    unsafe {
        assert_eq!(
            material_native_action_take(0, &mut op, &mut a, &mut b),
            STALE
        );
        assert_eq!(material_native_action_take(f, &mut op, &mut a, &mut b), 1);
        assert_eq!(op, AVH_ACT_BT_PIN_SET);
        assert!(a.to_le_bytes() == *b"0123" && b.to_le_bytes() == *b"4567");
        assert_eq!(material_native_action_take(f, &mut op, &mut a, &mut b), 0);
    }
    assert!(op == 0 && a == 0 && b == 0);
}

#[test]
fn pin_confirmation_rejects_mismatch_back_priority_and_pairing_changes() {
    let mut m = pairing();
    let f = m.focus;
    let digit = Act::BtPinDigit(7);
    for act in [
        EDIT,
        digit,
        Act::BtPinNext,
        Act::BtPinDigit(0),
        Act::BtPinSet,
    ] {
        m.apply(act, 0, 0);
    }
    assert!(!m.panel.take_bt_pin(|_| panic!("mismatch")));
    assert!(m.frame.as_ref().unwrap().center(Act::BtPinNext).is_none());
    m.apply(Act::Menu(Command::Back), 0, 0);
    for t in [
        NativeTelemetry {
            bt_pin_ready: 2,
            ..parked()
        },
        NativeTelemetry {
            bt_pin_ready: 0,
            ..parked()
        },
        NativeTelemetry {
            parking_brake: 1,
            ..parked()
        },
        NativeTelemetry {
            bt_hfp_state: 2,
            ..parked()
        },
        NativeTelemetry {
            front_source: 7,
            ..parked()
        },
        NativeTelemetry {
            top_window: 17,
            ..parked()
        },
        NativeTelemetry {
            cam_mode: 1,
            ..parked()
        },
        NativeTelemetry {
            aap_connected: 1,
            ..parked()
        },
        NativeTelemetry {
            carplay_raw: 1,
            ..parked()
        },
    ] {
        push_telemetry(&mut m, f, parked()).unwrap();
        for act in [EDIT, digit, Act::BtPinNext, digit, Act::BtPinSet] {
            m.apply(act, 0, 0);
        }
        assert_eq!(m.panel.menu.current(), Some(View::BluetoothPin));
        push_telemetry(&mut m, f, t).unwrap();
        assert_eq!(m.panel.menu.current(), Some(View::PairPhone));
        assert!(m.frame.as_ref().unwrap().center(EDIT).is_none());
        assert!(!m.panel.take_bt_pin(|_| panic!("priority change")));
        if t.bt_pin_ready == 2 {
            assert!(m
                .frame
                .as_ref()
                .unwrap()
                .center(Act::Menu(Command::Tap("visible")))
                .is_none());
        }
    }
    push_telemetry(&mut m, f, parked()).unwrap();
    for act in [EDIT, digit, Act::BtPinNext, digit, Act::BtPinSet] {
        m.apply(act, 0, 0);
    }
    m.release(f).unwrap();
    assert_eq!(m.panel.menu.current(), Some(View::PairPhone));
    assert!(!m.panel.take_bt_pin(|_| panic!("stale grant")));
}
