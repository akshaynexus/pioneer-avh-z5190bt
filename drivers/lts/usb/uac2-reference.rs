// SPDX-License-Identifier: GPL-2.0-only
//! Capture stock g_iap2.ko's UAC2 class requests for the ARM guest.
use super::*;
use std::{cell::Cell, fmt::Write, fs, path::Path};

fn bytes(c: &Cpu, src: u32, len: u32) -> Vec<u8> {
    assert!(len <= 26);
    (0..len)
        .step_by(4)
        .flat_map(|i| c.get(src + i).to_le_bytes())
        .take(len as usize)
        .collect()
}

pub fn clock_requests(dir: &Path) {
    let c = Cpu::new(false);
    c.load(BASE, &fs::read(dir.join("audio.text")).unwrap());
    c.map(0x120000, 4096, 3);
    c.write(0x120000, &fs::read(dir.join("audio.data")).unwrap());
    c.map(DEV, 0x80000, 3);
    // Only the composite structures accessed by afunc_setup. The EP0
    // queue returns success. The memcpy hook copies actual stock bytes.
    let function = DEV + 0x100;
    let config = DEV + 0x200;
    let composite = DEV + 0x300;
    let gadget = DEV + 0x400;
    let ep0 = DEV + 0x500;
    let ops = DEV + 0x600;
    put(&c, function - 16, 1); // AudioControl interface
    put(&c, function + 0x14, config);
    put(&c, config + 0x1c, composite);
    put(&c, composite, gadget);
    put(&c, composite + 4, REQ);
    put(&c, gadget + 0x14, ep0);
    put(&c, ep0 + 8, ops);
    put(&c, ops + 0x10, RET + 4);
    put(&c, REQ, BUF);
    c.load(
        RET,
        &[0xe12fff1eu32, 0xe3a00000, 0xe12fff1e]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>(),
    );
    let queued = Cell::new(false);
    let mut cases = String::from("&[\n");
    c.with_code_hook(
        RET,
        RET + 4,
        |pc| {
            if pc == RET {
                assert_eq!(c.reg(R0), BUF);
                c.write(BUF, &bytes(&c, c.reg(R0 + 1), c.reg(R0 + 2)));
            } else {
                assert_eq!((c.reg(R0), c.reg(R0 + 1)), (ep0, REQ));
                assert!(!queued.replace(true));
            }
        },
        || {
            let mut issue = |request: u16, selector: u16, clock: u16, len: u16, rate: u32| {
                let index = (clock << 8) | 1;
                let header = [request, selector, index, len];
                c.write(
                    DESC,
                    &header
                        .into_iter()
                        .flat_map(u16::to_le_bytes)
                        .collect::<Vec<_>>(),
                );
                c.write(BUF, &[0xa5; 32]);
                put(&c, REQ + 0x1c, 0);
                assert_eq!(call(&c, 0x1c8, function, DESC, 0), 0);
                assert!(queued.replace(false));
                assert_eq!(c.get(REQ + 4), u32::from(len));
                if request == 0x0121 {
                    // Complete SET_CUR using the callback registered by stock.
                    assert_eq!(c.get(REQ + 0x1c), BASE + 0xd9c);
                    put(&c, BUF, rate);
                    put(&c, REQ + 0x30, 4);
                    call(&c, 0xd9c, ep0, REQ, 0);
                }
                let payload = bytes(&c, BUF, len.into());
                writeln!(cases, "({request}, {selector}, {index}, &{payload:?}),").unwrap();
            };
            for (clock, length) in [(5, 26), (6, 14)] {
                issue(0x02a1, 0x100, clock, 2, 0);
                issue(0x02a1, 0x100, clock, length, 0);
                issue(0x01a1, 0x200, clock, 1, 0);
                issue(0x01a1, 0x100, clock, 4, 0);
            }
            // Switch, attempt an unsupported rate, then restore the default.
            // Observe both clock sources after each change.
            for rate in [48000, 32000, 44100] {
                issue(0x0121, 0x100, 5, 4, rate);
                issue(0x01a1, 0x100, 5, 4, 0);
                issue(0x01a1, 0x100, 6, 4, 0);
            }
        },
    );
    cases.push_str("]\n");
    fs::write(dir.join("clocks.rs"), cases).unwrap();
}
