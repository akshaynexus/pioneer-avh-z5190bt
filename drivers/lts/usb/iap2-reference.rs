// SPDX-License-Identifier: GPL-2.0-only
//! Run the stock OUT completion, poll and read paths on a single ARM request.
use super::*;
use std::{cell::Cell, fmt::Write, fs, path::Path};

pub fn packets(dir: &Path) {
    let c = Cpu::new(false);
    c.load(BASE, &fs::read(dir.join("iap.text")).unwrap());
    c.map(DEV, 0x80000, 3);
    let file = DEV + 0x400;
    let out = DEV + 0x800;
    let ops = DEV + 0xc00;
    let node = DEV + 0x1000;
    let user = DEV + 0x2000;
    let list = DEV + 44;
    put(&c, file + 0x90, DEV);
    put(&c, file + 0x20, 0x800); // nonblocking
    put(&c, DEV + 4, out);
    put(&c, DEV + 40, 1); // IN slot initially available
    put(&c, list, list);
    put(&c, list + 4, list);
    put(&c, out, DEV);
    put(&c, out + 8, ops);
    put(&c, ops + 0x10, RET + 16);
    put(&c, REQ, BUF);
    put(&c, 0x27e008, 0xc0000000); // ARM thread_info.addr_limit
    c.load(RET, &0xe12fff1eu32.to_le_bytes().repeat(5)); // bx lr
    let copied = Cell::new(0);
    let queued = Cell::new(false);
    let woke = Cell::new(false);
    let mut cases = String::from("&[\n");
    c.with_code_hook(
        RET,
        RET + 16,
        |pc| match pc - RET {
            0 => (), // locking and free
            4 => c.set(R0, node),
            8 => {
                assert_eq!((c.reg(R0), c.reg(R0 + 1)), (user, BUF));
                copied.set(c.reg(R0 + 2));
                c.set(R0, 0);
            }
            12 => {
                assert_eq!(c.reg(R0), DEV + 16);
                assert!(!woke.replace(true));
            }
            16 => {
                assert_eq!((c.reg(R0), c.reg(R0 + 1)), (out, REQ));
                assert_eq!(c.get(REQ + 4), 512);
                assert!(!queued.replace(true));
                c.set(R0, 0);
            }
            _ => unreachable!(),
        },
        || {
            for (actual, capacity, cancelled) in [
                (0, 16, false),
                (1, 16, false),
                (63, 63, false),
                (64, 64, false),
                (65, 17, false),
                (511, 512, false),
                (512, 512, false),
                (0, 16, true),
                (64, 17, true),
                (64, 64, true),
            ] {
                put(&c, REQ + 0x2c, if cancelled { (-104i32) as u32 } else { 0 });
                put(&c, REQ + 0x30, actual);
                call(&c, 0x874, out, REQ, 0);
                assert!(woke.replace(false));
                let pending = call(&c, 0, file, 0, 0);
                let read = call(&c, 0x5dc, file, user, capacity);
                assert!(queued.replace(false));
                let idle = call(&c, 0, file, 0, 0);
                assert_eq!((pending, idle), (0x145, 0x41));
                assert_eq!(read, actual.min(capacity) as i32);
                assert_eq!(copied.replace(0), read as u32);
                assert_eq!(call(&c, 0x5dc, file, user, capacity), -11);
                writeln!(
                    cases,
                    "({actual}, {capacity}, {cancelled}, {pending}, {read}, {idle}),"
                )
                .unwrap();
            }
        },
    );
    cases.push_str("]\n");
    fs::write(dir.join("iap.rs"), cases).unwrap();
}
