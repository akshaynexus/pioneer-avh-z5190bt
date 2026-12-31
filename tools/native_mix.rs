//! Run the CVJ2791-G packet builders, trapping only their final sends.
use super::*;

pub(super) const PACKET: u32 = 0x2036_b270;
pub(super) const TARGETS: &[u32] = &[PACKET, STORE, AA_EVENT, PROFILE_EVENT];
const EFFECTS: u32 = STS_BASE0 + 0x1c474;
const KEYS: u32 = STS_BASE0 + 0x1c57e;
const PLAYBACK: u32 = STS_BASE0 + 0x1f6fc;
const PROFILE_EFFECTS: u32 = PROFILE_BANK2 + 0xc4;
const PERSIST: Event = (STORE, 11, 0);

pub(super) fn event(d: &Cpu, a: u32) -> Event {
    let header = d.bytes(a + 2, 3);
    let data = d.get(a + 8);
    let arg = d.bytes(a + 12, 1)[0];
    if header[0] != 40 {
        assert_eq!(arg, 0);
    }
    match header.as_slice() {
        [kind @ (40 | 59), command, 0] => {
            assert_eq!(data, 0);
            (u32::from(*kind), u32::from(*command), u32::from(arg))
        }
        [41, command, 1] => (41, u32::from(*command), d.bytes(data, 1)[0].into()),
        [41, command @ 1..=3, 2] => {
            let code = u16::from_be_bytes(d.bytes(data, 2).try_into().unwrap());
            (41, u32::from(*command), code.into())
        }
        [22, 6, 5] => {
            let p = d.bytes(data, 5);
            (
                22,
                u32::from_be_bytes([p[0], p[1], p[2], p[3]]),
                p[4].into(),
            )
        }
        _ => panic!("Unexpected settings packet {header:?}"),
    }
}

pub(super) fn init(d: &Cpu) {
    d.write(0xa05b_bca0, &[4, 2]);
    d.write(0xa019_23e4, &[1]);
    d.put(0xa019_23f0, PROFILE_BANK2);
    d.write(PROFILE_EFFECTS, &[0x98, 0x26]);
    d.write(CFG + 48, &[0]);
    d.write(CFG + 57, &[1]);
    d.write(CFG + 63, &[0x10]); // MIXTRAX on, short playback off
    d.write(CFG + 185, &[15]);
    d.write(CFG + 187, &[1]);
    d.write(EFFECTS, &[2, 1, 1, 1, 2, 2, 1, 2, 1, 2, 1, 1, 2]);
    d.write(KEYS, &[3, 50, 10]);
}

