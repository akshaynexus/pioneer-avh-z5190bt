// SPDX-License-Identifier: GPL-2.0-only
// Run the 8.11 gerdac_smsc911x_ops against the bridge operations compiled into
// the port's smsc911x object, on one register model. No chip is touched.
#![allow(dead_code, private_interfaces)] // shared lab helpers
include!("../../../tools/arm_cpu.rs");
include!("../difflab.rs");
#[path = "../stock_image.rs"]
mod stock_image;

use std::cell::RefCell as Cells;
use std::collections::VecDeque;

const REGS: u32 = 0x2000_0000;
const DIR: u32 = 0x130;
const ADDR: u32 = 0x134;
const RDATA: u32 = 0x140;
const START: u32 = 0x148;
const STOCK_OPS: u32 = 0xc046_f218;
const ARM_DELAY_OPS: u32 = 0xc05d_cc44;
// UDELAY_MULT at HZ=250. The shift grew from 30 to 31 after 3.14.
const STOCK_UDELAY: u32 = 268_435;
const PORT_UDELAY: u32 = 536_870;

// Busy polls for each started transfer. Data depends on the addressed half
// and the number of transfers started, so lost or swapped reads show up.
#[derive(Default)]
struct Bridge {
    plan: VecDeque<u32>,
    busy: u32,
    address: u32,
    starts: u32,
}

#[derive(Clone, Copy)]
enum Op {
    Read(u32),
    Write(u32, u32),
    Rx(u32),
    Tx(u32),
}

struct Side {
    lab: Lab,
    ops: [u32; 4],
    pdata: u32,
    bridge: Rc<Cells<Bridge>>,
}

fn bridge(lab: &mut Lab) -> Rc<Cells<Bridge>> {
    let state = Rc::new(Cells::new(Bridge::default()));
    let s = state.clone();
    lab.window(
        REGS,
        0x1000,
        0,
        Some(Box::new(move |off, _, write| {
            let mut b = s.borrow_mut();
            match (off, write) {
                (ADDR, Some(value)) => {
                    b.address = value;
                    None
                }
                (START, Some(_)) => {
                    b.starts += 1;
                    b.busy = b.plan.pop_front().unwrap_or(0);
                    None
                }
                (START, None) => {
                    let busy = u32::from(b.busy != 0);
                    b.busy = b.busy.saturating_sub(1);
                    Some(busy)
                }
                (RDATA, None) => Some((0x1100 * b.starts + b.address) & 0xffff),
                _ => None,
            }
        })),
    );
    state
}

fn side(mut lab: Lab, ops: [u32; 4]) -> Side {
    let bridge = bridge(&mut lab);
    let pdata = lab.alloc(0x1000);
    lab.set(pdata, REGS); // ioaddr is the first member in both layouts
    Side {
        lab,
        ops,
        pdata,
        bridge,
    }
}

fn locks(lab: &mut Lab) {
    lab.log("_raw_spin_lock_irqsave", 0, 0);
    lab.log("_raw_spin_unlock_irqrestore", 0, 0);
}

// Log const_udelay() arguments as microseconds.
fn delay(lab: &mut Lab, mult: u32) {
    lab.hook("udelay", move |c| {
        let scaled = c.arg(0);
        assert_eq!(scaled % mult, 0, "unexpected delay constant");
        c.event(Event::Call("udelay", vec![scaled / mult]));
        0
    });
}

fn stock(image: &[u8]) -> Side {
    let symbols = Symbols::of(image);
    let mut lab = Lab::new();
    lab.kernel(image);
    locks(&mut lab);
    for name in ["_raw_spin_lock_irqsave", "_raw_spin_unlock_irqrestore"] {
        lab.intercept(symbols.at(name), name);
    }
    // outer_cache.sync is zero in this image's BSS, so writel calls nothing.
    delay(&mut lab, STOCK_UDELAY);
    let udelay = lab.get(ARM_DELAY_OPS + 4);
    lab.intercept(udelay, "udelay");
    let ops = std::array::from_fn(|i| lab.get(STOCK_OPS + 4 * i as u32));
    for (op, name) in ops.iter().zip(["reg_read", "reg_write", "rx_readfifo", "tx_writefifo"]) {
        assert_eq!(*op, symbols.at(&format!("gerdac_smsc911x_{name}")));
    }
    let side = side(lab, ops);
    side.lab.set(side.pdata + 0x14, 1); // SMSC911X_USE_16BIT
    side
}

fn port(object: &[u8]) -> Side {
    let mut lab = Lab::new();
    locks(&mut lab);
    delay(&mut lab, PORT_UDELAY);
    let udelay = lab.external("udelay");
    let delay_ops = lab.external("arm_delay_ops");
    let object = lab.load(object);
    lab.set(delay_ops + 4, udelay); // arm_delay_ops.const_udelay
    let table = object.sym("gerda_smsc911x_ops");
    let ops = std::array::from_fn(|i| lab.get(table + 4 * i as u32));
    side(lab, ops)
}

