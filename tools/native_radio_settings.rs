//! Compare the original India radio menu handlers with the packaged controller.
//! Execute both sides in guest RAM, stopping all commands at the IPC boundary.
use super::*;
use std::cell::{Cell, RefCell};

const IPC: u32 = 0x2036_b270;
const MENU: u32 = 0xa054_ff40;
const BAND: u32 = STSMNG_DISP + 0x1f6fc;
const BRAKE: u32 = STSMNG_COMMON + 0x22d;
const PHASE: u32 = STSMNG_DISP + 0x1c4a5;
const MODEL: u32 = 0xa05b_bca0;
const OPERATION: u32 = STSMNG_COMMON + 0x25f;
const PTY_MODE: u32 = STSMNG_COMMON + 0x268;
const PTY_GROUP: u32 = STSMNG_DISP + 0x1f717;

pub(crate) fn verify(image: &[u8], state: u32, avh: u32) -> usize {
    let pty_stack = verify_pty(image, state, avh);
    SourceFixture::new(image, state).run_scoped(|f| {
        let b = &f.b;
        let d = &b.d;
        f.reset_stock();
        f.set_stock_av(2, AVAIL_ALL, 2);
        f.set_radio_playing(2, [15, 15, 9, 3, 5, 0], 4, b"RED FM  ");
        d.write(MODEL, &[4, 2]);
        d.write(PHASE, &[1, 2, 1, 0, 2]);
        d.write(BRAKE, &[1]);
        d.write(STSMNG_COMMON + 0x480, &[1]);
        d.write(STSMNG_CFG_BUF + 93, &[5, 1, 2, 2, 1, 2, 2, 1, 1]);
        d.put(MENU, 4);
        d.put(MENU + 4, 2);
        d.put(IPC, 0xe12f_ff1e);
        d.flush_tb();
        b.start();
        b.present(0, true);
        let pending = Cell::new(None::<[u32; 3]>);
        let payload = Cell::new(0);
        let messages = RefCell::new(Vec::new());
        let now = Cell::new(3100);
        let present = || {
            if b.s(DIRTY) != 0 {
                b.present(0, true);
            }
        };
        let sample = |bytes: &[u8; 12]| {
            present();
            let t = b.sample_payload(avh, 108, crate::TELEMETRY_BYTES, now.get());
            assert_eq!(&t[416..428], bytes);
            now.set(now.get() + 1200);
            assert!(messages.take().is_empty());
        };
        let send = |op, target, stamp, expected: &[u8]| {
            present();
            pending.set(Some([op, target, stamp]));
            b.tick(now.get());
            now.set(now.get() + 35);
            assert!(pending.get().is_none(), "missing dequeue {op}");
            assert_eq!(
                messages.take(),
                expected,
                "action {op}, target {target}, stamp {stamp:#x}"
            );
        };
        let check = || {
            sample(&[0, 0, 5, 0, 1, 2, 0, 1, 2, 1, 1, 2]);
            d.write(OPERATION, &[2]);
            sample(&[0; 12]);
            d.write(OPERATION, &[0]);
            d.write(BAND, &[2, 3]);
            sample(&[0; 12]);
            d.write(BAND, &[2, 0]);
            sample(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0]); // FM Level 4 is invalid on AM
            d.write(STSMNG_CFG_BUF + 93, &[3]);
            sample(&[0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 2, 0]);
            // Radio shares a front source between FM (reference) and AM.
            // Run the actual group selector, signed read and packet builder.
            let scratch = 0xa068_fef0;
            let sla = STSMNG_DISP + 0x1c4b2;
            d.write(sla, &[0xfe]); // -2 dB
            assert_eq!(d.run(0x205d_9df0 - crate::B, 0, &[scratch]), 0);
            assert_eq!(d.get(scratch), 1);
            assert_eq!(d.run(0x205d_a1b4 - crate::B, 0, &[scratch]), 0);
            assert_eq!(d.get(scratch), (-2i32) as u32);
            d.write(scratch, &[0xff]);
            d.run(0x205d_a970 - crate::B, 0x205d_a980 - crate::B, &[0, 0, scratch]);
            assert_eq!(messages.take(), [0xff]); // -1 dB
            let stamp = u32::from_le_bytes([2, 2, 0, 0xfe]);
            let target = (-1i32) as u32;
            send(7, target, stamp, &[0xff]);
            assert_eq!(d.bytes(sla, 1), [0xfe]);
            for stale in [2, stamp ^ 0x100, stamp ^ 0x10000, stamp ^ 0x1000000] {
                send(7, target, stale, &[]);
            }
            for (addr, bad, good) in [
                (BAND, 1, 2), (BAND + 1, 1, 0), (sla, 0, 0xfe), (OPERATION, 2, 0),
                (BRAKE, 0, 1), (MODEL, 3, 4),
            ] {
                d.write(addr, &[bad]);
                send(7, target, stamp, &[]);
                d.write(addr, &[good]);
            }
            d.write(sla, &[0]);
            d.write(STSMNG_DISP, &[1]);
            sample(&[1, 2, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0]);
            d.write(MODEL, &[3]);
            sample(&[0; 12]);
            d.write(MODEL, &[4]);

            // Material action, stock key, band family, menu handler, menu index, requests.
            for (op, key, family, handler, offset, cmds) in [
                (101, 97, 0, 0x204d_b648, 0x10c, &[10, 11][..]),
                (102, 98, 0, 0x204d_b610, 0x110, &[12, 13]),
                (103, 93, 1, 0x204d_b680, 0x108, &[31, 32, 33, 34, 35]),
                (104, 93, 2, 0x204d_b680, 0x108, &[31, 32, 33]),
                (105, 94, 1, 0x204d_b5d8, 0x114, &[15, 14]),
                (106, 96, 1, 0x204d_b5a0, 0x118, &[17, 16]),
                (107, 95, 0, 0x204d_b568, 0x11c, &[9, 8]),
                (108, 101, 1, 0x204d_b530, 0x120, &[22, 21]),
                (109, 99, 1, 0x204d_b4ec, 0x124, &[28, 27]),
                (110, 100, 1, 0x204d_b4b4, 0x128, &[30, 29]),
            ] {
                let front = if family == 0 { 1 } else { 2 };
                let sub = if family == 1 { 2 } else { 0 };
                d.write(STSMNG_DISP, &[front]);
                d.write(BAND, &[family, sub]);
                for (index, &cmd) in cmds.iter().enumerate() {
                    let target = index as u32 + 1;
                    let old = if target == 1 { 2 } else { 1 };
                    d.write(STSMNG_CFG_BUF + key, &[old]);
                    let stamp = u32::from_le_bytes([old, front, family, sub]);
                    if key == 93 {
                        d.write(MENU + 0x84, &[index as u8]);
                        d.write(MENU + 220, &[0, 0]);
                    } else {
                        d.put(MENU + offset, (old - 1).into());
                    }
                    d.run(handler - crate::B, 0, &[]);
                    assert_eq!(messages.take(), [cmd], "stock menu {handler:#x}");
                    send(op, target, stamp, &[cmd]);
                    // No status mirror writes. A subsequent receiver echo makes
                    // both the delayed request and a repeat selection no-ops.
                    assert_eq!(d.bytes(STSMNG_CFG_BUF + key, 1), [old]);
                    d.write(STSMNG_CFG_BUF + key, &[target as u8]);
                    send(op, target, stamp, &[]);
                }
                d.write(STSMNG_CFG_BUF + key, &[1]);
                let stamp = u32::from_le_bytes([1, front, family, sub]);
                for (target, observed) in [
                    (0, stamp),
                    (1, stamp),
                    (cmds.len() as u32 + 1, stamp),
                    (u32::MAX, stamp),
                    (2, stamp - 1),
                    (2, stamp ^ 0x100),
                    (2, stamp ^ 0x10000),
                    (2, stamp ^ 0x1000000),
                ] {
                    send(op, target, observed, &[]);
                }
                for (address, blocked, normal) in [
                    (BRAKE, 0, 1),
                    (PHASE, 3, 1),
                    (MODEL, 3, 4),
                    (STSMNG_DISP, 22, front),
                    (STSMNG_COMMON + 0x61b, 2, 0),
                    (STSMNG_CFG_BUF + key, 255, 1),
                ] {
                    d.write(address, &[blocked]);
                    send(op, 2, stamp, &[]);
                    d.write(address, &[normal]);
                }
                if front == 2 {
                    d.write(OPERATION, &[2]);
                    send(op, 2, stamp, &[]);
                    d.write(OPERATION, &[0]);
                }
            }

            // Even a syntactically valid PTY action must match the live mode,
            // category, source and FM subband. IPC here only accepts class 40.
            d.write(PTY_MODE, &[145]);
            d.write(PTY_GROUP, &[3]);
            let ticket = u32::from_le_bytes([2, 145, 2, 3]);
            for (action, observed) in [
                (0, ticket),
                (7, ticket),
                (1, ticket),
                (5, ticket),
                (4, ticket ^ 1),
                (4, ticket ^ 0x100),
                (4, ticket ^ 0x10000),
                (4, ticket ^ 0x1000000),
            ] {
                send(151, action, observed, &[]);
            }
            for (address, blocked, normal) in [
                (BRAKE, 0, 1),
                (PHASE, 3, 1),
                (MODEL, 3, 4),
                (STSMNG_DISP, 22, 2),
                (BAND, 2, 1),
                (BAND + 1, 3, 2),
                (OPERATION, 2, 0),
                (PTY_MODE, 9, 145),
                (PTY_GROUP, 0, 3),
                (PTY_GROUP, 5, 3),
                (STSMNG_COMMON + 0x61b, 2, 0),
            ] {
                d.write(address, &[blocked]);
                send(151, 4, ticket, &[]);
                d.write(address, &[normal]);
            }
            d.write(PTY_MODE, &[0]);
            d.write(PTY_GROUP, &[0]);

            // Touch the real RDS controls without substituting a queued action.
            // A new BSM scan during a hold must cancel it, even if it has
            // already stopped by release. A new tap is a separate request.
            let mut ms = now.get() + 1600;
            present();
            b.tick(ms);
            present();
            ms += 250;
            for pos in [TILE_RADIO, (721, 39), (580, 386)] {
                assert!(f.tap_raw(&mut ms, pos, None).is_empty());
                present();
                ms += 180;
            }
            assert_eq!(b.s(PAGE), 4);
            assert!(messages.take().is_empty());
            let regional = (580, 117);
            b.touch(ms, 0, regional.0, regional.1);
            d.write(OPERATION, &[2]);
            b.tick(ms + 100);
            d.write(OPERATION, &[0]);
            b.touch(ms + 200, 1, regional.0, regional.1);
            assert!(messages.take().is_empty());
            present();
            ms += 500;
            assert!(f.tap_raw(&mut ms, regional, None).is_empty());
            assert_eq!(messages.take(), [14]);
            present();
            ms += 250;
            assert_eq!(
                f.tap_raw(&mut ms, (640, 38), None),
                [Handoff::SelectSource(1, 0)]
            );
            assert!(
                messages.take().is_empty(),
                "source off must not also set Auto PI"
            );
        };
        d.with_code_hook(
            IPC,
            IPC,
            |_| {
                assert_eq!((b.s(BUSY), d.get(UI_TCB)), (0, b.ui));
                assert!(!(FLOOR..=STACK_TOP).contains(&d.reg(SP)));
                let p = d.reg(R0);
                let packet = d.bytes(p, 5);
                if packet[2] == 46 {
                    assert_eq!(packet, [0, 128, 46, 6, 1]);
                    assert_eq!(d.bytes(p + 12, 1), [0]);
                    let db = d.bytes(d.get(p + 8), 1)[0];
                    assert_eq!(db, 0xff);
                    messages.borrow_mut().push(db);
                    return;
                }
                assert_eq!(packet, [0, 128, 40, packet[3], 0]);
                assert_eq!((d.get(p + 8), d.bytes(p + 12, 1)), (0, vec![0]));
                messages.borrow_mut().push(packet[3]);
            },
            || {
                d.with_code_hook(
                    avh,
                    avh + 0x1c,
                    |pc| {
                        if pc == avh {
                            let request = d.reg(R0 + 1);
                            if d.get(request) == 110 {
                                payload.set(d.get(request + 16));
                            }
                        } else if pc == avh + 0x1c && payload.get() != 0 {
                            let out = payload.replace(0);
                            if let Some(words) = pending.take() {
                                for (i, w) in words.into_iter().enumerate() {
                                    d.put(out + i as u32 * 4, w);
                                }
                            }
                        }
                    },
                    check,
                )
            },
        );
        b.check_stack().max(pty_stack)
    })
}