pub(super) fn check(
    b: &Board,
    avh: u32,
    initial: &[u8],
    send: &dyn Fn(u32, u32, u32, &[Event]),
    now: &Cell<u32>,
) {
    let d = &b.d;
    let check = |expected: &[u8]| {
        if b.s(DIRTY) != 0 {
            b.present(0, true);
        }
        let t = b.sample_payload(avh, 108, crate::TELEMETRY_BYTES, now.get() + 1200);
        now.set(now.get() + 1250);
        assert_eq!(&t[428..436], expected);
    };
    // Source OFF permits key lighting, with all five MIXTRAX fields gated.
    assert_eq!(&initial[428..436], &[0, 0, 0, 0, 0, 4, 51, 10]);
    // Both samples are valid in isolation. Switching the status bank after
    // reading mode must not publish a mixture of two different readings.
    const GET_TONE: u32 = 0x2038_3544;
    d.write(STS_BASE0 + crate::STSMNG_DISP_STRIDE, &[1]);
    d.write(KEYS + crate::STSMNG_DISP_STRIDE, &[11, 90, 19]);
    d.with_code_hook(
        GET_TONE,
        GET_TONE,
        |_| d.write(STS_SEL, &[0]),
        || {
            d.flush_tb();
            check(&[0; 8]);
        },
    );
    assert_eq!(d.bytes(STS_SEL, 1), [0]);
    d.write(STS_SEL, &[0x10]);
    check(&[0, 0, 0, 0, 0, 4, 51, 10]);
    send(95, 2, 1, &[]);
    send(114, 2, 51, &[]);
    send(115, 1, 10, &[]);
    send(154, 2, 4 | (51 << 8) | (10 << 16), &[]);
    for (raw, target) in [(3, 1), (0, 2), (1, 3), (2, 4), (3, 5)] {
        send(100, target, raw + 1, &[(40, 115 + target, 0), (59, 0, 0)]);
        // A command cannot serve as an echo.
        assert_eq!(d.bytes(KEYS, 1), [raw as u8]);
        d.write(KEYS, &[target as u8 - 1]);
    }
    send(100, 13, 5, &[(40, 128, 0)]);
    d.write(KEYS, &[12]);
    send(100, 12, 13, &[(40, 127, 0)]);
    d.write(KEYS, &[11]);
    // Even a valid Custom reading cannot authorize a save without a hold.
    send(154, 2, 12 | (51 << 8) | (10 << 16), &[]);
    d.write(STS_BASE0, &[16]);
    d.write(STS_BASE0 + 3, &[3]);
    d.write(PLAYBACK, &[4]);
    check(&[1, 1, 1, 1, 16, 12, 51, 10]);
    for (op, target, old, invalid) in [
        (95, 2, 1, 8),
        (96, 2, 1, 3),
        (97, 2, 1, 3),
        (98, 2, 1, 4),
        (99, 4, 16, 17),
        (100, 1, 12, 6),
        (114, 112, 51, 113),
        (115, 1, 10, 21),
    ] {
        for (a, b) in [
            (0, old),
            (invalid, old),
            (target, target),
            (target, 0),
            (target, u32::MAX),
            (old, target),
        ] {
            send(op, a, b, &[]);
        }
        for (addr, bad, good) in [(BRAKE, 0, 1), (PHASE, 3, 1), (0xa05b_bca0, 3, 4)] {
            d.write(addr, &[bad]);
            send(op, target, old, &[]);
            d.write(addr, &[good]);
        }
        if op < 100 {
            d.write(PLAYBACK, &[0]);
            send(op, target, old, &[]);
            d.write(PLAYBACK, &[4]);
            d.write(STS_BASE0 + 3, &[7]); // Video
            send(op, target, old, &[]);
            d.write(STS_BASE0 + 3, &[3]);
        }
    }
    for (addr, bad, good) in [(KEYS, 6, 11), (KEYS + 1, 112, 50), (KEYS + 2, 0, 10)] {
        d.write(addr, &[bad]);
        send(100, 1, 12, &[]);
        send(114, 112, 51, &[]);
        send(115, 20, 10, &[]);
        d.write(addr, &[good]);
    }
    send(114, 112, 51, &[(41, 7, 111)]);
    send(115, 1, 10, &[(41, 12, 1)]);
    check(&[1, 1, 1, 1, 16, 12, 51, 10]);
    d.write(KEYS + 1, &[111, 1]);
    send(114, 1, 112, &[(41, 7, 0)]);
    send(115, 20, 1, &[(41, 12, 20)]);
    d.write(KEYS + 1, &[0, 20]);
    for (addr, bad, good) in [
        (EFFECTS, 0, 2),
        (EFFECTS + 5, 1, 2),
        (EFFECTS + 6, 2, 1),
        (EFFECTS + 12, 3, 2),
        (CFG + 63, 0x17, 0x10),
    ] {
        d.write(addr, &[bad]);
        send(95, 2, 1, &[]);
        send(97, 2, 1, &[]);
        send(98, 2, 1, &[]);
        d.write(addr, &[good]);
    }
    for (addr, bad, good) in [
        (0xa019_23e4, 0, 1),
        (PROFILE_EFFECTS, 6, 0x98),
        (PROFILE_EFFECTS, 0x99, 0x98),
        (PROFILE_EFFECTS + 1, 64, 0x26),
        (CFG + 48, 2, 0),
    ] {
        d.write(addr, &[bad]);
        send(98, 3, 1, &[]);
        d.write(addr, &[good]);
    }
    // Duration uses BCD time and preserves both nontrivial effect masks.
    for (i, time) in [0x0100, 0x0130, 0x0200, 0x0230, 0x0300, 0xffff]
        .into_iter()
        .enumerate()
    {
        let old = i as u32 + 1;
        send(95, old + 1, old, &[PERSIST, (22, 0x0188_0000 | time, 0x16)]);
        assert_eq!(d.bytes(CFG + 63, 1), [0x11 + i as u8]);
    }
    send(95, 1, 7, &[PERSIST, (22, 0x0188_0000, 0x16)]);
    send(97, 2, 1, &[PERSIST, (22, 0x0189_0000, 0x16)]);
    send(95, 2, 1, &[]); // saved cut-in differs until MCU feedback
    d.write(EFFECTS + 6, &[2]);
    send(98, 2, 1, &[PERSIST, (22, 0x01e1_0000, 0x21)]);
    send(96, 2, 1, &[(AA_EVENT, 220, 0), PERSIST]);
    assert_eq!(d.bytes(CFG + 48, 1), [0x11]);
    // Simple changed the saved style but the old masks are still active.
    send(98, 3, 2, &[]);
    d.write(EFFECTS, &[2, 2, 2, 1, 1, 2, 2, 1, 2, 1, 1, 2, 1]);
    check(&[1, 2, 2, 2, 16, 12, 1, 20]);
    send(98, 3, 2, &[PERSIST, (22, 0x0199_0000, 0x26)]);
    assert_eq!(d.bytes(CFG + 48, 1), [0x13]);
    // A transient invalid reading must not allow saving stale Simple masks.
    d.write(EFFECTS, &[0]);
    b.tick(now.get() + 180);
    now.set(now.get() + 200);
    d.write(EFFECTS, &[2]);
    send(150, 11, 0x61e7, &[]);
    send(150, 1, 0x21e7, &[]);
    d.write(EFFECTS, &[2, 1, 1, 2, 2, 2, 2, 1, 2, 2, 1, 1, 2]);
    check(&[1, 2, 2, 3, 16, 12, 1, 20]);
    assert_eq!(d.bytes(PROFILE_EFFECTS, 2), [0x98, 0x26]);
    send(96, 1, 2, &[(AA_EVENT, 220, 0), PERSIST]);
    send(98, 1, 3, &[PERSIST, (22, 0x01f1_0000, 0x3f)]);
    d.write(EFFECTS, &[2, 2, 2, 2, 1, 2, 2, 2, 2, 2, 2, 2, 2]);
    check(&[1, 1, 2, 1, 16, 12, 1, 20]);
    send(97, 1, 2, &[PERSIST, (22, 0x01f0_0000, 0x3f)]);
    d.write(EFFECTS, &[2, 1, 1, 1, 2, 2, 1, 2, 1, 2, 1, 1, 2]);
    for raw in 0..16 {
        let old = if raw == 0 { 16 } else { raw };
        send(99, raw + 1, old, &[(41, 10, raw)]);
        assert_eq!(u32::from(d.bytes(CFG + 185, 1)[0]) + 1, old);
        d.write(CFG + 185, &[raw as u8]);
    }
    check(&[1, 1, 1, 1, 16, 12, 1, 20]);
    // Window 49 order. Feed the real per-checkbox builders and compare
    // the complete 22/6 packet, including the unlisted flag and duration.
    let sample = || {
        if b.s(DIRTY) != 0 {
            b.present(0, true);
        }
        let t = b.sample_payload(avh, 108, crate::TELEMETRY_BYTES, now.get() + 1100);
        now.set(now.get() + 1150);
        u32::from(u16::from_le_bytes(t[450..452].try_into().unwrap()))
    };
    assert_eq!(sample(), 0x168a);
    for (target, stamp) in [(0, 0x168a), (11, 0x168a), (12, 0x168a), (1, 0x568a), (4, 0)] {
        send(150, target, stamp, &[]);
    }
    let mut stamp = 0x168a;
    for (i, (field, mask)) in [
        (0, 0x0080),
        (2, 0x0020),
        (1, 0x0040),
        (3, 0x0010),
        (9, 0x0400),
        (10, 0x0800),
        (11, 0x0100),
        (12, 0x0200),
        (7, 0x1000),
        (8, 0x2000),
    ]
    .into_iter()
    .enumerate()
    {
        let target = i as u32 + 1;
        let next = (stamp ^ mask) & 0x3ff9;
        let packet = (22, 0x0100_0000 | ((next & 255) << 16), next >> 8);
        if i == 0 {
            send(150, target, stamp, &[packet, PERSIST]);
        } else {
            send(150, target, stamp, &[packet]);
        }
        let old = sample();
        assert_ne!(old & 0x8000, 0, "a send is not feedback");
        send(150, 11, old, &[]);
        send(150, 3, old & !0x8000, &[]);
        d.write(EFFECTS + field, &[if mask & next != 0 { 2 } else { 1 }]);
        stamp = next | 0x4006;
        assert_eq!(sample(), stamp);
    }
    assert_eq!(d.bytes(PROFILE_EFFECTS, 2), [0x98, 0x26]);
    send(
        150,
        11,
        stamp,
        &[(PROFILE_EVENT, 3, 0), (PROFILE_EVENT, 3, 0)],
    );
    assert_eq!(
        d.bytes(PROFILE_EFFECTS, 2),
        [(stamp & 0xf9) as u8, ((stamp >> 8) & 63) as u8]
    );
    assert_eq!(sample(), stamp & !0x4000);
    init(d);
    d.write(KEYS, &[11, 0, 20]);
    b.check_stack();
}

