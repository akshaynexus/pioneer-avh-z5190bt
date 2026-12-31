//! Material taps into the real main-list queue, event dispatcher and row
//! callback. The drive and text service are fixtures. Leave Pioneer Home on
//! top throughout, and record only the outgoing media packets.
use super::*;

const TEXT: u32 = 0xa045_8a5c;
const REQUEST: u32 = 0xa047_1d10;
const MGR: u32 = 0xa047_0240;
const ROWS: u32 = MGR + 0x3d4;
const TABLE: u32 = TEXT + 0xb20;
const CATALOG: u32 = 112;
const PACKET: u32 = 0x2036_b270;
const FLAG: u32 = 0x2029_97b8;
const DISPATCH: u32 = 0x203e_e0f8 - B;
const CALLBACK: u32 = 0x203e_9dc8 - B;
const BYTES: usize = 216;

// Use a non-identity slot map. Two tracks with the same index on different
// levels must not share a current-track marker or an action ticket.
fn rows(d: &Cpu, folder: u8, top: u32, cursor: u32, directory: bool) {
    let total = if directory { 8 } else { 5 };
    assert_eq!(rd8(d, MGR + 0x366), folder);
    // Model receiver list-complete, including release of the busy latch.
    d.write(0xa047_14fd, &[2]);
    d.write(MGR + 0x368, &[1, 0]);
    d.put(MGR + 0x3bc, total);
    d.put(MGR + 0x3c4, top);
    d.put(MGR + 0x3c8, cursor);
    d.put(MGR + 0x3d0, 1);
    d.put(TABLE, total);
    d.put(TABLE + 4, 1);
    d.put(TABLE + 8, top);
    d.put(TABLE + 12, cursor);
    d.write(TABLE + 16, &[1]);
    for i in 0..total {
        let slot = total - 1 - i;
        let row = TEXT + 0xb5c + slot * 316;
        d.write(TABLE + 18 + i, &[slot as u8]);
        d.write(row, &[0; 316]);
        d.put(row, i + 1);
        if directory && i == 0 {
            d.write(row + 4, &[1]);
            d.put(row + 8, 7);
            d.put(row + 12, 2);
            d.write(row + 53, b"Concert");
        } else {
            d.write(row + 4, &[3]);
            d.write(row + 10, &[folder, 0]);
            d.put(row + 12, i + 1);
            d.write(row + 53, b"Example.mp3");
        }
        d.write(row + 119, &[9]);
        assert_eq!(d.run(CALLBACK, 0, &[i, row]), 1);
    }
}

