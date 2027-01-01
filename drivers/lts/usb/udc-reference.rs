// SPDX-License-Identifier: GPL-2.0-only
//! Stock 8.11 controller code executed with synthetic register pages only.
#![allow(dead_code)]
include!("../../../tools/arm_cpu.rs");
use std::cell::RefCell;
#[path = "board-reference.rs"]
mod board;
#[path = "irq-reference.rs"]
mod irq;
#[path = "iap2-reference.rs"]
mod iap2;
#[path = "ncm-reference.rs"]
mod ncm;
#[path = "uac2-reference.rs"]
mod uac2;
const BASE: u32 = 0x100000;
const DEV: u32 = 0x200000;
const REG: u32 = 0x210000;
const DMA: u32 = 0x220000;
const DRIVER: u32 = 0x230000;
const DESC: u32 = 0x250000;
const REQ: u32 = 0x260000;
const BUF: u32 = 0x261000;
const RET: u32 = 0x1f0000;

fn call(c: &Cpu, off: u32, a: u32, b: u32, d: u32) -> i32 {
    c.set(R0, a);
    c.set(R0 + 1, b);
    c.set(R0 + 2, d);
    c.set(SP, 0x27f000);
    c.set(LR, STOP);
    let rc = unsafe { uc_emu_start(c.0, (BASE + off).into(), STOP.into(), 0, 50000) };
    assert_eq!(
        (rc, c.reg(PC)),
        (0, STOP),
        "stock entry {off:x}, PC {:x}",
        c.reg(PC)
    );
    c.reg(R0) as i32
}

fn put(c: &Cpu, a: u32, v: u32) {
    c.write(a, &v.to_le_bytes());
}
fn ep(i: u32) -> u32 {
    DEV + 0x120 + i * 0x44
}
fn desc(i: u32) -> u32 {
    DESC + 8 * i
}
fn configure(c: &Cpu, i: u32, speed: u32, addr: u8, typ: u8, packet: u16) -> i32 {
    put(c, DEV + 0x20, speed);
    put(c, ep(i) + 0x34, 0);
    put(c, ep(i) + 0x40, i);
    c.write(
        desc(i),
        &[7, 5, addr, typ, packet as u8, (packet >> 8) as u8, 1],
    );
    call(c, 0x2698, ep(i), desc(i), 0)
}
#[derive(Default)]
struct Bus {
    setup: [u16; 4],
    pos: usize,
    rx: Vec<u8>,
    tx: Vec<u8>,
    layout: Vec<(u32, u32, u32)>,
    delegated: bool,
    trace: Vec<u8>,
    delay: [u32; 2],
    polls: [u32; 2],
    drained: [u32; 2],
}
fn emulate(c: &Cpu, pc: u32, b: &mut Bus) {
    match pc - BASE {
        // Record each actual write to the interrupt status word and each
        // callback in instruction order. The handler only reads status once.
        0x4640 | 0x4684 | 0x46e0 | 0x4748 | 0x477c | 0x4860 | 0x4890 | 0x48c0 | 0x48f0 | 0x4920
        | 0x4950 | 0x4980 | 0x49b0 => {
            assert_eq!(c.reg(R0 + 3), REG);
            let ack = c.reg(R0 + 2);
            assert!(ack.is_power_of_two() && ack <= 0x8000);
            b.trace.push(1 + ack.trailing_zeros() as u8);
        }
        0x46ec => assert_eq!(c.reg(R0 + 1), 8), // USB_STATE_SUSPENDED
        0x46b0 => b.trace.push(17),             // resume
        0x4718 => b.trace.push(18),             // suspend
        0x3774 => b.trace.push(19),             // disconnect
        0x2d3c => b.trace.push(20),             // request completion
        // Hold each reset bit high for a programmable number of polls.
        0x5fc | 0x644 => {
            let i = usize::from(pc - BASE == 0x644);
            assert_eq!(c.reg(R0 + 3), REG);
            assert_eq!(c.reg(R0 + 2), 0x10);
            b.polls[i] = 0;
            b.drained[i] = 0;
        }
        0x600 | 0x648 => {
            let i = usize::from(pc - BASE == 0x648);
            let reg = REG + 0x80 + 16 * i as u32;
            assert_eq!(c.get(reg), 0x10);
            b.polls[i] += 1;
            if b.polls[i] > b.delay[i] {
                put(c, reg, 0);
            }
        }
        0x7e4 | 0x854 => {
            let i = usize::from(pc - BASE == 0x854);
            assert_eq!(c.reg(R0 + 3), REG);
            b.drained[i] += 1;
        }
        0x744 => b
            .layout
            .push((c.get(REG + 0x1c), c.get(REG + 0x60), c.get(REG + 0x64))),
        0x5ca0 => {
            put(c, REG + 0xc0, b.setup[b.pos].into());
            b.pos += 1;
        }
        0x5d54 => b.delegated = true,
        0x2e34 | 0x58d4 => {
            let bytes = [b.rx[b.pos], *b.rx.get(b.pos + 1).unwrap_or(&0)];
            put(c, c.reg(R0 + 12), u16::from_le_bytes(bytes).into());
            b.pos += 2;
        }
        0x5388 | 0x56d8 => b.tx.extend((c.reg(R0 + 8) as u16).to_le_bytes()),
        0x5658 | 0x572c => b.tx.push(c.reg(R0 + 5) as u8),
        0x3ae8 | 0x3e04 => {
            let src = if pc - BASE == 0x3ae8 { 7 } else { 6 };
            b.tx.extend((c.reg(R0 + src) as u16).to_le_bytes());
        }
        0x3b38 | 0x3e50 => b.tx.push(c.reg(R0 + 8) as u8),
        // The stock driver polls the source pointer. Emulate a completed
        // aligned copy into the FIFO. No physical address is mapped.
        0x3d38 | 0x55d8 => {
            let n = c.get(DMA + 0x28);
            let src = c.get(DMA + 0x20);
            assert_eq!(n % 8, 0);
            assert!(n <= 1024);
            assert_eq!(
                c.get(DMA + 0x24),
                REG + c.get(ep(if pc - BASE == 0x55d8 { 0 } else { 2 }) + 0x3c)
            );
            let addr = src.wrapping_sub(0x81000000);
            assert!((BUF..=BUF + 1024).contains(&addr));
            for i in (0..n).step_by(4) {
                b.tx.extend(c.get(addr + i).to_le_bytes());
            }
            put(c, DMA + 0x20, src + n);
        }
        _ => (),
    }
}

