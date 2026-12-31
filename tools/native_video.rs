//! Compare Material setting gestures with stock menu handlers on fresh
//! simulated drive state. Intercept the last packet send, never the getters.
use super::*;

const SETTINGS: u32 = 0xa054_ff40;
const DISC: u32 = STS_BASE0 + 0x1f6fc;
const VIDEO: u32 = STS_BASE0 + 0x1c551;

// Compare Window 34 with Material using real route, profile and setter
// routines. Replace widget drawing and outgoing notifications in VM RAM.
pub(crate) fn fit(image: &[u8], state: u32, avh: u32) {
    const NOTIFY: u32 = 0x2046_2fc4;
    let b = board(image, state);
    let d = &b.d;
    mix::init(d);
    d.write(0xa008_4e75, &[1]);
    d.write(STS_BASE0 + 393, &[1, 2, 0, 0]);
    d.write(DISC, &[7]);
    d.write(STS_BASE0 + 0x96, &[2]);
    d.write(CFG + 88, &[2, 0, 2]);
    d.write(0xa0d8_6c35, &[1]);
    let calls = RefCell::new(Vec::new());
    let events = [(PROFILE_EVENT, 0, 0), (NOTIFY, 0, 0)];
    intercept(
        d,
        &[STORE, AA_EVENT, PROFILE_EVENT, NOTIFY, WIN_OPEN],
        &calls,
        &|| {
            let present = || {
                if b.s(DIRTY) != 0 {
                    b.present(0, true);
                }
            };
            let sample = |ms| {
                present();
                let t = b.sample_payload(avh, 108, crate::TELEMETRY_BYTES, ms);
                u32::from_le_bytes(t[496..500].try_into().unwrap())
            };
            let press = |ms, x, y| {
                present();
                b.tap(ms, x, y);
            };
            let mut ms = 3_200;
            // USB photos and video share a source but have different slots.
            for (front, form, group, live, key, x, target, choice) in [
                (6u8, 10, 1, 0, 0, 412, 3, 460),
                (16, 7, 1, 1, 1, 218, 2, 220),
                (16, 8, 2, 11, 2, 530, 7, 640),
                (13, 0, 1, 4, 4, 418, 3, 460),
                (14, 0, 1, 5, 5, 418, 3, 460),
            ] {
                d.write(STS_BASE0, &[front, 0, form, form]);
                d.write(0xa051_9a90, &[front, 2]);
                let mode = 0xa0d8_6c28 + live;
                let slot = PROFILE_BANK2 + 5 + key;
                d.write(mode, &[1]);
                d.write(slot, &[1]);
                let mut expected = d.bytes(PROFILE_BANK2 + 5, 12);
                d.write(0xa051_5fec, &[group]);
                return_byte(d, 0x2040_921c, 0);
                return_byte(d, 0x2040_b2d4, 1);
                let end = match x {
                    218 => 0x2042_71b8,
                    530 => 0x2042_72f4,
                    _ => 0x2042_7230,
                };
                d.run(
                    0x2042_6f5c - B,
                    end - B,
                    &[SETTINGS, x << 16 | 430, u32::MAX],
                );
                assert_eq!(calls.take(), events);
                assert_eq!(d.bytes(mode, 1), [target]);
                expected[key as usize] = target;
                assert_eq!(d.bytes(PROFILE_BANK2 + 5, 12), expected);
                d.write(mode, &[1]);
                assert_eq!(sample(ms), 0, "stale fit profile");
                d.write(slot, &[1]);
                let stamp = u32::from_le_bytes([1, group, form, front]);
                assert_eq!(sample(ms + 1_200), stamp, "source {front} format {form}");
                if front == 6 {
                    press(ms + 1_500, 44, 423);
                    press(ms + 1_700, 644, 347);
                    press(ms + 1_900, 644, 214);
                    assert_eq!(b.s(DETAIL), 50);
                }
                press(ms + 2_200, 520, 206);
                assert_eq!(b.s(DETAIL), 26);
                assert!(calls.take().is_empty());
                present();
                b.touch(ms + 2_500, 0, choice, 235);
                d.write(slot, &[target]);
                b.tick(ms + 2_520);
                d.write(slot, &[1]);
                b.touch(ms + 2_560, 1, choice, 235);
                assert!(calls.take().is_empty(), "interrupted fit");
                assert_eq!(d.bytes(mode, 1), [1]);
                if b.s(DETAIL) == 50 {
                    press(ms + 2_800, 520, 206);
                }
                press(ms + 3_100, choice, 235);
                assert_eq!(calls.take(), events, "Material fit on {front}/{form}");
                assert_eq!(d.bytes(PROFILE_BANK2 + 5, 12), expected);
                assert_eq!(d.bytes(mode, 1), [target]);
                assert_eq!(sample(ms + 4_300), stamp - 1 + u32::from(target));
                ms += 5_500;
            }
            for front in [1, 2, 7, 16, 22, 27] {
                d.write(STS_BASE0, &[front, 0, 0, 3]);
                assert_eq!(sample(ms), 0);
                ms += 1_200;
            }
            assert!(calls.take().is_empty());
        },
    );
}