fn run(image: &[u8], state: u32, avh: u32, front: u8, form: u8) {
    let b = board(image, state);
    let d = &b.d;
    mix::init(d);
    d.write(CFG + 16, &[1, 16, 23, 14, 6, 0xff]);
    d.write(TEXT - 4, &[0x10]);
    d.write(
        STS_BASE0,
        if front == 16 {
            &[16, 0, 0, 3]
        } else if form == 2 {
            &[6, 0, 2, 0]
        } else {
            &[6, 0, 3, 0]
        },
    );
    d.write(STS_BASE0 + 393, &[1, 2, 0, 0]);
    d.write(STS_BASE0 + 0x1f6fc, &[if front == 16 { 4 } else { 6 }]);
    match (front, form) {
        (16 | 6, 3) => d.write(STS_BASE0 + 0x1f717, &[0, 0, 0, 1, 0, 0, 0, 0, 0, 2]),
        (6, 2) => d.write(STS_BASE0 + 0x1f709, &[0, 0, 0, 0, 0, 2]),
        _ => unreachable!(),
    }
    for vma in [SELECT, FLAG, PACKET] {
        return_byte(d, vma, 1);
    }
    let show = || {
        if b.s(DIRTY) != 0 {
            b.present(0, true);
        }
        assert_eq!(b.s(VISIBLE), 1);
        assert_eq!(d.get(TOP), 43);
    };
    let tap = |ms, x, y| {
        show();
        b.touch(ms, 0, x, y);
        b.touch(ms + 60, 1, x, y);
        show();
        b.tick(ms + 110);
        show();
    };
    let events = RefCell::new(Vec::new());
    let pages = RefCell::new(Vec::new());
    let latest = |status| {
        let p = pages
            .borrow()
            .last()
            .map(|p: &Vec<u8>| p.clone())
            .expect("missing catalog");
        assert_eq!(&p[16..18], &[front, status], "last page {:?}", &p[..24]);
        p
    };
    let deliver = |ms, folder, top, cursor, directory| {
        rows(d, folder, top, cursor, directory);
        b.tick(ms);
        show();
        let p = latest(2);
        assert_eq!(p[20], folder);
        assert_eq!(p[21], 0);
        assert_eq!(crate::read_u32(&p, 8), cursor);
        assert_ne!(crate::read_u32(&p, 4), 0);
        p
    };
    let dispatch = |op| {
        assert_eq!(rd8(d, REQUEST), op);
        assert_eq!(d.run(DISPATCH, 0, &[]), 1);
        assert_eq!(rd8(d, REQUEST), 0);
    };
    let play = |expected: &[u8]| {
        let data = events.take();
        assert_eq!(data, vec![expected.to_vec()]);
        latest(4);
    };
    let exercise = || {
        b.tick(3100);
        show();
        if front == 16 {
            tap(3300, 456, 348);
        } else {
            tap(3300, 394, 42);
        }
        assert_eq!(b.s(PAGE), 7);
        tap(3700, 260, 430);
        tap(4100, 712, 39);
        latest(1);
        let expected = if form == 2 {
            [6, 1, 0, 0, 2, 0, 0, 0, 0, 0, 2, 0]
        } else {
            [front, 2, 0, 0, 3, 0, 1, 0, 2, 0, 0, 0]
        };
        assert_eq!(d.bytes(REQUEST + 4, 12), expected);
        dispatch(1);
        if front == 16 {
            // Publishing rows from the previous selection while a request
            // is in progress must not create a playable hit target.
            rows(d, 1, 1, 1, true);
            d.write(0xa047_14fd, &[1]);
            b.tick(4420);
            show();
            latest(1);
        }
        let p = deliver(4600, 1, 1, 1, form != 2);
        assert_eq!(&p[24 + 48 + 6..24 + 48 + 8], &[3, 1]);
        assert_eq!(&p[24 + 48 + 8..24 + 48 + 19], b"Example.mp3");
        if front == 6 {
            tap(5000, 310, 273);
            if form == 2 {
                play(&[0, 128, 7, 0, 1, 3]);
            } else {
                play(&[0, 128, 7, 5, 5, 0, 1, 0, 0, 3]);
            }
            return;
        }
        assert_eq!(&p[24 + 8..24 + 15], b"Concert");
        tap(4900, 310, 119);
        latest(1);
        assert_eq!(
            d.bytes(0xa047_1d9c, 12),
            [16, 0, 0, 0, 1, 0, 0, 0, 7, 0, 0, 0]
        );
        dispatch(7);
        let child = deliver(5300, 7, 1, 1, false);
        assert_eq!(child[22], 1);
        assert_eq!(child[24 + 48 + 7], 0);
        assert_ne!(child[4..8], p[4..8]);
        tap(5600, 490, 39);
        latest(1);
        dispatch(3);
        deliver(6000, 1, 1, 1, true);
        tap(6300, 632, 433);
        latest(1);
        assert_eq!(d.get(0xa047_1dbc), 5);
        dispatch(2);
        assert_eq!(d.get(MGR + 0x3c4), 4);
        assert_eq!(d.get(MGR + 0x3c8), 5);
        let last = deliver(6700, 1, 4, 5, true);
        assert_eq!(&last[18..20], &[1, 0]);
        assert_eq!(crate::read_u32(&last, 24 + 3 * 48), 8);
        assert!(events.borrow().is_empty());
        // Recycle the final row before release. Do not dispatch the old file ID.
        b.touch(7000, 0, 310, 348);
        d.put(ROWS + 7 * 44 + 12, 42);
        b.touch(7060, 1, 310, 348);
        show();
        b.tick(7220);
        show();
        latest(5);
        assert!(events.borrow().is_empty());
        tap(7400, 460, 340);
        dispatch(1);
        deliver(7800, 1, 1, 1, true);
        // Loss and return of a USB device between DOWN and UP is sticky.
        b.touch(8010, 0, 310, 273);
        d.write(STS_BASE0 + 0x1f6fc, &[0]);
        b.tick(8030);
        d.write(STS_BASE0 + 0x1f6fc, &[4]);
        b.touch(8080, 1, 310, 273);
        show();
        b.tick(8230);
        show();
        latest(5);
        assert!(events.borrow().is_empty());
        tap(8400, 460, 340);
        dispatch(1);
        deliver(8800, 1, 1, 1, false);
        tap(9100, 632, 433);
        dispatch(2);
        assert_eq!(d.get(MGR + 0x3c4), 1);
        let single = deliver(9400, 1, 1, 5, false);
        assert_eq!(single[24 + 48 + 6], 0);
        tap(9700, 310, 119);
        play(&[0, 4, 22, 1, 10, 0, 1, 0, 0, 5, 1, 255, 255, 255, 255]);
    };
    d.with_code_hook(
        PACKET,
        PACKET,
        |_| {
            let a = d.reg(R0);
            let mut packet = d.bytes(a, 5);
            if matches!(packet[2], 7 | 22) {
                let len = packet[4] as usize;
                if len > 0 {
                    packet.extend(d.bytes(d.get(a + 8), len));
                }
                events.borrow_mut().push(packet);
            }
        },
        || {
            d.with_code_hook(
                avh,
                avh,
                |_| {
                    let p = d.reg(R0 + 1);
                    if d.get(p) == CATALOG {
                        pages.borrow_mut().push(d.bytes(d.get(p + 16), BYTES));
                    }
                },
                exercise,
            )
        },
    );
}

pub(crate) fn verify(image: &[u8], state: u32, avh: u32) -> String {
    for (front, form) in [(16, 3), (6, 3), (6, 2)] {
        run(image, state, avh, front, form);
    }
    "Material file browser selected USB, CD and data disc tracks, entered and left a folder, paged past a clamped last viewport and rejected stale rows and USB loss.".into()
}
