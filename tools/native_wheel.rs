//! Exercise Window 65 entry, its mapping callback and the same setter via
//! Material touch. No calibration, store or other physical I/O takes place.
use super::*;
use crate::{decode_arm_bl, read_u32};

const KEYS: u32 = 0xa008_6290;
const MAP: u32 = KEYS + 40;
const BACKUP: u32 = PROFILE + 3659;
const ROWS: u32 = 0xa008_5d8c;
const EVENTS: [Event; 2] = [(STORE, 10, 0), (AA_EVENT, 193, 0)];

fn init(d: &Cpu) {
    d.write(0xa05b_bca0, &[4, 2]);
    d.put(0xa040_375c, PROFILE);
    d.write(CFG + 81, &[2, 1]);
    d.write(
        KEYS,
        &(0x61u8..=0x74).chain(0x81..=0x94).collect::<Vec<_>>(),
    );
    d.write(MAP, &[4; 40]);
    d.write(BACKUP, &[4; 40]);
}

fn original(image: &[u8], state: u32) {
    let b = board(image, state);
    let d = &b.d;
    init(d);
    // Mode 4, direct connection, previously learned input. Populate only the
    // fields read from each Window 65 row when selecting an existing function.
    d.write(0xa051_58f4, &[0]);
    d.write(0xa051_5900, &[4]);
    d.write(0xa051_7f00, &[2]);
    let functions = [
        1, 0x3e, 4, 3, 0x3c, 8, 9, 6, 7, 0x13, 0x58, 0x15, 0x16, 0x14,
    ];
    let got = RefCell::new(Vec::new());
    intercept(d, &[STORE, AA_EVENT], &got, &|| {
        let mut expected = [4u8; 40];
        for (i, &code) in functions.iter().enumerate() {
            let widget = (110u16 - i as u16 * 6).to_le_bytes();
            d.write(ROWS + 28 * i as u32 + 6, &widget);
            d.write(ROWS + 28 * i as u32 + 16, &[code]);
            d.write(ROWS + 424, &widget);
            let slot = [0, 19, 20, 39][i % 4];
            let key = d.bytes(KEYS + slot, 1)[0] as u16;
            d.write(ROWS + 428, &key.to_le_bytes());
            // Stop at the first window-only instruction after the setter.
            d.run(0x2044_b330 - B, 0x2044_b400 - B, &[ROWS, u32::from(key)]);
            expected[slot as usize] = code;
            assert_eq!(got.take(), EVENTS, "original function {code}");
            assert_eq!(d.bytes(MAP, 40), expected);
            assert_eq!(d.bytes(BACKUP, 40), expected);
        }
    });
}

