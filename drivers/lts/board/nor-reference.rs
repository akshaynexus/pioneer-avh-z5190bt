// SPDX-License-Identifier: GPL-2.0-only
// Run the 8.11 mn-nor probe, write and erase against the port's ARM object
// on one register model. No flash, controller or host device is touched.
#![allow(dead_code, private_interfaces)] // shared lab helpers
include!("../../../tools/arm_cpu.rs");
include!("../difflab.rs");
#[path = "../stock_image.rs"]
mod stock_image;

use std::cell::Cell;
use std::collections::VecDeque;

const REGS: u32 = 0x2000_0000;
const PROG: u32 = 0x2000_1000;
const UNUSED: u32 = 0x2000_2000;
const APERTURE: u32 = 0x2000_3000;
const PHYS: u32 = 0x4000_0000;
const MAGIC: u32 = 0xa55a_5aa5;

// Registers the harness steers: RDID bytes and the number of busy polls.
#[derive(Default)]
struct Steer {
    id: RefCell<VecDeque<u32>>,
    erase_busy: Cell<u32>,
    mode: Cell<u32>,
}

fn controller(lab: &mut Lab, steer: &Rc<Steer>) {
    let s = steer.clone();
    lab.window(
        REGS,
        0x1000,
        0x10000,
        Some(Box::new(move |off, _, write| {
            if write.is_some() {
                return None;
            }
            match off {
                0x230 => Some(s.mode.get()),
                // ID engine: ready after enable, idle after each start.
                0x348 => Some(0x10),
                0x34c => Some(0),
                0x320 => Some(s.id.borrow_mut().pop_front().unwrap_or(0)),
                0x214..=0x220 => {
                    let n = s.erase_busy.get();
                    if n != 0 {
                        s.erase_busy.set(n - 1);
                    }
                    Some(u32::from(n != 0))
                }
                _ => None,
            }
        })),
    );
    lab.window(
        PROG,
        0x1000,
        0x20000,
        Some(Box::new(|off, _, write| {
            (write.is_none() && off == 0xc).then_some(0)
        })),
    );
}

fn registers(events: Vec<Event>) -> Vec<Event> {
    events
        .into_iter()
        .filter(|e| !matches!(e, Event::Call("log", _)))
        .collect()
}

struct Stock {
    lab: Lab,
    symbols: Symbols,
    mtd: u32,
    setup: Vec<Event>,
}

fn stock(image: &[u8], steer: &Rc<Steer>, debug: bool, hub: bool) -> Stock {
    let symbols = Symbols::of(image);
    let mut lab = Lab::new();
    lab.kernel(image);
    for name in [
        "mutex_lock",
        "mutex_unlock",
        "_dev_info",
        "dev_err",
        "__dynamic_pr_debug",
        "__arm_iounmap",
        "_cond_resched",
        "printk",
        "dev_set_drvdata",
    ] {
        lab.ignore(&[name]);
        lab.intercept(symbols.at(name), name);
    }
    let at = |lab: &mut Lab, name: &str, f: Box<dyn FnMut(&mut Ctx) -> u32>| {
        lab.hook(name, f);
        lab.intercept(symbols.at(name), name);
    };
    controller(&mut lab, steer);
    lab.window(UNUSED, 0x1000, 0x30000, None);
    lab.window(APERTURE, 0x1000, 0x40000, None);
    at(
        &mut lab,
        "devm_kmalloc",
        Box::new(|c| {
            let n = c.arg(1);
            c.alloc(n)
        }),
    );
    at(
        &mut lab,
        "of_property_read_u32_array",
        Box::new(|c| {
            assert_eq!(c.cstr(c.arg(1)), "num-cs");
            c.set(c.arg(2), 2);
            0
        }),
    );
    at(
        &mut lab,
        "of_iomap",
        Box::new(|c| [APERTURE, REGS, PROG, UNUSED][c.arg(1) as usize]),
    );
    let kind = lab.string("mx66l51235f");
    at(&mut lab, "of_get_property", Box::new(move |_| kind));
    let resource = lab.alloc(32);
    lab.set(resource, PHYS);
    lab.set(resource + 4, PHYS + 0x3ff_ffff);
    at(&mut lab, "platform_get_resource", Box::new(move |_| resource));
    at(&mut lab, "get_mtd_device_nm", Box::new(|_| 0x1000));
    at(
        &mut lab,
        "mtd_read",
        Box::new(move |c| {
            let on = match c.arg(2) {
                0x7000 => debug,
                0x6000 => hub,
                other => panic!("header offset {other:#x}"),
            };
            let (retlen, buffer) = (c.arg(5), c.arg(6));
            c.set(retlen, 4);
            c.set(buffer, if on { MAGIC } else { !MAGIC });
            0
        }),
    );
    let flag = Rc::new(Cell::new(99));
    let seen = flag.clone();
    at(
        &mut lab,
        "serial8250_set_debug_serial_flag",
        Box::new(move |c| {
            seen.set(c.arg(0));
            0
        }),
    );
    let registered = lab.alloc(4);
    at(
        &mut lab,
        "mtd_device_parse_register",
        Box::new(move |c| {
            let mtd = c.arg(0);
            c.set(registered, mtd);
            0
        }),
    );
    let pdev = lab.alloc(512);
    *steer.id.borrow_mut() = VecDeque::from([0xc2, 0x20, 0x1a, 0, 0]);
    steer.mode.set(1);
    assert_eq!(lab.call(symbols.at("mn_nor_probe"), &[pdev]), 0);
    assert_eq!(flag.get(), u32::from(debug), "debug serial flag");
    let usb = lab.call(symbols.at("mn_nor_get_usb_hub"), &[]);
    assert_eq!(usb, u32::from(hub), "usb hub flag");
    let setup = registers(lab.take());
    let mtd = lab.get(registered);
    Stock {
        lab,
        symbols,
        mtd,
        setup,
    }
}