// Run the original control 121 handlers to the end of each packet call.
// The drawing loops and the stock window's key-repeat teardown stay out
// of this isolated fixture. Only the synthetic guest has a Custom window.
fn stock_memo_commands(d: &Cpu, calls: &RefCell<Vec<Event>>) {
    const ELAPSED: u32 = 0xa051_5850;
    const EDITOR: u32 = 0xa055_f27c;
    let old = d.bytes(ELAPSED, 8);
    let window = d.get(EDITOR);
    d.write(ELAPSED, &[0]);
    d.put(EDITOR, 1);
    let release = || d.run(0x2055_90d4 - B, 0x2055_9318 - B, &[1, 0, 121]);
    d.put(ELAPSED + 4, 1_999);
    release();
    assert_eq!(calls.take(), [(40, 130, 0)]);
    d.put(ELAPSED + 4, 2_000);
    d.run(0x2055_9414 - B, 0x2055_96c8 - B, &[1, 0, 121]);
    d.run(0x2055_96cc - B, 0x2055_96d8 - B, &[]);
    assert_eq!(calls.take(), [(40, 131, 0)]);
    release();
    assert!(calls.take().is_empty(), "long release must not recall");
    d.put(EDITOR, window);
    d.write(ELAPSED, &old);
}

fn key_memo_touches(b: &Board, calls: &RefCell<Vec<Event>>, mut ms: u32) -> u32 {
    let d = &b.d;
    stock_memo_commands(d, calls);
    assert_eq!(b.s(crate::DETAIL), 27);
    for (elapsed, interruption, cmd) in [
        (1_999, None, 130),
        (2_000, None, 131),
        (2_100, Some((BRAKE, 0, 1)), 0),
        (2_100, Some((KEYS, 3, 11)), 0),
        (2_100, Some((KEYS + 1, 65, 0)), 0),
        (2_100, Some((KEYS + 2, 15, 20)), 0),
        (2_100, None, 131),
    ] {
        if b.s(DIRTY) != 0 {
            b.present(0, true);
        }
        b.touch(ms, 0, 657, 40);
        if let Some((address, bad, good)) = interruption {
            d.write(address, &[bad]);
            b.tick(ms + 500);
            d.write(address, &[good]);
        }
        b.tick(ms + elapsed - 1);
        assert!(calls.take().is_empty(), "no save before release");
        b.touch(ms + elapsed, 1, 657, 40);
        if cmd == 0 {
            assert!(calls.take().is_empty(), "interrupted Memo contact");
        } else {
            assert_eq!(calls.take(), [(40, cmd, 0)], "Memo at {elapsed} ms");
        }
        assert_eq!(d.bytes(KEYS, 3), [11, 0, 20]);
        ms += elapsed + 250;
    }
    ms
}

