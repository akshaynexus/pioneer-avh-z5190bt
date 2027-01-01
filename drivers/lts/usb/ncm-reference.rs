// SPDX-License-Identifier: GPL-2.0-only
//! Execute 8.11 usb_f_ncm.ko with one synthetic control interface.
use super::*;
use std::{cell::Cell, fmt::Write, fs, path::Path};

pub fn requests(dir: &Path) {
    let c = Cpu::new(false);
    c.load(BASE, &fs::read(dir.join("ncm.text")).unwrap());
    c.map(0x120000, 0x11000, 3);
    c.write(0x120000, &fs::read(dir.join("ncm.data")).unwrap());
    c.map(DEV, 0x80000, 3);
    let f = DEV;
    let config = DEV + 0x200;
    let cdev = DEV + 0x300;
    let gadget = DEV + 0x400;
    let ep = DEV + 0x500;
    let ops = DEV + 0x600;
    put(&c, f + 0x14, config);
    put(&c, f + 0x74, 2048); // ncm_alloc +0x1560..0x157c
    put(&c, f + 0x88, 1);
    put(&c, config + 0x1c, cdev);
    put(&c, cdev, gadget);
    put(&c, cdev + 4, REQ);
    put(&c, gadget + 0x14, ep);
    put(&c, ep + 8, ops);
    put(&c, ops + 0x10, RET + 4);
    put(&c, ops + 0x18, RET + 12);
    put(&c, REQ, BUF);
    c.load(
        RET,
        &[0xe12fff1eu32, 0xe3a00000, 0xe12fff1e, 0xe12fff1e]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>(),
    );
    let queued = Cell::new(false);
    let stalled = Cell::new(false);
    let mut cases = String::from("&[\n");
    let mut errors = String::from("&[\n");
    c.with_code_hook(
        RET,
        RET + 12,
        |pc| {
            if pc == RET {
                assert_eq!((c.reg(R0), c.reg(R0 + 1)), (BUF, 0x120000));
                let n = c.reg(R0 + 2) as usize;
                assert!(n <= 28);
                let mut buf = [0u8; 28];
                assert_eq!(
                    unsafe { uc_mem_read(c.0, 0x120000, buf.as_mut_ptr(), n) },
                    0
                );
                c.write(BUF, &buf[..n]);
            } else if pc == RET + 4 {
                assert_eq!((c.reg(R0), c.reg(R0 + 1)), (ep, REQ));
                assert!(!queued.replace(true));
            } else if pc == RET + 12 {
                assert_eq!((c.reg(R0), c.reg(R0 + 1)), (ep, 1));
                stalled.set(true);
            }
        },
        || {
            let mut issue = |req: u32, index: u32, len: u32, size: u32, valid: bool| {
                put(&c, DESC, req);
                put(&c, DESC + 4, (len << 16) | index);
                put(&c, REQ + 0x1c, 0);
                c.write(BUF, &[0xa5; 32]);
                let rc = call(&c, 0x8a8, f, DESC, 0);
                assert_eq!(queued.replace(false), valid);
                assert_eq!(rc, if valid { 0 } else { -95 });
                if !valid {
                    writeln!(errors, "({req}, {index}, {len}, {size}),").unwrap();
                    return;
                }
                let n = c.get(REQ + 4);
                assert_eq!(n, len.min(28));
                if req == 0x8621 {
                    assert_eq!(c.get(REQ + 0x1c), BASE + 0x74c);
                    put(&c, REQ + 0x30, n);
                    put(&c, BUF, size);
                    call(&c, 0x74c, ep, REQ, 0);
                    assert_eq!(stalled.replace(false), size != 2048);
                    assert_eq!(c.get(f + 0x74), 2048);
                    if size != 2048 {
                        writeln!(errors, "({req}, {index}, {len}, {size}),").unwrap();
                        return;
                    }
                }
                let data: Vec<_> = (0..n)
                    .step_by(4)
                    .flat_map(|i| c.get(BUF + i).to_le_bytes())
                    .take(n as usize)
                    .collect();
                writeln!(cases, "({req}, {len}, &{data:?}),").unwrap();
            };
            for n in [1, 7, 8, 16, 27, 28, 64] {
                issue(0x80a1, 1, n, 0, true);
            }
            issue(0x80a1, 1, 0, 0, false);
            issue(0x80a1, 2, 28, 0, false);
            issue(0x8621, 1, 8, 0, false);
            for size in [2047, 2048, 2049] {
                issue(0x8621, 1, 4, size, true);
            }
            issue(0x85a1, 1, 4, 0, true);
        },
    );
    cases.push_str("]\n");
    fs::write(dir.join("ncm.rs"), cases).unwrap();
    errors.push_str("]\n");
    fs::write(dir.join("ncm-errors.rs"), errors).unwrap();
}