struct Port {
    lab: Lab,
    object: Object,
    hw: u32,
}

fn port(object: &[u8], steer: &Rc<Steer>) -> Port {
    let mut lab = Lab::new();
    controller(&mut lab, steer);
    let object = lab.load(object);
    lab.ignore(&["__might_sleep", "__cond_resched", "cond_resched"]);
    let hw = lab.alloc(20);
    for (i, v) in [REGS, PROG, 2, 1, PHYS].into_iter().enumerate() {
        lab.set(hw + 4 * i as u32, v);
    }
    Port { lab, object, hw }
}

// Both kernels name their sleeps differently. Compare the requested times.
fn sleeps(lab: &mut Lab, image: Option<&Symbols>) {
    let range = if image.is_some() {
        "usleep_range"
    } else {
        "usleep_range_state"
    };
    lab.hook(range, |c| {
        let v = vec![c.arg(0), c.arg(1)];
        c.event(Event::Call("usleep", v));
        0
    });
    lab.log("msleep", 1, 0);
    if let Some(s) = image {
        lab.intercept(s.at(range), range);
        lab.intercept(s.at("msleep"), "msleep");
    }
}

fn main() {
    let args: Vec<_> = std::env::args_os().collect();
    let image = stock_image::uncompress(&std::fs::read(&args[1]).unwrap());
    let object = std::fs::read(&args[2]).unwrap();
    let steer = Rc::new(Steer::default());

    // Stock reads two partition-relative words. The rebuilt console
    // and USB hooks must honor the flags independently, including unset.
    let mut policy = port(&object, &steer);
    policy.lab.hook("of_machine_compatible_match", |c| {
        u32::from(c.cstr(c.get(c.arg(0))) == "panasonic,gerdac-hwe")
    });
    let header = policy.lab.alloc(0x8000);
    let apply = policy.object.sym("gerda_nor_policy");
    let console = policy.object.sym("gerda_console_allowed");
    let external = policy.object.sym("gerda_external_hub_allowed");
    assert_eq!(policy.lab.call(console, &[]), 1);
    assert_eq!(policy.lab.call(external, &[]), 0);
    for (debug, hub) in [(false, false), (true, false), (false, true), (true, true)] {
        stock(&image, &steer, debug, hub);
        policy.lab.set(header + 0x7000, if debug { MAGIC } else { !MAGIC });
        policy.lab.set(header + 0x6000, if hub { MAGIC } else { !MAGIC });
        policy.lab.call(apply, &[header]);
        assert_eq!(policy.lab.call(console, &[]), u32::from(debug));
        assert_eq!(policy.lab.call(external, &[]), u32::from(hub));
    }
    println!("AVH-GERDA-NOR-POLICY-PASS");
    let mut old = stock(&image, &steer, true, true);
    let mut new = port(&object, &steer);

    // mtd_info as published by the 8.11 driver: NOR flash, program, erase.
    for (offset, value) in [(0, 0xc03), (4, 0x400_0000), (12, 0x1000), (16, 1), (20, 0x100)] {
        let got = if offset == 0 {
            (old.lab.get(old.mtd) & 0xff) | old.lab.get(old.mtd + 4)
        } else {
            old.lab.get(old.mtd + offset + 4)
        };
        assert_eq!(got, value, "stock mtd +{offset}");
    }

    *steer.id.borrow_mut() = VecDeque::from([0xc2, 0x20, 0x1a, 0, 0]);
    let ret = new
        .lab
        .call(new.object.sym("gerda_nor_setup"), &[new.hw]);
    assert_eq!(ret, 0);
    same_trace(&old.setup, &registers(new.lab.take()), "controller setup");
    // A different chip or bus width must be refused before any write cycle.
    for (id, mode) in [([0xc2, 0x20, 0x19, 0, 0], 1), ([0xc2, 0x20, 0x1a, 0, 0], 2)] {
        *steer.id.borrow_mut() = VecDeque::from(id);
        steer.mode.set(mode);
        let ret = new
            .lab
            .call(new.object.sym("gerda_nor_setup"), &[new.hw]);
        assert_eq!(ret as i32, -19);
        assert!(new
            .lab
            .take()
            .iter()
            .all(|e| !matches!(e, Event::Write(off, ..) if [0x10248, 0x10270, 0x102f0].contains(off))));
    }
    steer.mode.set(1);
    new.lab.set(new.hw + 12, 1);

    let data: Vec<u8> = (0..2048u32).map(|i| (i * 7 + (i >> 8)) as u8).collect();
    let mut writes = 0;
    let offsets = [0, 1, 3, 7, 8, 24, 31, 32, 33, 64, 128, 250, 256, 4093];
    let lengths = [1, 5, 8, 9, 31, 32, 33, 40, 64, 255, 256, 257, 300, 1024];
    for (n, &offset) in offsets.iter().enumerate() {
        for (m, &len) in lengths.iter().enumerate() {
            // Every length at every offset, with a changing source alignment.
            let skew = ((n + m) % 4) as u32;
            let to = 0x201_0000 + offset;
            let run = |lab: &mut Lab, call: &dyn Fn(&mut Lab, u32, u32) -> u32| {
                let buffer = lab.alloc(len + 16) + skew;
                lab.write(buffer, &data[..len as usize]);
                let retlen = lab.alloc(4);
                let ret = call(lab, retlen, buffer);
                (ret, lab.get(retlen), registers(lab.take()))
            };
            let mtd = old.mtd;
            let entry = old.symbols.at("mn_nor_write");
            let a = run(&mut old.lab, &|lab, retlen, buffer| {
                lab.call(entry, &[mtd, 0, to, 0, len, retlen, buffer])
            });
            let (entry, hw) = (new.object.sym("gerda_nor_program"), new.hw);
            let b = run(&mut new.lab, &|lab, retlen, buffer| {
                lab.call(entry, &[hw, to, len, retlen, buffer])
            });
            assert_eq!((a.0, a.1), (b.0, b.1), "write {to:#x}+{len}");
            assert_eq!(b.1, len);
            same_trace(&a.2, &b.2, &format!("write {to:#x}+{len} skew {skew}"));
            writes += 1;
        }
    }

    sleeps(&mut old.lab, Some(&old.symbols));
    sleeps(&mut new.lab, None);
    let mut erases = 0;
    for (addr, len) in [
        (0x3bf_0000u32, 0x1000u32),
        (0x201_0000, 0x4000),
        (0x3ff_f000, 0x1000),
        (0, 0x400_0000),
    ] {
        for busy in [0, 1, 3, 9] {
            let instr = old.lab.alloc(128);
            old.lab.set(instr, old.mtd);
            old.lab.set(instr + 8, addr);
            old.lab.set(instr + 16, len);
            old.lab.intercept(
                old.symbols.at("mtd_erase_callback"),
                "mtd_erase_callback",
            );
            old.lab.ignore(&["mtd_erase_callback"]);
            steer.erase_busy.set(busy);
            let entry = old.symbols.at("mn_nor_erase");
            assert_eq!(old.lab.call(entry, &[old.mtd, instr]), 0);
            let a = registers(old.lab.take());
            steer.erase_busy.set(busy);
            let entry = new.object.sym("gerda_nor_erase_range");
            assert_eq!(
                new.lab
                    .call(entry, &[new.hw, addr, len, 0x400_0000, 0x1000]),
                0
            );
            same_trace(&a, &registers(new.lab.take()), &format!("erase {addr:#x}+{len:#x} busy {busy}"));
            erases += 1;
        }
    }
    // The stock loops wait forever. The port must give up.
    steer.erase_busy.set(u32::MAX);
    let entry = new.object.sym("gerda_nor_erase_range");
    let ret = new
        .lab
        .call(entry, &[new.hw, 0, 0x1000, 0x400_0000, 0x1000]);
    assert_eq!(ret as i32, -110);
    println!("Gerda NOR: setup, {writes} program and {erases} erase traces matched the 8.11 driver");
    println!("AVH-GERDA-NOR-PROGRAM-PASS");
}