// Exercise the real hit targets. Every simulated interruption is restored
// before release. A separate, uninterrupted tap must still succeed.
pub(super) fn touches(b: &Board, calls: &RefCell<Vec<Event>>, ms: u32) {
    let d = &b.d;
    let clock = Cell::new(ms);
    let press = |x, y, interruption: Option<(u32, u8, u8)>, expected: &[Event]| {
        let ms = clock.get();
        if b.s(DIRTY) != 0 {
            b.present(0, true);
        }
        b.touch(ms, 0, x, y);
        if let Some((address, bad, good)) = interruption {
            d.write(address, &[bad]);
            b.tick(ms + 60);
            d.write(address, &[good]);
        }
        b.touch(ms + 120, 1, x, y);
        assert_eq!(calls.take(), expected, "touch ({x},{y}) at {ms}");
        clock.set(ms + 300);
    };
    for (x, y) in [(44, 423), (644, 193), (284, 414)] {
        press(x, y, None, &[]); // Settings, Display, Key illumination
    }
    clock.set(key_memo_touches(b, calls, clock.get()));
    for interruption in [
        (BRAKE, 0, 1),
        (PHASE, 3, 1),
        (STS_BASE0, 1, 16),
        (MODE_BASE + 0x480, 3, 1), // Bluetooth pairing
        (0xa051_5ef6, 2, 0),       // Camera standby
    ] {
        press(164, 137, Some(interruption), &[]);
    }
    press(164, 137, None, &[(40, 119, 0), (59, 0, 0)]);
    for (x, y) in [(132, 39), (132, 39), (644, 270), (284, 318)] {
        press(x, y, None, &[]); // Sources, Flash pattern
    }
    press(200, 121, Some((PLAYBACK, 0, 4)), &[]);
    press(200, 121, None, &[(41, 10, 0)]);
    for (x, y) in [(132, 39), (132, 39), (284, 424), (284, 110)] {
        press(x, y, None, &[]); // System, System preferences
    }
    press(740, 112, Some((BRAKE, 0, 1)), &[]);
    press(740, 112, None, &[(40, 6, 1)]);
    b.check_stack();
}