pub(crate) fn verify(image: &[u8], state: u32, avh: u32) {
    original(image, state);
    // In-Material Wheel setup: switch connection from unconfigured to Direct 1
    // with a 2-second parked hold (preserving saved button banks), then capture
    // a raw unassigned button (0x00 and 0xff) via avh_wheel_stage and assign it
    // to Volume up without ever opening Pioneer Window 65.
    let setup = board(image, state);
    init(&setup.d);
    let mut empty_map = [4u8; 40];
    empty_map[4] = 0;
    empty_map[5] = 0xff;
    setup.d.write(MAP, &empty_map);
    setup.d.write(BACKUP, &empty_map);
    setup.d.write(CFG + 81, &[0, 0]);
    setup.d.write(0xa051_7f00, &[0]); // stock_wheel_stage() == 0
    let wheel_stage_off = decode_arm_bl(B + 0x362160, read_u32(image, 0x362160)) - B;
    let events = RefCell::new(Vec::new());
    intercept(&setup.d, &[STORE, AA_EVENT, WIN_OPEN], &events, &|| {
        let flush = || {
            if setup.s(DIRTY) != 0 {
                setup.present(0, true);
            }
        };
        // Use the Settings top-bar Steering wheel shortcut, then Wheel setup.
        for (ms, x, y) in [(3200, 44, 423), (3400, 478, 39), (3600, 449, 444)] {
            flush();
            setup.tap(ms, x, y);
        }
        assert_eq!(setup.s(DETAIL), 54);
        flush();
        // Wait for telemetry to report wheel_config (0x8000) on Wheel setup.
        let t0 = setup.sample_payload(avh, 108, crate::TELEMETRY_BYTES, 4_200);
        assert_eq!(u16::from_le_bytes([t0[508], t0[509]]), 0x8000);
        flush();
        // Tap "Direct 1" (target 2) to enter confirmation.
        setup.tap(4_400, 462, 168);
        flush();
        // Short hold (1999 ms) must not change connection.
        setup.touch(4_600, 0, 595, 379);
        flush();
        setup.touch(6_599, 1, 595, 379);
        assert_eq!(setup.d.bytes(CFG + 81, 2), [0, 0]);
        flush();
        // Releasing parking brake during the hold must cancel it.
        setup.touch(6_800, 0, 595, 379);
        flush();
        setup.d.write(BRAKE, &[0]);
        setup.tick(7_000);
        flush();
        setup.d.write(BRAKE, &[1]);
        setup.touch(8_900, 1, 595, 379);
        assert_eq!(setup.d.bytes(CFG + 81, 2), [0, 0]);
        // Re-sync telemetry with brake applied and re-open Direct 1 confirm.
        setup.sample_payload(avh, 108, crate::TELEMETRY_BYTES, 9_200);
        flush();
        setup.tap(9_400, 462, 168);
        flush();
        // Full 2-second parked hold applies Direct 1 (mode=2, family=1) and keeps banks.
        setup.touch(9_600, 0, 595, 379);
        flush();
        setup.tick(10_800);
        flush();
        assert_eq!(setup.d.bytes(CFG + 81, 2), [0, 0]);
        setup.touch(11_600, 1, 595, 379);
        assert_eq!(setup.d.bytes(CFG + 81, 2), [2, 1]);
        assert_eq!(setup.d.bytes(MAP, 40), empty_map);
        assert_eq!(setup.d.bytes(BACKUP, 40), empty_map);
        assert!(
            events.take().iter().all(|e| e.0 != WIN_OPEN),
            "in-Material wheel setup must not open Pioneer Window 65"
        );
        // Telemetry reflects Direct 1 (0x8102, mode 2) and returns to Wheel setup.
        let t1 = setup.sample_payload(avh, 108, crate::TELEMETRY_BYTES, 12_000);
        assert_eq!(u16::from_le_bytes([t1[508], t1[509]]), 0x8102);
        assert_eq!(t1[455], 2);
        flush();

        // Capture unassigned buttons (slot 4 = 0x00 -> key 0x65, slot 5 = 0xff -> key 0x66)
        // via avh_wheel_stage and assign each to Volume up (4).
        let mut ms = 12_400u32;
        let mut expected = empty_map;
        for (slot, raw_id) in [(4usize, 0x65u32), (5usize, 0x66u32)] {
            setup.d.put(0xa051_95fc, 1);
            setup.d.put(0xa051_9600, (0x0104 << 16) | raw_id);
            assert_eq!(setup.d.run(wheel_stage_off, 0, &[]), 0);
            let tel = setup.sample_payload(avh, 108, crate::TELEMETRY_BYTES, ms);
            let captured = u16::from_le_bytes([tel[510], tel[511]]);
            assert_eq!(captured, (slot + 1) as u16);
            flush();
            // Tap quick "Volume up" tile on Wheel setup, then hold 2 seconds to assign.
            setup.tap(ms + 200, 462, 404);
            assert_eq!(setup.s(DETAIL), 62);
            flush();
            setup.touch(ms + 400, 0, 600, 380);
            flush();
            setup.touch(ms + 2_400, 1, 600, 380);
            assert_eq!(events.take(), EVENTS, "assign captured slot {slot}");
            expected[slot] = 4;
            assert_eq!(setup.d.bytes(MAP, 40), expected);
            assert_eq!(setup.d.bytes(BACKUP, 40), expected);
            // Poll telemetry so WheelKey returns to WheelSetup(0) for the next button.
            setup.sample_payload(avh, 108, crate::TELEMETRY_BYTES, ms + 2_800);
            flush();
            ms += 3_200;
        }
    });
    let b = board(image, state);
    let d = &b.d;
    init(d);
    let calls = RefCell::new(Vec::new());
    intercept(d, &[STORE, AA_EVENT, WIN_OPEN], &calls, &|| {
        let sample = |ms| {
            if b.s(DIRTY) != 0 {
                b.present(0, true);
            }
            b.sample_payload(avh, 108, crate::TELEMETRY_BYTES, ms)
        };
        for (n, (addr, bad, good, mode)) in [
            (CFG + 81, 1, 2, 1),
            (CFG + 82, 0, 1, 0),
            (KEYS + 39, 0, 0x94, 0),
            (BACKUP + 19, 0, 4, 0),
            (0xa05b_bca0, 5, 4, 0),
        ]
        .into_iter()
        .enumerate()
        {
            d.write(addr, &[bad]);
            let t = sample(3_100 + 1_100 * n as u32);
            assert_eq!(t[455], mode);
            assert_eq!(&t[456..496], &[0; 40]);
            d.write(addr, &[good]);
        }
        let t = sample(9_200);
        assert_eq!(t[455], 2);
        assert_eq!(&t[456..496], &[4; 40]);
        let press = |ms, x, y, detail| {
            if b.s(DIRTY) != 0 {
                b.present(0, true);
            }
            b.tap(ms, x, y);
            assert_eq!((b.s(PAGE), b.s(DETAIL)), (4, detail), "at {x},{y}");
        };
        press(9_600, 44, 423, 0);
        press(9_800, 284, 424, 0);
        press(10_000, 461, 126, 54);
        press(10_200, 675, 445, 62);
        press(10_400, 165, 113, 62);
        press(10_600, 451, 115, 62); // Volume up to Mute
        b.present(0, true);
        b.touch(11_000, 0, 600, 380);
        b.touch(12_999, 1, 600, 380);
        assert!(calls.take().is_empty());
        // Restore permission *before* release. Neither a transient change nor
        // an unrelated key changing in one mirror may authorize the old hold.
        let mut ms = 13_300;
        for (addr, bad, good) in [
            (BRAKE, 0, 1),
            (CFG + 82, 2, 1),
            (MAP, 9, 4),
            (BACKUP + 38, 7, 4),
            (KEYS + 20, 0, 0x81),
        ] {
            if b.s(DIRTY) != 0 {
                b.present(0, true);
            }
            b.touch(ms, 0, 600, 380);
            d.write(addr, &[bad]);
            b.tick(ms + 400);
            d.write(addr, &[good]);
            b.touch(ms + 2_100, 1, 600, 380);
            assert!(calls.take().is_empty(), "interruption at {addr:x}");
            assert_eq!(d.bytes(MAP, 40), [4; 40]);
            assert_eq!(d.bytes(BACKUP, 40), [4; 40]);
            ms += 2_400;
        }
        if b.s(DIRTY) != 0 {
            b.present(0, true);
        }
        b.touch(ms, 0, 600, 380);
        b.tick(ms + 1_500);
        assert!(calls.take().is_empty());
        b.touch(ms + 2_000, 1, 600, 380);
        assert_eq!(calls.take(), EVENTS, "Material hold to assign");
        let mut expected = [4u8; 40];
        expected[0] = 0x3e;
        assert_eq!(d.bytes(MAP, 40), expected);
        assert_eq!(d.bytes(BACKUP, 40), expected);
        assert_eq!(&sample(ms + 3_200)[456..496], &expected);
        assert!(calls.take().is_empty());
    });
}
