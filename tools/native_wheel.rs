//! Exercise the original Window 65 mapping callback and the same setter via
//! Material touch. No calibration, store or other physical I/O takes place.
use super::*;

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
        press(10_000, 644, 110, 54);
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
