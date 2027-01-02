// SPDX-License-Identifier: GPL-2.0-only
//! Capture stores from the 8.11 probe, pull-up and SDMAC routines. Only
//! anonymous Unicorn pages exist here. No physical addresses are mapped.
use super::*;
use std::fmt::Write;

const BUS: u32 = 0x280000;
const SDMA: u32 = BUS + 0x5000;
const STACK: u32 = OUT + 0x800;

type Trace = Vec<(u32, u32)>;

extern "C" fn store(_: Handle, _: i32, addr: u64, size: i32, value: i64, data: *mut c_void) {
    // The hook is removed before the local trace goes out of scope.
    let trace = unsafe { &mut *data.cast::<Trace>() };
    trace.push((
        if size == 4 {
            addr as u32 - BUS
        } else {
            u32::MAX
        },
        value as u32,
    ));
}

fn segment(c: &Cpu, start: u32, end: u32) {
    c.set(SP, STACK);
    let rc = unsafe { uc_emu_start(c.0, (BASE + start).into(), (BASE + end).into(), 0, 2000) };
    assert_eq!((rc, c.reg(PC)), (0, BASE + end), "segment {start:x}");
}

fn execute(c: &Cpu, op: u32, channel: u32, arg: u32) -> i32 {
    let tx = channel & 1 != 0;
    let ep4 = ep(4);
    let first = channel & !1;
    let chan = SDMA + 0x100 + 64 * channel;
    put(c, DEV + 0x3a4, BUS);
    put(c, DEV + 0x3a8, BUS + 0x1000);
    put(c, DEV + 0x3b0, SDMA);
    put(c, DEV + 0x390, first);
    put(c, DEV + 0x398, first + 1);
    put(c, DEV + 0x3ac, 0);
    put(c, ep4 + 0x24, DEV);
    put(c, ep4 + 0x38, if tx { 0x48 } else { 0x4c });
    put(c, ep4 + 0x40, 0x01000004 | (u32::from(tx) << 22));
    put(c, chan + 0x10, if arg == 1 { 16 } else { 0 });
    match op {
        0 => {
            c.set(R0 + 4, BUS + 0x2000);
            c.set(R0 + 5, BUS + 0x3000);
            segment(c, 0xeec, 0xfd0);
        }
        1 => {
            c.set(R0 + 10, BUS + 0x2000);
            c.set(R0 + 11, BUS + 0x3000);
            put(c, STACK + 0x10, BUS + 0x4000);
            segment(c, 0x1b3c, 0x1f68);
        }
        2 | 3 => {
            c.set(R0 + 4, DEV);
            if op == 2 {
                segment(c, 0x1738, 0x1790);
            } else {
                segment(c, 0x17a8, 0x1800);
            }
        }
        4 => return call(c, 0x2a00, DEV, channel, if tx { 0x2000 } else { 0x2002 }),
        5 => {
            put(c, REQ + 4, arg);
            put(c, REQ + 8, BUF);
            put(c, REQ + 0x1a, if arg == 512 { 2 } else { 0 });
            put(c, REQ + 0x30, 0);
            let rc = call(c, 0x10f4, ep4, REQ, 0);
            assert_eq!(c.get(REQ + 0x30), if tx { arg } else { 0 });
            return rc;
        }
        6 => return call(c, 0x23e4, DEV, channel, 0),
        7 => {
            // Empty request queue, with or without a channel owner.
            put(c, SDMA + 0x11c + first * 64, 0);
            put(c, SDMA + 0x11c + (first + 1) * 64, 0);
            put(c, chan + 0x1c, arg & 0xffff);
            put(
                c,
                DEV + 0x3ac,
                if arg >= 0x10000 {
                    if tx {
                        0x1400
                    } else {
                        0x14
                    }
                } else {
                    0
                },
            );
            put(c, ep(0) + 0x24, DEV);
            put(c, ep4 + 0x2c, ep4 + 0x2c);
            return call(c, 0x3128, 0, DEV, 0);
        }
        8 => {
            // panasonic_dma_stop +0x244c: arg is the owner byte for this direction.
            put(c, chan + 0x10, if arg & 0x10 != 0 { 16 } else { 0 });
            put(c, DEV + 0x3ac, if tx { arg << 8 } else { arg });
            call(c, 0x244c, ep4, 0, 0);
            let after = c.get(DEV + 0x3ac);
            return ((if tx { after >> 8 } else { after }) & 0xff) as i32;
        }
        _ => unreachable!(),
    }
    0
}

pub(super) fn vectors(c: &Cpu, dir: &std::path::Path) {
    c.map(BUS, 0x6000, 3);
    let mut text = String::new();
    let mut trace = Trace::new();
    let mut hook = 0;
    // UC_HOOK_MEM_WRITE records only ARM stores, not the synthetic seed.
    assert_eq!(
        unsafe {
            uc_hook_add(
                c.0,
                &mut hook,
                1 << 11,
                store as *mut c_void,
                (&mut trace as *mut Trace).cast(),
                BUS.into(),
                (BUS + 0x5fff).into(),
            )
        },
        0
    );
    for seed in [0, u32::MAX, 0xa5a55a5a] {
        for op in 0..=8 {
            let channels = if op < 4 { 0..1 } else { 6..10 };
            let args: &[u32] = match op {
                4 | 6 => &[0, 1],
                5 => &[8, 63, 512, 3072],
                7 => &[0, 2, 0x2000, 0x2002, 0x10002, 0x12000, 0x12002],
                8 => &[0, 3, 4, 0x14],
                _ => &[0],
            };
            for channel in channels {
                for &arg in args {
                    c.write(BUS, &seed.to_le_bytes().repeat(0x1800));
                    trace.clear();
                    let rc = execute(c, op, channel, arg);
                    assert!(trace.len() <= 21);
                    write!(
                        text,
                        "{{{op},{seed}u,{channel},{arg},{rc},{},{{",
                        trace.len()
                    )
                    .unwrap();
                    if trace.is_empty() {
                        text.push_str("{0,0}");
                    }
                    for &(addr, val) in &trace {
                        assert!(addr < 0x6000 && addr % 4 == 0);
                        write!(text, "{{{addr},{val}u}},").unwrap();
                    }
                    text.push_str("}},\n");
                }
            }
        }
    }
    // Release both DMA owners. The interrupt vectors run on the same device and
    // would otherwise take their first endpoint 4 event as a DMA completion.
    put(c, DEV + 0x3ac, 0);
    assert_eq!(unsafe { uc_hook_del(c.0, hook) }, 0);
    std::fs::write(dir.join("board_vectors.h"), text).unwrap();
}
