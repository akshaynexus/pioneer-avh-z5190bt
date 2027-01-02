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
const HEADER: u32 = APERTURE + 0x3bf8000;
const PHYS: u32 = 0x4000_0000;
const MAGIC: u32 = 0xa55a_5aa5;
const SIZE: u32 = 0x400_0000;
const ID: [u32; 5] = [0xc2, 0x20, 0x1a, 0, 0];
const PARTS: [(&str, u32, u32); 7] = [
    ("kernel", 0, 0xb90000),
    ("rootfs", 0xb90000, 0x1400000),
    ("data", 0x2010000, 0x1ae0000),
    ("log", 0x3af0000, 0x100000),
    ("RWtest", 0x3bf0000, 0x8000),
    ("header", 0x3bf8000, 0x8000),
    ("image", 0x3c00000, 0x400000),
];

// Registers the harness steers: RDID bytes and the number of busy polls.
#[derive(Default)]
struct Steer {
    id: RefCell<VecDeque<u32>>,
    mode: Cell<u32>,
    commands: Cell<(u32, u32)>,
    stall: Cell<(u32, u32, u32)>,
}

impl Steer {
    fn delay(&self, reg: u32, skip: u32, polls: u32) {
        self.stall.set((reg, skip, polls));
    }

    fn busy(&self, addr: u32) -> bool {
        let (reg, skip, left) = self.stall.get();
        if addr != reg || left == 0 {
            return false;
        }
        if skip != 0 {
            self.delay(reg, skip - 1, left);
            return false;
        }
        self.delay(reg, 0, left - 1);
        true
    }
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
            let busy = s.busy(REGS + off);
            match off {
                0x230 => Some(s.mode.get()),
                0x348 => Some(u32::from(!busy) << 4),
                0x34c => Some(u32::from(busy) << 4),
                0x320 => Some(s.id.borrow_mut().pop_front().unwrap_or(0)),
                0x214..=0x220 => Some(u32::from(busy)),
                0x250 => Some(0xa5a0 | u32::from(busy)), // only bits 0..3 matter
                _ => None,
            }
        })),
    );
    let s = steer.clone();
    lab.window(
        PROG,
        0x1000,
        0x20000,
        Some(Box::new(move |off, _, write| {
            (write.is_none() && off == 0xc).then(|| u32::from(s.busy(PROG + off)))
        })),
    );
    let (cmd, cmd4) = steer.commands.get();
    lab.set(REGS + 0x248, cmd);
    lab.set(REGS + 0x270, cmd4);
}

fn registers(events: Vec<Event>) -> Vec<Event> {
    events
        .into_iter()
        .filter(|e| !matches!(e, Event::Call("log" | "mutex_lock" | "mutex_unlock", _)))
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
    lab.cpu.map(APERTURE, SIZE as usize, 3);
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
    at(
        &mut lab,
        "platform_get_resource",
        Box::new(move |_| resource),
    );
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
    *steer.id.borrow_mut() = VecDeque::from(ID);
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
    mtd: u32,
    registration_error: i32,
}

fn port(object: &[u8], steer: &Rc<Steer>) -> Port {
    let mut lab = Lab::new();
    controller(&mut lab, steer);
    let object = lab.load(object);
    lab.ignore(&[
        "__might_sleep",
        "__cond_resched",
        "cond_resched",
        "__mutex_init",
    ]);
    lab.log("mutex_lock", 0, 0);
    lab.log("mutex_unlock", 0, 0);
    lab.cpu.map(APERTURE, SIZE as usize, 3);
    lab.set(APERTURE + 0xb90000, 0x73717368);
    lab.hook("mmiocpy", |c| {
        let (dest, src, len) = (c.arg(0), c.arg(1), c.arg(2));
        assert!(src >= APERTURE && src <= APERTURE + SIZE && len <= APERTURE + SIZE - src);
        c.event(Event::Call("read", vec![src - APERTURE, len]));
        c.write(dest, &c.vec(src, len));
        dest
    });
    let mut now = 0u64;
    lab.hook("ktime_get", move |c| {
        // Accelerate the deadline without changing the object or poll loop.
        now += 250_000_000;
        let high = (now >> 32) as u32;
        // SAFETY: live emulation handle. ARM EABI returns ktime_t in r1:r0.
        assert_eq!(unsafe { uc_reg_write(c.uc, R0 + 1, &high) }, 0);
        now as u32
    });
    sleeps(&mut lab, None);
    Port {
        lab,
        object,
        mtd: 0,
        registration_error: 0,
    }
}

