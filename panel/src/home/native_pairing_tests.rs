use super::{material_native_action_take, material_native_dial_take, push_telemetry};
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
    assert_compact_frame_clean(frame, "Phone controls");
    let (x, y) = frame
        .center(act)
        .unwrap_or_else(|| panic!("missing {act:?}"));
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

const DIAL: Act = Act::Menu(Command::Open(View::Dial));

fn idle_hfp() -> NativeTelemetry {
    let mut t = NativeTelemetry {
        bt_hfp_state: 1,
        bt_hfp_slot: 2,
        bt_generation: 3,
        bt_call_token: 0x1_0302,
        ..parked()
    };
    t.bt_names[1][..5].copy_from_slice(b"Phone");
    t
}

fn dialer() -> Home {
    let mut m = native_opened();
    let f = m.focus;
    m.apply(Act::Show(Page::Settings), 0, 0);
    m.apply(Act::Menu(Command::Open(View::HandsFree)), 0, 0);
    push_telemetry(&mut m, f, idle_hfp()).unwrap();
    tap(&mut m, DIAL, 20);
    assert_eq!(m.status().detail, 31);
    assert_eq!(m.panel.menu.current(), Some(View::Dial));
    m
}

#[test]
fn dial_requires_review_and_transfers_exactly_one_number_outside_the_queue() {
    let mut m = dialer();
    let f = m.focus;
    let before = m.snapshot().unwrap();
    m.apply(Act::DialSend, 0, 0);
    assert_eq!(m.panel.take_dial(|_| panic!("no review")), 0);
    tap(&mut m, Act::DialDigit(7), 70);
    assert!(m.frame.as_ref().unwrap().center(Act::DialReview).is_none());
    tap(&mut m, Act::DialErase, 120);
    tap(&mut m, Act::DialDigit(1), 170);
    tap(&mut m, Act::DialClear, 220);
    for i in 0..32 {
        tap(&mut m, Act::DialDigit((i % 10) as u8), 300 + 50 * i);
    }
    let frame = m.frame.as_ref().unwrap();
    assert!(frame.center(Act::DialDigit(9)).is_none());
    let (x, y) = frame.center(Act::DialReview).unwrap();
    tap(&mut m, Act::DialReview, 2000);
    assert_ne!(m.frame.as_ref().unwrap().pick(x, y), Some(Act::DialSend));
    tap(&mut m, Act::DialEdit, 2080);
    assert_eq!(m.panel.take_dial(|_| panic!("no consent")), 0);
    tap(&mut m, Act::DialReview, 2160);
    tap(&mut m, Act::DialSend, 2240);
    assert_eq!(m.panel.clone().take_dial(|_| panic!("copy")), 0);
    assert!(m.native_actions.is_empty());
    assert!(m.panel.debug_log.is_empty());
    assert!(m.snapshot().unwrap() == before);
    assert!(m.frame.as_ref().unwrap().center(Act::DialSend).is_none());

    let _serial = TEST_APP_LOCK.lock().unwrap();
    struct Clear;
    impl Drop for Clear {
        fn drop(&mut self) {
            *APP.lock() = None;
        }
    }
    let _clear = Clear;
    *APP.lock() = Some(alloc::boxed::Box::new(m));
    let mut out = [0xff; 33];
    // SAFETY: serialized fixture with distinct writable 33-byte output.
    unsafe {
        assert_eq!(
            material_native_dial_take(f, out.as_mut_ptr(), 32),
            crate::home::INVALID
        );
        assert_eq!(material_native_dial_take(0, out.as_mut_ptr(), 33), STALE);
        assert!(out.iter().all(|&c| c == 0xff));
        assert_eq!(material_native_dial_take(f, out.as_mut_ptr(), 33), 0x1_0302);
        assert!(out[..32]
            .iter()
            .enumerate()
            .all(|(i, c)| *c == b'0' + (i % 10) as u8));
        assert_eq!(out[32], 0);
        assert_eq!(material_native_dial_take(f, out.as_mut_ptr(), 33), 0);
    }
}

#[test]
fn dial_confirmation_cancels_on_held_release_route_changes_and_loss_of_focus() {
    for i in 0..10 {
        let mut m = dialer();
        let f = m.focus;
        for act in [Act::DialDigit(1), Act::DialDigit(2), Act::DialReview] {
            m.apply(act, 0, 0);
        }
        let (x, y) = m.frame.as_ref().unwrap().center(Act::DialSend).unwrap();
        m.input(f, Input::Down(x as u16, y as u16), 300).unwrap();
        let mut t = idle_hfp();
        match i {
            0 => t.parking_brake = 1,
            1 => t.bt_generation += 1,
            2 => t.bt_call_token += 1 << 16,
            3 => t.bt_hfp_slot = 5,
            4 => t.bt_pin_ready = 2,
            5 => t.cam_mode = 1,
            6 => t.bt_hfp_state = 2,
            7 => t.bt_names = [[0; 24]; 5],
            8 => t.aap_connected = 1,
            _ => t.bt_call_token = 0,
        }
        push_telemetry(&mut m, f, t).unwrap();
        assert_eq!(
            m.input(f, Input::Up(x as u16, y as u16), 340),
            Err(crate::home::STATE)
        );
        assert_eq!(m.panel.menu.current(), Some(View::HandsFree));
        assert_eq!(m.panel.take_dial(|_| panic!("phone changed")), 0);
        assert!(m.native_actions.is_empty());
        push_telemetry(&mut m, f, idle_hfp()).unwrap();
        tap(&mut m, DIAL, 480);
        assert!(m.frame.as_ref().unwrap().center(Act::DialErase).is_none());
        for act in [
            Act::DialDigit(1),
            Act::DialDigit(2),
            Act::DialReview,
            Act::DialSend,
        ] {
            m.apply(act, 0, 0);
        }
        if i == 0 {
            m.release(f).unwrap();
        } else {
            push_telemetry(&mut m, f, t).unwrap();
        }
        assert_eq!(m.panel.take_dial(|_| panic!("stale submission")), 0);
    }
}