pub(crate) fn verify(image: &[u8], state: u32, avh: u32) {
    fit(image, state, avh);
    let b = board(image, state);
    let d = &b.d;
    mix::init(d);
    d.write(CFG + 16, &[1, 16, 23, 14, 6, 0xff]);
    d.write(STS_BASE0, &[6, 0, 10, 0]);
    d.write(STS_BASE0 + 393, &[1, 2, 0, 0]);
    d.write(DISC, &[7]);
    d.write(VIDEO, &[1, 2, 4, 19, 1, 0, 2, 2]);
    for (i, n) in [0x0618, 0x0514, 0x1412].into_iter().enumerate() {
        d.put(STS_BASE0 + 0x1c570 + 4 * i as u32, n);
    }
    let calls = RefCell::new(Vec::new());
    intercept(d, &[mix::PACKET], &calls, &|| {
        let t = b.sample_payload(avh, 108, crate::TELEMETRY_BYTES, 3100);
        assert_eq!(
            &t[440..452],
            &[0x14, 5, 0x18, 6, 0x12, 0x14, 1, 1, 2, 2, 0, 0]
        );
        assert!(calls.borrow().is_empty());
        let mut ms = 3600;
        let mut tap = |x, y, interrupt: Option<(u32, u8, u8)>, expected: &[Event]| {
            if b.s(DIRTY) != 0 {
                b.present(0, true);
            }
            b.touch(ms, 0, x, y);
            if let Some((slot, bad, good)) = interrupt {
                d.write(slot, &[bad]);
                b.tick(ms + 55);
                d.write(slot, &[good]);
            }
            b.touch(ms + 110, 1, x, y);
            assert_eq!(calls.take(), expected, "touch ({x}, {y}) at {ms}");
            assert_eq!(d.get(TOP), 43);
            assert_eq!(b.s(VISIBLE), 1);
            ms += 300;
        };
        // Settings > Video > DVD. Exercise transient permission loss too.
        for (x, y) in [(44, 423), (644, 347), (644, 126)] {
            tap(x, y, None, &[]);
        }
        for interrupt in [
            (BRAKE, 0, 1),
            (PHASE, 3, 1),
            (DISC, 8, 7),
            (STS_BASE0, 16, 6),
            (STS_BASE0 + 2, 2, 10),
        ] {
            tap(720, 207, Some(interrupt), &[]);
        }
        tap(720, 207, None, &[(40, 95, 0)]);
        tap(720, 293, None, &[(40, 102, 0)]);
        tap(440, 121, None, &[]);
        tap(624, 124, None, &[(40, 105, 0)]);
        // Languages. The three current values are deliberately different.
        tap(136, 40, None, &[]);
        tap(284, 222, None, &[]);
        for (i, x, code) in [(0, 456, 0x0618), (1, 220, 0x0514), (2, 692, 0x2608)] {
            tap(450, 121 + 86 * i, None, &[]);
            tap(x, 116, None, &[(41, i + 1, code)]);
        }
        tap(136, 40, None, &[]);
        tap(644, 222, None, &[]);
        tap(450, 121, None, &[]);
        tap(260, 217, None, &[(41, 6, 0x15)]);
        // Run the corresponding unmodified OEM selectors, including their
        // real lookup tables and the sender's direction fields.
        for (offset, index, routine, expected) in [
            (0x20c, 0, 0x204d_bb30, (40, 95, 0)),
            (0x20c, 1, 0x204d_bb30, (40, 96, 0)),
            (0x218, 0, 0x204d_ba74, (40, 101, 0)),
            (0x218, 1, 0x204d_ba74, (40, 102, 0)),
        ] {
            d.put(SETTINGS + offset, index);
            d.run(routine - B, 0, &[]);
            assert_eq!(calls.take(), [expected]);
        }
        d.put(SETTINGS + 220, 0);
        for (selector, routine, expected) in [
            (0, 0x204d_bad0, (40, 104, 0)),
            (1, 0x204d_bad0, (40, 105, 0)),
            (2, 0x204d_bad0, (40, 106, 0)),
            (0, 0x2050_2920, (41, 6, 5)),
            (1, 0x2050_2920, (41, 6, 0x10)),
            (2, 0x2050_2920, (41, 6, 0x15)),
            (3, 0x2050_2920, (41, 6, 0xff)),
        ] {
            d.write(SETTINGS + 0x84, &[selector]);
            d.run(routine - B, 0, &[]);
            assert_eq!(calls.take(), [expected]);
        }
        for (i, routine) in [0x2050_a9a0, 0x2050_a858, 0x2050_a710]
            .into_iter()
            .enumerate()
        {
            let index = [1u16, 0, 2][i];
            d.write(SETTINGS + 134, &index.to_le_bytes());
            d.run(routine - B, 0, &[]);
            assert_eq!(
                calls.take(),
                [(41, i as u32 + 1, [0x0618, 0x0514, 0x2608][i])]
            );
        }
        b.check_stack();
    });
}
