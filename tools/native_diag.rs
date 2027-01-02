//! Exercise the packaged controller and its real service-16 callback. The
//! Linux bridge itself is tested on ARM against stock glibc by test_diag.c.
use super::*;
use super::super::{FLOOR, HEADROOM_MAX_BRK, HEAP_BRK};

fn seal(p: &mut [u8]) {
    let mut crc = 0xffffu16;
    for &byte in &p[..14] {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = (crc << 1) ^ if crc & 0x8000 != 0 { 0x1021 } else { 0 };
        }
    }
    p[14..16].copy_from_slice(&crc.to_le_bytes());
}

pub(crate) fn verify(image: &[u8], state: u32, avh_call: u32) -> String {
    const SLOT: u32 = 0xa00c_c040 + 4 * 16;
    let b = Board::init(image, state);
    let d = &b.d;
    init_ready_light_fixture(&b, TIERED_CAPS, 0, 25, 46, 46);
    d.write(STS_BASE0, &[1]);
    d.write(STS_BASE0 + 0x28, &[18]);
    d.write(STS_BASE0 + 0x1c492, &[1]);
    d.put(LINUX_VERSION, 822);
    d.put(SLOT, 0);
    return_byte(d, ISC_SEND, 0);
    let sent = RefCell::new(Vec::new());
    let reply = |seq: u32, wifi: u8, corrupt: bool| {
        let mut msg = [0u8; 22];
        msg[..6].copy_from_slice(&[16, 0, 0xd4, 0, 16, 0]);
        let p = &mut msg[6..];
        p[..9].copy_from_slice(&[b'A', b'V', b'D', b'1', b'N', wifi, 3, 2, 0]);
        p[9..13].copy_from_slice(&seq.to_le_bytes());
        seal(p);
        p[15] ^= u8::from(corrupt);
        d.write(OUT + 0x500, &msg);
        d.run(d.get(SLOT) - B, 0, &[OUT + 0x500]);
    };
    // These ticks can jump several seconds to expire network reports. Let
    // the stock presenter consume each repaint before advancing the clock.
    let present = || {
        if b.s(DIRTY) != 0 {
            b.present(0, true);
        }
        assert_eq!(b.s(DISABLED), 0);
    };
    let tick = |ms| {
        b.tick(ms);
        present();
    };
    let sample = |ms| {
        let t = b.sample_payload(avh_call, 108, super::super::TELEMETRY_BYTES, ms);
        present();
        [t[126], t[127], t[145], t[146]]
    };
    d.with_code_hook(
        ISC_SEND,
        ISC_SEND,
        |_| {
            if d.reg(R0 + 2) != 16 {
                return;
            }
            let payload = d.bytes(d.reg(R0 + 3), 16);
            if payload.starts_with(b"AVD1") {
                sent.borrow_mut()
                    .push((d.reg(R0), d.reg(R0 + 1), d.get(d.reg(SP)), payload));
            }
        },
        || {
            b.start();
            b.present(0, true);
            tick(3100);
            assert!(sent.borrow().is_empty(), "traffic on an older overlay");
            d.put(SLOT, 0x11223344);
            d.put(LINUX_VERSION, 823);
            tick(3200);
            assert_eq!(d.get(SLOT), 0x11223344);
            assert!(sent.borrow().is_empty(), "claimed an occupied service");
            d.put(SLOT, 0);
            tick(5300);
            assert!((super::super::XIP_START..super::super::XIP_END).contains(&d.get(SLOT)));
            let seq = {
                let frames = sent.borrow();
                assert_eq!(frames.len(), 1);
                assert_eq!(frames[0].3[4], b'Q');
                super::super::read_u32(&frames[0].3, 5)
            };
            assert_ne!(seq, 0);
            reply(seq + 1, 4, false);
            reply(seq, 4, true);
            assert_eq!(sample(6400), [0; 4]);
            reply(seq, 3, false);
            reply(seq, 4, false); // cannot replace the first accepted reply
            reply(0x8002_0303, 4, false); // a report is never a pending query
            tick(6600);
            assert_eq!(sample(7600), [3, 3, 2, 0]);
            assert_eq!(sample(14000), [0; 4], "lost bridge left live Wi-Fi");
            reply(seq, 3, false);
            assert_eq!(sample(15100), [0; 4], "replayed Wi-Fi status");
            let last_seq = {
                let frames = sent.borrow();
                let last = frames.iter().rev().find(|f| f.3[4] == b'Q').unwrap();
                super::super::read_u32(&last.3, 5)
            };
            let ours = d.get(SLOT);
            d.put(SLOT, 0x11223344);
            tick(16200); // expired query, service now owned by another task
            assert_eq!(d.get(SLOT), 0x11223344);
            d.put(SLOT, ours);
            reply(last_seq, 3, false);
            assert_eq!(sample(17300), [0; 4], "late reply after losing service");
        },
    );
    let mut got_state = false;
    for (service, op, callback, p) in sent.take() {
        assert_eq!((service, op, callback), (0, 0xd4, 0));
        let mut expected = p.clone();
        seal(&mut expected);
        assert_eq!(p, expected);
        if p[4] == b'S' {
            assert_eq!((p[5], p[8], p[9], p[10], p[11]), (1, 18, 1, 1, 46));
            got_state = true;
        }
    }
    assert!(got_state);
    b.check_stack();
    retirement(image, state);
    "AVD1 Linux version gate, occupied slot, CRC, reply sequence, telemetry, expiry and retirement reasons passed."
        .into()
}