fn verify_pty(image: &[u8], state: u32, avh: u32) -> usize {
    SourceFixture::new(image, state).run_scoped(|f| {
        let b = &f.b;
        let d = &b.d;
        f.reset_stock();
        f.set_stock_av(2, AVAIL_ALL, 2);
        f.set_radio_playing(2, [15, 15, 9, 3, 5, 0], 4, b"RED FM  ");
        d.write(MODEL, &[4, 2]);
        d.write(PHASE, &[1, 2, 1, 0, 2]);
        d.write(BRAKE, &[1]);
        d.write(STSMNG_COMMON + 0x480, &[1]);
        d.write(STSMNG_DISP + 0x1f71a, &[24]); // Separate station PTY, Jazz.
        d.put(IPC, 0xe12f_ff1e);
        d.flush_tb();
        b.start();
        b.present(0, true);
        let messages = RefCell::new(Vec::new());
        let check = || {
            // Execute the stock callbacks, stubbing only the UI drawing
            // and sound effects around the three category controls.
            d.write(0xa0d9_0d9e, &[2]);
            let (_, windows) = f.intercept(None, || d.run(0x2053_d800 - crate::B, 0, &[1]));
            assert_eq!(windows, [Handoff::WinOpen(82, 110, 0, 0)]);
            let gfx = [
                0x202d_00b8,
                0x2040_d2bc,
                0x2040_c388,
                0x2037_3408,
                0x2037_33f4,
            ];
            let originals = gfx.map(|pc| d.get(pc));
            for pc in gfx {
                d.put(pc, 0xe12f_ff1e);
            }
            d.flush_tb();
            for widget in [14, 28, 42] {
                d.run(0x2054_a278 - crate::B, 0, &[1, 0, widget]);
            }
            for (pc, original) in gfx.into_iter().zip(originals) {
                d.put(pc, original);
            }
            d.flush_tb();
            d.run(0x2054_a08c - crate::B, 0, &[]);
            d.run(0x2054_a0b0 - crate::B, 0, &[]);
            let stock = messages.take();
            assert_eq!(stock, [30, 39, 38, 36, 37, 31]);

            // Feed the original status and group decoders in guest RAM,
            // suppressing event allocation. Material sees the resulting
            // status bytes through the real stock getters.
            let report = |mode: u8, group: u8| {
                let allocate = 0x2046_1918;
                let original = d.bytes(allocate, 8);
                d.put(allocate, 0xe3a0_0000);
                d.put(allocate + 4, 0xe12f_ff1e);
                d.flush_tb();
                let packet = LOG_PAGE + 0xf80;
                let operation = if mode == 9 { 9 } else { 0 };
                let mut bytes = [0u8; 32];
                bytes[9] = 32 + group;
                bytes[13] = 1;
                bytes[17] = operation;
                bytes[20] = mode;
                d.write(packet, &bytes);
                d.run(0x203b_f6dc - crate::B, 0, &[packet]);
                d.run(
                    0x203c_83a4 - crate::B,
                    0x203c_84a0 - crate::B,
                    &[0, 0, 0, 0, STSMNG_DISP, 0, packet],
                );
                d.write(allocate, &original);
                d.flush_tb();
                assert_eq!(d.bytes(PTY_MODE, 1), [mode]);
                assert_eq!(d.bytes(OPERATION, 1), [operation]);
                assert_eq!(d.bytes(PTY_GROUP, 1), [group]);
            };
            let mut site = 0;
            let mut ms = 3100;
            let sample = |site: &mut usize, ms: &mut u32, mode, group| {
                f.flush_if_dirty(site);
                let t = b.sample_payload(avh, 108, crate::TELEMETRY_BYTES, *ms);
                assert_eq!(&t[452..454], &[mode, group], "PTY status at {ms}");
                f.flush_if_dirty(site);
                b.tick(*ms + 17);
                f.flush_if_dirty(site);
                *ms += 250;
                assert!(messages.take().is_empty());
            };
            let tap = |site: &mut usize, ms: &mut u32, pos, expected: &[u8]| {
                assert!(f.tap_raw(ms, pos, None).is_empty(), "stock handoff {pos:?}");
                assert_eq!(messages.take(), expected, "PTY request at {pos:?}");
                f.flush_if_dirty(site);
                *ms += 190;
            };
            sample(&mut site, &mut ms, 1, 0);
            tap(&mut site, &mut ms, TILE_RADIO, &[]);
            tap(&mut site, &mut ms, (721, 39), &[]);
            tap(&mut site, &mut ms, (575, 180), &stock[0..1]);
            sample(&mut site, &mut ms, 1, 0x80);
            // A delayed response leaves the old Band target unavailable.
            // The timeout restores the page and never retransmits.
            tap(&mut site, &mut ms, (575, 112), &[]);
            ms += 2100;
            sample(&mut site, &mut ms, 1, 0);
            tap(&mut site, &mut ms, (575, 180), &stock[0..1]);
            report(145, 1);
            sample(&mut site, &mut ms, 145, 1);
            tap(&mut site, &mut ms, (360, 350), &stock[1..2]);
            sample(&mut site, &mut ms, 145, 0x81);
            tap(&mut site, &mut ms, (710, 350), &[]);
            report(145, 2);
            sample(&mut site, &mut ms, 145, 2);
            tap(&mut site, &mut ms, (510, 350), &stock[2..3]);
            report(145, 3);
            sample(&mut site, &mut ms, 145, 3);

            // Losing the selected category or brake even momentarily
            // invalidates the entire gesture. The next tap can search.
            for (address, lost, restored) in [(PTY_GROUP, 4, 3), (BRAKE, 0, 1)] {
                b.touch(ms, 0, 710, 350);
                d.write(address, &[lost]);
                b.tick(ms + 70);
                d.write(address, &[restored]);
                b.touch(ms + 140, 1, 710, 350);
                assert!(messages.take().is_empty());
                f.flush_if_dirty(&mut site);
                ms += 350;
            }
            tap(&mut site, &mut ms, (710, 350), &stock[3..4]);
            report(9, 3);
            sample(&mut site, &mut ms, 9, 3);
            tap(&mut site, &mut ms, (460, 350), &stock[4..5]);
            report(145, 4);
            sample(&mut site, &mut ms, 145, 4);
            tap(&mut site, &mut ms, (132, 39), &[]);
            f.assert_player(b.s(FOCUS));
            tap(&mut site, &mut ms, (460, 350), &stock[5..6]);
            report(0, 0);
            ms += 1100;
            sample(&mut site, &mut ms, 1, 0);
            f.assert_player(b.s(FOCUS));
            // The receiver can also finish a search independently.
            // Entering and leaving that mode must not emit Cancel or Close.
            report(9, 4);
            sample(&mut site, &mut ms, 9, 4);
            report(0, 0);
            ms += 1100;
            sample(&mut site, &mut ms, 1, 0);
            f.assert_player(b.s(FOCUS));
        };
        d.with_code_hook(
            IPC,
            IPC,
            |_| {
                assert_eq!((b.s(BUSY), d.get(UI_TCB)), (0, b.ui));
                assert!(!(FLOOR..=STACK_TOP).contains(&d.reg(SP)));
                let p = d.reg(R0);
                let packet = d.bytes(p, 5);
                assert_eq!(packet, [0, 128, 4, packet[3], 0]);
                assert_eq!((d.get(p + 8), d.bytes(p + 12, 1)), (0, vec![0]));
                messages.borrow_mut().push(packet[3]);
            },
            check,
        );
        b.check_stack()
    })
}