fn init(c: &Cpu, b: &RefCell<Bus>) {
    put(c, DEV + 0x3a4, REG);
    put(c, DEV + 0x3b4, DMA);
    put(c, DEV + 0x3b8, REG);
    put(c, DEV + 0x384, DRIVER);
    put(c, DRIVER + 0x10, RET + 4);
    put(c, REG + 8, 0xffffffff);
    call(c, 0x538, DEV, 0, 0);
    assert_eq!(c.get(DEV + 0x14), ep(0));
    assert_eq!(c.get(ep(0) + 0x14), 0x00400040);
    assert_eq!(c.get(REG + 8), 0xfffffe01);
    println!("static const struct layout_case layout[] __initconst = {{");
    assert_eq!(b.borrow().layout.len(), 8);
    for &(i, size, start) in &b.borrow().layout {
        println!(
            "{{{i},{size},{start},{},{}}},",
            c.get(ep(i) + 0x3c),
            c.get(ep(i) + 0x40) >> 24 & 1
        );
    }
    println!("}};");
    println!("static const struct resource_case resources[] __initconst = {{");
    for i in 0..12 {
        let p = 0x1101c0 + 28 * i;
        println!("{{{}u,{}u,{}}},", c.get(p), c.get(p + 4), c.get(p + 12));
    }
    println!("}};");
    call(c, 0x28, DEV, 0, 0);
    assert_eq!((c.get(REG), c.get(REG + 8)), (1, 0x1001));
    println!("static const struct frame_case frames[] __initconst = {{");
    for i in 0u32..64 {
        let x = i.wrapping_mul(104729);
        put(c, REG + 0x14, x);
        println!("{{{x}u,{}}},", call(c, 0x880, DEV, 0, 0));
    }
    println!("}};");
}
fn endpoints(c: &Cpu) {
    println!("static const struct enable_case enables[] __initconst = {{");
    for i in 1..=8 {
        for speed in [0, 2, 3] {
            for addr in [i as u8, 0x80 | i as u8] {
                for typ in [1, 2, 3] {
                    for max in [7, 8, 63, 64, 65, 511, 512, 513, 1024] {
                        put(c, REG + 0x40, 0);
                        put(c, REG + 0x48, 0);
                        put(c, REG + 0x4c, 0);
                        let rc = configure(c, i, speed, addr, typ, max);
                        println!(
                            "{{{speed},{addr},{typ},{max},{rc},{},{},{}}},",
                            c.get(REG + 0x40),
                            c.get(REG + 0x48),
                            c.get(REG + 0x4c)
                        );
                    }
                }
            }
        }
    }
    println!("}};");
    println!("static const struct halt_case halts[] __initconst = {{");
    for i in 1..=8 {
        for addr in [i as u8, 0x80 | i as u8] {
            for typ in [1, 2, 3] {
                for status in [0, 1, 2, 0x11] {
                    assert_eq!(configure(c, i, 3, addr, typ, 512), 0);
                    let csr = REG + c.get(ep(i) + 0x38);
                    put(c, csr, status);
                    put(c, REG + 0x50, 17 * i);
                    let avail = call(c, 0xdb8, ep(i), 0, 0);
                    let rc = call(c, 0x8c8, ep(i), 1, 1);
                    let wedged = c.get(csr);
                    let flags = c.get(ep(i) + 0x42) & 0x30;
                    let clear = call(c, 0xd80, ep(i), 0, 0);
                    let resumed = c.get(csr);
                    call(c, 0x2594, ep(i), 0, 0);
                    println!("{{{addr},{typ},{status},{avail},{rc},{wedged},{flags},{clear},{resumed},{}}},",c.get(csr));
                }
            }
        }
    }
    println!("}};");
}