impl Side {
    // Return value or FIFO words, and the register/delay/lock trace.
    fn run(&mut self, op: Op, plan: &[u32]) -> (Vec<u32>, Vec<Event>) {
        *self.bridge.borrow_mut() = Bridge {
            plan: plan.iter().copied().collect(),
            ..Bridge::default()
        };
        let buf = self.lab.alloc(64);
        let result = match op {
            Op::Read(reg) => vec![self.lab.call(self.ops[0], &[self.pdata, reg])],
            Op::Write(reg, val) => {
                self.lab.call(self.ops[1], &[self.pdata, reg, val]);
                vec![]
            }
            Op::Rx(words) => {
                self.lab.call(self.ops[2], &[self.pdata, buf, words]);
                (0..=words).map(|i| self.lab.get(buf + 4 * i)).collect()
            }
            Op::Tx(words) => {
                for i in 0..words {
                    self.lab.set(buf + 4 * i, 0x8765_4321u32.rotate_left(i * 5));
                }
                self.lab.call(self.ops[3], &[self.pdata, buf, words]);
                vec![]
            }
        };
        (result, self.lab.take())
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let avh = std::fs::read(args.next().expect("firmware")).unwrap();
    let object = std::fs::read(args.next().expect("smsc911x.o")).unwrap();
    let image = stock_image::uncompress(&avh);
    let mut old = stock(&image);
    let mut new = port(&object);
    let mut traces = 0;

    // 0x00/0x20 are the FIFOs; 0x50..0xac are control registers.
    let registers = [0x00u32, 0x20, 0x50, 0x64, 0x84, 0xa4, 0xac];
    for reg in registers {
        for busy in [0, 1, 2, 7, 8, 10, 11, 25] {
            let plan = [busy, busy];
            for op in [Op::Read(reg), Op::Write(reg, 0x1234_abcd ^ reg)] {
                let (a, ta) = old.run(op, &plan);
                let (b, tb) = new.run(op, &plan);
                same_trace(&ta, &tb, "register access");
                assert_eq!(a, b);
                traces += 1;
            }
        }
    }
    let mixed = [0, 3, 10, 0, 1, 25, 2, 0, 11, 4, 0, 8];
    for words in [0, 1, 2, 6] {
        for op in [Op::Rx(words), Op::Tx(words)] {
            let (a, ta) = old.run(op, &mixed);
            let (b, tb) = new.run(op, &mixed);
            same_trace(&ta, &tb, "FIFO transfer");
            assert_eq!(a, b);
            traces += 1;
        }
    }

    // A bridge that clears on the tenth poll: stock skips the data register
    // and returns zero for that half. The port reads it. Writes are equal.
    for (plan, lost) in [([9, 0], 0xffff_0000u32), ([0, 9], 0x0000_ffff)] {
        let (a, mut ta) = old.run(Op::Read(0x64), &plan);
        let (b, tb) = new.run(Op::Read(0x64), &plan);
        let data = |t: &[Event]| {
            t.iter()
                .filter(|e| matches!(e, Event::Read(RDATA, ..)))
                .count()
        };
        assert_eq!((data(&ta), data(&tb)), (1, 2));
        assert_eq!(a[0], b[0] & lost);
        assert_ne!(b[0] & !lost, 0);
        // Apart from that read, the sequences are identical.
        let extra = tb
            .iter()
            .enumerate()
            .find(|(i, e)| ta.get(*i) != Some(e))
            .map(|(i, e)| (i, e.clone()))
            .unwrap();
        assert!(matches!(extra.1, Event::Read(RDATA, 2, _)));
        ta.insert(extra.0, extra.1);
        let strip = |t: Vec<Event>| -> Vec<Event> {
            t.into_iter()
                .filter(|e| !matches!(e, Event::Read(RDATA, ..)))
                .collect()
        };
        same_trace(&strip(ta), &strip(tb), "tenth-poll read");
    }
    for op in [Op::Write(0x64, 0xfeed_beef), Op::Tx(2)] {
        let (_, ta) = old.run(op, &[9, 9, 9, 9]);
        let (_, tb) = new.run(op, &[9, 9, 9, 9]);
        same_trace(&ta, &tb, "tenth-poll write");
    }

    // The trace comparison must see the data that distinguishes directions.
    let (_, t) = new.run(Op::Write(0x64, 0x1234_5678), &[]);
    assert!(t.contains(&Event::Write(DIR, 4, 1)));
    assert!(t.contains(&Event::Write(0x13c, 4, 0x5678)) && t.contains(&Event::Write(0x13c, 4, 0x1234)));
    println!("Gerda SMSC911x bridge: {traces} traces matched the 8.11 operations");
    println!("AVH-GERDA-SMSC911X-BRIDGE-PASS");
}