// Supply the pinned DT and platform resources. Run the actual Linux 6 probe
// to obtain its MTD, without guessing any private structure offsets.
fn bind(port: &mut Port, writable: bool, vm: bool) -> i32 {
    bind_mode(port, writable, false, vm)
}

fn bind_mode(port: &mut Port, full: bool, data: bool, vm: bool) -> i32 {
    let writable = full || data;
    let lab = &mut port.lab;
    let windows = [
        (PHYS, SIZE),
        (0x9c041000, 4096),
        (0x9c040a00, 512),
        (0x9c040000, 512),
    ]
    .map(|(base, len)| {
        let res = lab.alloc(64);
        lab.set(res, base);
        lab.set(res + 4, base + len - 1);
        res
    });
    let kind = lab.string("mx66l51235f");
    let labels = PARTS.map(|(label, _, _)| lab.string(label));
    let children = lab.alloc(PARTS.len() as u32 * 64);
    let index = move |node: u32| ((node - children) / 64) as usize;
    lab.hook("of_machine_compatible_match", move |c| {
        match c.cstr(c.get(c.arg(0))).as_str() {
            "panasonic,gerdac-hwe" => 1,
            "arm,vexpress,v2p-ca9" => u32::from(vm),
            _ => 0,
        }
    });
    lab.hook("of_property_read_string", move |c| {
        let s = match c.cstr(c.arg(1)).as_str() {
            "type" => kind,
            "label" => labels[index(c.arg(0))],
            prop => panic!("unexpected string {prop}"),
        };
        c.set(c.arg(2), s);
        0
    });
    lab.hook("of_property_read_variable_u32_array", move |c| {
        let value = match c.cstr(c.arg(1)).as_str() {
            "num-cs" => 2,
            "#address-cells" | "#size-cells" => 1,
            "reg" => {
                let (_, offset, size) = PARTS[index(c.arg(0))];
                c.set(c.arg(2), offset);
                c.set(c.arg(2) + 4, size);
                return 2;
            }
            prop => panic!("unexpected cells {prop}"),
        };
        c.set(c.arg(2), value);
        1
    });
    lab.hook("of_property_count_elems_of_size", move |c| {
        assert_eq!(c.cstr(c.arg(1)), "reg");
        if c.arg(0) == 0 {
            8
        } else {
            2
        }
    });
    lab.hook("of_get_next_child", move |c| match c.arg(1) {
        0 => children,
        p if index(p) + 1 < PARTS.len() => p + 64,
        _ => 0,
    });
    lab.hook("of_node_name_eq", |c| {
        u32::from(c.cstr(c.arg(1)) == "partition")
    });
    lab.hook("of_device_is_available", |_| 1);
    lab.ignore(&["of_find_property", "of_node_put"]);
    lab.hook("platform_get_resource", move |c| windows[c.arg(2) as usize]);
    lab.hook("devm_kmalloc", |c| c.alloc(c.arg(1)));
    lab.hook("devm_ioremap_resource", move |c| {
        assert_eq!(c.arg(1), windows[0]);
        APERTURE
    });
    lab.hook("devm_ioremap", move |c| {
        assert!(writable && !vm);
        assert_eq!((c.arg(1), c.arg(2)), (0x9c041000, 4096));
        REGS
    });
    lab.hook("devm_platform_ioremap_resource", move |c| {
        assert!(writable && !vm);
        assert_eq!(c.arg(1), 2);
        PROG
    });
    lab.hook("dev_err_probe", |c| c.arg(1));
    let registered = lab.alloc(4);
    let error = port.registration_error;
    lab.hook("mtd_device_parse_register", move |c| {
        if error != 0 {
            return error as u32;
        }
        // A writer could start as soon as MTD is published. Poison both
        // model words to catch any further direct aperture access.
        for offset in [0x6000, 0x7000] {
            c.set(HEADER + offset, !c.get(HEADER + offset));
        }
        c.set(registered, c.arg(0));
        0
    });
    lab.write(port.object.sym("writable"), &[u8::from(full)]);
    lab.write(port.object.sym("data_writable"), &[u8::from(data)]);
    let pdev = lab.alloc(2048);
    let result = lab.call(port.object.sym("mn_nor_probe"), &[pdev]) as i32;
    port.mtd = lab.get(registered);
    assert_eq!(port.mtd != 0, result == 0);
    result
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

impl Port {
    fn rw(&mut self, name: &str, addr: u64, len: u32) -> (i32, u32, Vec<Event>) {
        let buf = self.lab.alloc(1024);
        let done = self.lab.alloc(4);
        self.lab.set(done, u32::MAX);
        let args = [
            self.mtd,
            0,
            addr as u32,
            (addr >> 32) as u32,
            len,
            done,
            buf,
        ];
        let rc = self.lab.call(self.object.sym(name), &args);
        (rc as i32, self.lab.get(done), registers(self.lab.take()))
    }

    fn erase(&mut self, addr: u64, len: u64) -> (i32, u64, Vec<Event>) {
        let instr = self.lab.alloc(24);
        for (i, n) in [addr, len, u64::MAX].into_iter().enumerate() {
            self.lab.write(instr + i as u32 * 8, &n.to_le_bytes());
        }
        let rc = self
            .lab
            .call(self.object.sym("mn_erase"), &[self.mtd, instr]);
        let failed = u64::from_le_bytes(self.lab.read(instr + 16, 8).try_into().unwrap());
        (rc as i32, failed, registers(self.lab.take()))
    }
}

// The data mode must match full access above the rootfs partition, and may
// not send a single command, or even take the lock, for anything below it.
fn data_mode(object: &[u8], steer: &Rc<Steer>, full: &mut Port) {
    let mut data = port(object, steer);
    *steer.id.borrow_mut() = VecDeque::from(ID);
    assert_eq!(bind_mode(&mut data, false, true, false), 0);
    data.lab.take();
    const START: u64 = 0x201_0000;
    const EROFS: i32 = -30;
    for (addr, len) in [
        (0, 1),
        (0xb8_ffff, 2),
        (0xb9_0000, 256),
        (START - 1, 1),
        (START - 1, 2),
        (START - 256, 1024),
    ] {
        let (rc, done, events) = data.rw("mn_write", addr, len);
        assert_eq!((rc, done), (EROFS, 0), "write {addr:#x}+{len}");
        assert!(events.is_empty(), "write {addr:#x} reached the controller");
    }
    for (addr, len) in [
        (0, 0x1000),
        (0, u64::from(SIZE)),
        (0xb9_0000, 0x1000),
        (START - 0x1000, 0x1000),
        (START - 0x1000, 0x2000),
    ] {
        let (rc, failed, events) = data.erase(addr, len);
        assert_eq!((rc, failed), (EROFS, addr), "erase {addr:#x}+{len:#x}");
        assert!(events.is_empty(), "erase {addr:#x} reached the controller");
    }
    for (_, offset, size) in PARTS.into_iter().filter(|p| u64::from(p.1) >= START) {
        for addr in [offset, offset + size - 0x1000] {
            let addr = u64::from(addr);
            let (a, b) = (full.erase(addr, 0x1000), data.erase(addr, 0x1000));
            assert_eq!(b.0, 0);
            assert_eq!(a, b, "erase {addr:#x}");
            let a = full.rw("mn_write", addr, 300);
            let b = data.rw("mn_write", addr, 300);
            assert_eq!((b.0, b.1), (0, 300));
            assert_eq!(a, b, "write {addr:#x}");
        }
    }
    let mut vm = port(object, steer);
    assert_eq!(bind_mode(&mut vm, false, true, true), -22);
    println!("AVH-GERDA-NOR-DATA-PASS");
}

fn read_cases(old: &mut Stock, new: &mut Port, rom: &mut Port) {
    let mut reads = 0;
    for (from, len) in [
        (0, 1),
        (1, 257),
        (249, 32),
        (4093, 513),
        (0xb8fff9, 32),
        (0x200fffe, 4099),
        (SIZE - 257, 257),
        (SIZE - 1, 1),
    ] {
        let data: Vec<u8> = (0..len).map(|n| (from ^ n ^ (n >> 8)) as u8).collect();
        for skew in 0..4 {
            let run = |lab: &mut Lab, entry, mtd| {
                let ptr = lab.alloc(len + 16) + 4 + skew;
                let done = lab.alloc(4);
                lab.set(done, u32::MAX);
                lab.write(ptr - 1, &vec![0x9d; len as usize + 2]);
                lab.write(APERTURE + from, &data);
                let rc = lab.call(entry, &[mtd, 0, from, 0, len, done, ptr]);
                assert_eq!((rc, lab.get(done)), (0, len));
                assert_eq!(lab.read(ptr, len), data);
                assert_eq!(lab.read(ptr - 1, 1), [0x9d]);
                assert_eq!(lab.read(ptr + len, 1), [0x9d]);
                lab.take()
            };
            run(&mut old.lab, old.symbols.at("mn_nor_read"), old.mtd);
            let copy = Event::Call("read", vec![from, len]);
            assert_eq!(
                run(&mut new.lab, new.object.sym("mn_read"), new.mtd),
                [
                    Event::Call("mutex_lock", vec![]),
                    copy.clone(),
                    Event::Call("mutex_unlock", vec![])
                ]
            );
            assert_eq!(
                run(&mut rom.lab, rom.object.sym("mn_read"), rom.mtd),
                [copy]
            );
            reads += 1;
        }
    }
    println!("Gerda NOR: {reads} guarded reads matched stock in ROM and writable modes");
    println!("AVH-GERDA-NOR-READ-PASS");
}

fn bounds(dev: &mut Port) {
    let end = u64::from(SIZE);
    for name in ["mn_read", "mn_write"] {
        for (addr, len) in [(0, 0), (end, 0)] {
            assert_eq!(dev.rw(name, addr, len), (0, 0, vec![]));
        }
        for (addr, len) in [
            (0, u32::MAX),
            (end - 1, 2),
            (end, 1),
            (1 << 32, 1),
            (u64::MAX, 1),
        ] {
            assert_eq!(dev.rw(name, addr, len), (-22, 0, vec![]));
        }
    }
    assert_eq!(dev.erase(0, 0), (0, u64::MAX, vec![]));
    for (addr, len) in [
        (1, 4096),
        (0, 4095),
        (end - 4096, 8192),
        (4096, end),
        (1 << 32, 4096),
        (0, 1 << 32),
        (u64::MAX - 4095, 4096),
    ] {
        assert_eq!(dev.erase(addr, len), (-22, u64::MAX, vec![]));
    }
}

fn blocked(dev: &mut Port) {
    let passive = |trace: &[Event]| {
        assert!(!trace.is_empty());
        assert!(trace.iter().all(|e| matches!(e, Event::Read(..))));
    };
    for name in ["mn_read", "mn_write"] {
        let (rc, count, trace) = dev.rw(name, 0, 8);
        assert_eq!((rc, count), (-16, 0));
        passive(&trace);
    }
    let (rc, failed, trace) = dev.erase(0, 4096);
    assert_eq!((rc, failed), (-16, u64::MAX));
    passive(&trace);
}

fn recover(dev: &mut Port, steer: &Steer) {
    steer.delay(0, 0, 0);
    let (rc, count, trace) = dev.rw("mn_read", 7, 11);
    assert_eq!((rc, count), (0, 11));
    let copy = Event::Call("read", vec![7, 11]);
    let commands: Vec<_> = trace
        .into_iter()
        .filter(|e| !matches!(e, Event::Read(..)))
        .collect();
    // Disable once, only after idle and before the first aperture access.
    assert_eq!(
        commands,
        [
            Event::Write(0x1029c, 4, 4),
            Event::Write(0x102f0, 4, 1),
            copy.clone()
        ]
    );
    assert_eq!(dev.rw("mn_read", 7, 11), (0, 11, vec![copy]));
    let (rc, count, _) = dev.rw("mn_write", u64::from(SIZE) - 1, 1);
    assert_eq!((rc, count), (0, 1));
}

fn recovery_cases(dev: &mut Port, object: &[u8], steer: &Rc<Steer>) {
    for (reg, skip) in [(REGS + 0x348, 0), (REGS + 0x34c, 0), (REGS + 0x34c, 5)] {
        *steer.id.borrow_mut() = VecDeque::from(ID);
        steer.delay(reg, skip, u32::MAX);
        let mut bad = port(object, steer);
        assert_eq!(bind(&mut bad, true, false), -110);
        let trace = bad.lab.take();
        assert_eq!(trace.last(), Some(&Event::Write(0x10348, 4, 0)));
        assert!(trace.iter().any(|e| matches!(e, Event::Call("usleep", _))));
        assert!(trace
            .iter()
            .all(|e| !matches!(e, Event::Write(off, ..) if *off < 0x10300)));
    }
    // A failed burst contributes no bytes, even when earlier bursts
    // completed. Exercise the start register and the secondary status wait.
    for (reg, skip, addr, done) in [
        (PROG + 0xc, 0, 0, 0),
        (REGS + 0x250, 1, 0, 256),
        (PROG + 0xc, 1, 1, 7),
        (REGS + 0x250, 2, 0, 512),
    ] {
        steer.delay(reg, skip, u32::MAX);
        let (rc, count, trace) = dev.rw("mn_write", addr, 513);
        assert_eq!((rc, count), (-110, done));
        let starts = trace
            .iter()
            .filter(|e| **e == Event::Write(0x2000c, 4, 1))
            .count();
        assert_eq!(starts, skip as usize + 1);
        assert!(!trace.contains(&Event::Write(0x1029c, 4, 4)));
        assert!(trace.iter().any(|e| matches!(e, Event::Call("usleep", _))));
        blocked(dev);
        // The program latch can become idle before the flash controller.
        steer.delay(REGS + 0x250, 0, u32::MAX);
        blocked(dev);
        recover(dev, steer);
    }
    for (reg, skip, len, failed) in [
        (REGS + 0x21c, 1, 3 * 4096, 4096),
        (REGS + 0x214, 0, u64::from(SIZE), u64::MAX),
    ] {
        steer.delay(reg, skip, u32::MAX);
        let (rc, addr, trace) = dev.erase(0, len);
        assert_eq!((rc, addr), (-110, failed));
        let disables = trace
            .iter()
            .filter(|e| **e == Event::Write(0x1029c, 4, 4))
            .count();
        assert_eq!(disables, skip as usize);
        blocked(dev);
        recover(dev, steer);
    }
    println!("AVH-GERDA-NOR-RECOVERY-PASS");
}

fn main() {
    let args: Vec<_> = std::env::args_os().collect();
    let image = stock_image::uncompress(&std::fs::read(&args[1]).unwrap());
    let object = std::fs::read(&args[2]).unwrap();
    let steer = Rc::new(Steer::default());

    // Stock reads two partition-relative words. The rebuilt console
    // and USB hooks must honor the flags independently, including unset.
    let mut policy = port(&object, &steer);
    policy.registration_error = -5;
    policy.lab.set(HEADER + 0x6000, MAGIC);
    assert_eq!(bind(&mut policy, false, false), -5);
    let console = policy.object.sym("gerda_console_allowed");
    let external = policy.object.sym("gerda_external_hub_allowed");
    assert_eq!(policy.lab.call(console, &[]), 1);
    assert_eq!(policy.lab.call(external, &[]), 0);
    for (debug, hub) in [(false, false), (true, false), (false, true), (true, true)] {
        // Independently exercise each preconfigured and stale erase opcode.
        steer
            .commands
            .set((if debug { 0x20 } else { 0 }, if hub { 0x21 } else { 0 }));
        steer.delay(REGS + 0x34c, 3, 2);
        let expected = stock(&image, &steer, debug, hub).setup;
        let mut dev = port(&object, &steer);
        dev.lab
            .set(HEADER + 0x7000, if debug { MAGIC } else { !MAGIC });
        dev.lab
            .set(HEADER + 0x6000, if hub { MAGIC } else { !MAGIC });
        *steer.id.borrow_mut() = VecDeque::from(ID);
        steer.delay(REGS + 0x34c, 3, 2);
        assert_eq!(bind(&mut dev, true, false), 0);
        same_trace(
            &expected,
            &registers(dev.lab.take()),
            "preconfigured controller",
        );
        assert_eq!(
            dev.lab.call(dev.object.sym("gerda_console_allowed"), &[]),
            u32::from(debug)
        );
        assert_eq!(
            dev.lab
                .call(dev.object.sym("gerda_external_hub_allowed"), &[]),
            u32::from(hub)
        );
    }
    println!("AVH-GERDA-NOR-POLICY-PASS");
    steer.commands.set((0, 0));
    let mut old = stock(&image, &steer, true, true);
    let mut new = port(&object, &steer);

    // mtd_info as published by the 8.11 driver: NOR flash, program, erase.
    for (offset, value) in [
        (0, 0xc03),
        (4, 0x400_0000),
        (12, 0x1000),
        (16, 1),
        (20, 0x100),
    ] {
        let got = if offset == 0 {
            (old.lab.get(old.mtd) & 0xff) | old.lab.get(old.mtd + 4)
        } else {
            old.lab.get(old.mtd + offset + 4)
        };
        assert_eq!(got, value, "stock mtd +{offset}");
    }

    *steer.id.borrow_mut() = VecDeque::from(ID);
    assert_eq!(bind(&mut new, true, false), 0);
    same_trace(&old.setup, &registers(new.lab.take()), "controller setup");
    // A different chip or bus width must be refused before any write cycle.
    for (id, mode) in [
        ([0xc2, 0x20, 0x19, 0, 0], 1),
        (ID, 2),
        (ID, 0),
        (ID, u32::MAX),
    ] {
        let mut bad = port(&object, &steer);
        *steer.id.borrow_mut() = VecDeque::from(id);
        steer.mode.set(mode);
        assert_eq!(bind(&mut bad, true, false), -19);
        assert!(bad.lab.take().iter().all(
            |e| !matches!(e, Event::Write(off, ..) if [0x10248, 0x10270, 0x102f0].contains(off))
        ));
    }
    steer.mode.set(1);
    let mut vm = port(&object, &steer);
    assert_eq!(bind(&mut vm, true, true), -22);
    assert!(vm.lab.take().is_empty());
    let mut rom = port(&object, &steer);
    assert_eq!(bind(&mut rom, false, false), 0);
    assert!(rom.lab.take().is_empty());
    read_cases(&mut old, &mut new, &mut rom);
    bounds(&mut new);
    data_mode(&object, &steer, &mut new);

    let data: Vec<u8> = (0..2048u32).map(|i| (i * 7 + (i >> 8)) as u8).collect();
    let mut writes = 0;
    let offsets = [0, 1, 3, 7, 8, 24, 31, 32, 33, 64, 128, 250, 256, 4093];
    let lengths = [1, 5, 8, 9, 31, 32, 33, 40, 64, 255, 256, 257, 300, 1024];
    for (n, &offset) in offsets.iter().enumerate() {
        for (m, &len) in lengths.iter().enumerate() {
            // Every length at every offset, with a changing source alignment.
            let skew = ((n + m) % 4) as u32;
            let to = 0x201_0000 + offset;
            let reg = if n % 2 == 0 { PROG + 0xc } else { REGS + 0x250 };
            let run = |lab: &mut Lab, call: &dyn Fn(&mut Lab, u32, u32) -> u32| {
                steer.delay(reg, 0, (m % 8) as u32);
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
            let (entry, mtd) = (new.object.sym("mn_write"), new.mtd);
            let b = run(&mut new.lab, &|lab, retlen, buffer| {
                lab.call(entry, &[mtd, 0, to, 0, len, retlen, buffer])
            });
            assert_eq!((a.0, a.1), (b.0, b.1), "write {to:#x}+{len}");
            assert_eq!(b.1, len);
            same_trace(&a.2, &b.2, &format!("write {to:#x}+{len} skew {skew}"));
            writes += 1;
        }
    }

    sleeps(&mut old.lab, Some(&old.symbols));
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
            old.lab
                .intercept(old.symbols.at("mtd_erase_callback"), "mtd_erase_callback");
            old.lab.ignore(&["mtd_erase_callback"]);
            let reg = REGS + if len == SIZE { 0x214 } else { 0x21c };
            steer.delay(reg, 0, busy);
            let entry = old.symbols.at("mn_nor_erase");
            assert_eq!(old.lab.call(entry, &[old.mtd, instr]), 0);
            let a = registers(old.lab.take());
            steer.delay(reg, 0, busy);
            let (rc, failed, b) = new.erase(addr.into(), len.into());
            assert_eq!((rc, failed), (0, u64::MAX));
            same_trace(&a, &b, &format!("erase {addr:#x}+{len:#x} busy {busy}"));
            erases += 1;
        }
    }
    println!(
        "Gerda NOR: setup, {writes} program and {erases} erase traces matched the 8.11 driver"
    );
    println!("AVH-GERDA-NOR-PROGRAM-PASS");
    recovery_cases(&mut new, &object, &steer);
}