fn control(c: &Cpu, b: &RefCell<Bus>) {
    println!("static const struct setup_case setups[] __initconst = {{");
    for high in [0, 1] {
        for state in [0, 1, 2, 3] {
            for req in [
                [0x80, 0, 0, 2],
                [0x81, 0, 1, 2],
                [0x82, 0, 0, 2],
                [0x82, 0, 1, 2],
                [0x82, 0, 0x82, 2],
                [0x82, 0, 0x83, 2],
                [0x82, 0, 1, 3],
                [0x300, 1, 0, 0],
                [0x302, 0, 1, 0],
                [0x102, 0, 0x82, 0],
                [0x500, 0, 0, 0],
                [0x500, 127, 0, 0],
                [0x500, 42, 0, 0],
                [0x680, 0x100, 0, 18],
                [0x900, 1, 0, 0],
                [0x55c0, 1, 2, 3],
            ] {
                assert_eq!(configure(c, 1, 3, 1, 2, 512), 0);
                assert_eq!(configure(c, 2, 3, 0x82, 2, 512), 0);
                for i in 3..=8 {
                    put(c, ep(i) + 0x34, 0);
                }
                put(c, DEV + 0x20, 0);
                put(c, DEV + 0x388, (state & 2) << 10);
                call(c, 0x0c, DEV, state & 1, 0);
                put(c, REG, high << 5);
                put(c, REG + 0x10, 0);
                put(c, REG + 0x18, 1);
                put(c, REG + 0x48, 0x10 * (state & 1));
                put(c, REG + 0x4c, 0x10 * ((state >> 1) & 1));
                put(c, REG + 0x50, 8);
                {
                    let mut bus = b.borrow_mut();
                    bus.setup = req;
                    bus.pos = 0;
                    bus.delegated = false;
                }
                put(c, REG + 4, 1);
                put(c, REG + 8, 0x1001);
                b.borrow_mut().trace.clear();
                assert_eq!(call(c, 0x45e8, 0, DEV, 0), 1);
                assert_eq!(b.borrow().trace, [1]);
                assert_eq!(b.borrow().pos, 4);
                println!(
                    "{{{high},{state},{{{},{},{},{}}},{},{},{},{},{},{},{},{}}},",
                    req[0],
                    req[1],
                    req[2],
                    req[3],
                    c.get(DEV + 0x20),
                    c.get(REG + 0x18),
                    c.get(REG + 0x10),
                    c.get(DEV + 0x388) & 0xff,
                    c.get(REG + 0xc0),
                    c.get(REG + 0x48),
                    c.get(REG + 0x4c),
                    b.borrow().delegated as u32
                );
            }
        }
    }
    println!("}};");
}
fn packets(c: &Cpu, b: &RefCell<Bus>) {
    println!("static const struct packet_case packets[] __initconst = {{");
    let data: Vec<u8> = (0..1024).map(|i| (i * 13 + 21) as u8).collect();
    // The legacy UAC2 profile uses a 192-byte adaptive endpoint at both
    // speeds. Stereo S16_LE sends 44, 45 or 48 sample pairs per interval.
    for (speed, typ, max) in [(2, 2, 64u16), (3, 2, 512), (2, 9, 192), (3, 9, 192)] {
        let adaptive = typ == 9;
        for tx in [false, true] {
            let i = if tx { 2 } else { 1 };
            let lengths: &[u32] = if adaptive {
                &[0, 4, 176, 180, 192]
            } else {
                &[
                    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 15, 16, 63, 64, 65, 127, 511, 512, 513, 1024,
                ]
            };
            for &n in lengths {
                if !tx && n > max as u32 {
                    continue;
                }
                for cap in if !tx && adaptive {
                    vec![max.into()]
                } else if tx {
                    vec![n]
                } else {
                    vec![n, n.saturating_sub(1), n + 1]
                } {
                    for zero in 0..=u32::from(!adaptive) {
                        assert_eq!(
                            configure(c, i, speed, if tx { 0x82 } else { 1 }, typ, max),
                            0
                        );
                        let csr = REG + c.get(ep(i) + 0x38);
                        put(c, csr, (!tx) as u32);
                        put(c, REG + 8, 0x11ff);
                        put(c, REG + 0x50, n);
                        put(c, REQ, BUF);
                        put(c, REQ + 4, cap);
                        put(c, REQ + 0x1a, zero << 1);
                        put(c, REQ + 0x1c, RET);
                        put(c, REQ + 0x2c, (-115i32) as u32);
                        put(c, REQ + 0x30, 0);
                        for off in [0, 4] {
                            put(c, ep(i) + 0x2c + off, REQ + 0x34);
                            put(c, REQ + 0x34 + off, ep(i) + 0x2c);
                        }
                        {
                            let mut bus = b.borrow_mut();
                            bus.pos = 0;
                            bus.rx = data[..n as usize].to_vec();
                            bus.tx.clear();
                        }
                        c.write(BUF, if tx { &data } else { &[0xa5; 1028] });
                        let done = call(c, if tx { 0x39e0 } else { 0x2d94 }, ep(i), REQ, 0);
                        let actual = c.get(REQ + 0x30) as usize;
                        if tx {
                            assert_eq!(b.borrow().tx, data[..actual]);
                        } else {
                            let mut bytes = [0; 1028];
                            assert_eq!(
                                unsafe {
                                    uc_mem_read(c.0, BUF.into(), bytes.as_mut_ptr(), bytes.len())
                                },
                                0
                            );
                            assert_eq!(bytes[..actual], data[..actual]);
                            assert!(bytes[actual..].iter().all(|b| *b == 0xa5));
                        }
                        println!(
                            "{{{speed},{typ},{max},{},{n},{cap},{zero},{done},{actual},{},{},{}}},",
                            tx as u32,
                            c.get(REQ + 0x2c) as i32,
                            c.get(csr),
                            c.get(REG + 8)
                        );
                    }
                }
            }
        }
    }
    println!("}};");
}