/// Every way Material can go off for the boot must still reach the Linux log,
/// and the link must go quiet afterwards.
fn retirement(image: &[u8], state: u32) {
    const SLOT: u32 = 0xa00c_c040 + 4 * 16;
    for (reason, name) in [(1, "hold"), (2, "memory"), (3, "guard"), (5, "present")] {
        let b = Board::init(image, state);
        let d = &b.d;
        d.put(LINUX_VERSION, 823);
        d.put(SLOT, 0);
        return_byte(d, ISC_SEND, 0);
        let sent = RefCell::new(Vec::<Vec<u8>>::new());
        // Answer each query before the next pass, as the Linux bridge would.
        let pass = |ms: u32| {
            b.tick(ms);
            let Some(seq) = sent.borrow().last().filter(|p| p[4] == b'Q').map(|p| super::super::read_u32(p, 5))
            else {
                return;
            };
            let mut msg = [0u8; 22];
            msg[..6].copy_from_slice(&[16, 0, 0xd4, 0, 16, 0]);
            msg[6..15].copy_from_slice(&[b'A', b'V', b'D', b'1', b'N', 5, 0, 0, 0]);
            msg[15..19].copy_from_slice(&seq.to_le_bytes());
            seal(&mut msg[6..]);
            d.write(OUT + 0x500, &msg);
            d.run(d.get(SLOT) - B, 0, &[OUT + 0x500]);
        };
        d.with_code_hook(
            ISC_SEND,
            ISC_SEND,
            |_| {
                if d.reg(R0 + 2) == 16 {
                    let payload = d.bytes(d.reg(R0 + 3), 16);
                    if payload.starts_with(b"AVD1") {
                        sent.borrow_mut().push(payload);
                    }
                }
            },
            || {
                match reason {
                    2 => d.put(HEAP_BRK, HEADROOM_MAX_BRK + 1),
                    3 => d.put(FLOOR, 0xdead_beef),
                    _ => {}
                }
                pass(2000);
                if reason == 1 {
                    for ms in (2500..=5500).step_by(125) {
                        b.produce(0, 240, 240);
                        d.put(TICK_MS, ms);
                        b.forward(0);
                        pass(ms);
                    }
                }
                for ms in (5600..=12000).step_by(110) {
                    pass(ms);
                }
                assert_eq!(b.s(DISABLED), 1, "{name}");
                let quiet = sent.borrow().len();
                pass(20000);
                pass(23000);
                assert_eq!(sent.borrow().len(), quiet, "{name}: traffic after the last record");
            },
        );
        let sent = sent.take();
        let events = |tag: u8| {
            sent.iter()
                .filter(|p| p[4] == b'E' && p[5] == tag)
                .map(|p| (p[6], super::super::read_u32(p, 8)))
                .collect::<Vec<_>>()
        };
        let off = events(23);
        assert_eq!(off.len(), 1, "{name}: {off:?}");
        assert_eq!(off[0].0, reason, "{name}");
        match reason {
            1 => {
                assert_eq!(off[0].1, 3000);
                assert_eq!(events(24), [(1, 240 << 16 | 240)]);
            }
            2 => assert_eq!(off[0].1, HEADROOM_MAX_BRK + 1),
            5 => assert!(off[0].1 >= 3000),
            _ => {}
        }
    }
}