fn main() {
    let c = Cpu::new(false);
    let dir = std::path::PathBuf::from(std::env::args().nth(1).unwrap());
    uac2::clock_requests(&dir);
    ncm::requests(&dir);
    iap2::packets(&dir);
    for (addr, name) in [(BASE, "text"), (0x110000, "rodata"), (0x120000, "data")] {
        c.load(addr, &std::fs::read(dir.join(name)).unwrap());
    }
    c.map(0x130000, 4096, 3);
    c.map(DEV, 0x80000, 3);
    // Lock, printk and completion callbacks return directly. The synthetic
    // gadget setup callback declines unsupported requests with -EOPNOTSUPP.
    c.load(
        RET,
        &[0xe12fff1eu32, 0xe3e0005e, 0xe12fff1e]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>(),
    );
    board::vectors(&c, &dir);
    let b = RefCell::new(Bus::default());
    c.with_code_hook(
        BASE,
        BASE + 0x6574,
        |pc| emulate(&c, pc, &mut b.borrow_mut()),
        || {
            init(&c, &b);
            irq::vectors(&c, &b);
            endpoints(&c);
            control(&c, &b);
            packets(&c, &b);
            ep0_packets(&c, &b);
        },
    );
}

fn ep0_packets(c: &Cpu, b: &RefCell<Bus>) {
    println!("static const struct ep0_case ep0_data[] __initconst = {{");
    let data: Vec<u8> = (0..256).map(|i| (i * 13 + 21) as u8).collect();
    for tx in [false, true] {
        for n in [0u32, 1, 2, 3, 7, 8, 9, 10, 15, 18, 63, 64, 65, 127, 128] {
            for zero in [0, 1] {
                for abort in [false, true] {
                    if abort && n != 128 && n != 0 {
                        continue;
                    }
                    put(c, ep(0) + 0x40, (tx as u32) << 22);
                    put(c, DEV + 0x11c, 0);
                    put(c, REG + 8, 0x1001);
                    put(c, REG + 0x18, if tx { 0 } else { 1 });
                    put(c, REQ, BUF);
                    put(c, REQ + 4, n);
                    put(c, REQ + 0x1a, zero << 1);
                    put(c, REQ + 0x1c, RET);
                    for off in [0, 4] {
                        put(c, ep(0) + 0x2c + off, ep(0) + 0x2c);
                        put(c, REQ + 0x34 + off, REQ + 0x34);
                    }
                    {
                        let mut bus = b.borrow_mut();
                        bus.pos = 0;
                        bus.rx = data.clone();
                        bus.tx.clear();
                    }
                    c.write(BUF, if tx { &data } else { &[0xa5; 256] });
                    let mut events = vec![];
                    for step in 0..4 {
                        let state = c.get(DEV + 0x11c);
                        let mask = if step == 0 {
                            (!tx) as u32
                        } else if abort {
                            0x40
                        } else if state == 0 {
                            0x200
                        } else if tx {
                            0
                        } else {
                            1
                        };
                        put(c, REG + 0x18, mask);
                        let sent = if step == 0 { 0 } else { c.get(REQ + 0x30) };
                        put(c, REG + 0x50, (n - sent).min(64));
                        if step == 0 {
                            // panasonic_queue invokes the first EP0 kick itself.
                            assert_eq!(call(c, 0x4044, ep(0), REQ, 0), 0);
                        } else {
                            put(c, REG + 4, 1);
                            assert_eq!(call(c, 0x45e8, 0, DEV, 0), 1);
                        }
                        let actual = c.get(REQ + 0x30) as usize;
                        let csr = c.get(REG + 0x18);
                        let next = c.get(DEV + 0x11c);
                        let status = c.get(REQ + 0x2c) as i32;
                        if tx {
                            assert_eq!(b.borrow().tx, data[..actual]);
                        } else {
                            let mut bytes = [0; 256];
                            assert_eq!(
                                unsafe {
                                    uc_mem_read(c.0, BUF.into(), bytes.as_mut_ptr(), bytes.len())
                                },
                                0
                            );
                            assert_eq!(bytes[..actual], data[..actual]);
                            assert!(bytes[actual..].iter().all(|b| *b == 0xa5));
                        }
                        events.push(format!("{{{mask},{actual},{csr},{next},{status}}}"));
                        if next == 0 && status != -115 {
                            break;
                        }
                    }
                    assert_eq!(c.get(ep(0) + 0x2c), ep(0) + 0x2c);
                    println!(
                        "{{{},{n},{zero},{},{{{}}}}},",
                        tx as u32,
                        events.len(),
                        events.join(",")
                    );
                }
            }
        }
    }
    println!("}};");
}
