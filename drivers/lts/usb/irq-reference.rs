// SPDX-License-Identifier: GPL-2.0-only
//! Execute the original controller interrupt entry on synthetic bus events.
use super::*;

fn vector(c: &Cpu, b: &RefCell<Bus>, status: u32, mask: u32, speed: u32, addr: u8, csr: u32) {
    call(c, 0x538, DEV, 0, 0);
    let id = u32::from(addr & 15);
    let tx = addr & 0x80 != 0;
    let payload = [0x6b, 0x00, 0x91, 0x5a, 0xff];
    let reg = if id == 0 {
        REG + 0x18
    } else {
        assert_eq!(configure(c, id, speed, addr, 2, 512), 0);
        put(c, REQ, BUF);
        put(c, REQ + 4, payload.len() as u32);
        put(c, REQ + 0x1a, 0);
        put(c, REQ + 0x1c, RET);
        put(c, REQ + 0x2c, (-115i32) as u32);
        put(c, REQ + 0x30, 0);
        for off in [0, 4] {
            put(c, ep(id) + 0x2c + off, REQ + 0x34);
            put(c, REQ + 0x34 + off, ep(id) + 0x2c);
        }
        c.write(BUF, if tx { &payload } else { &[0xa5; 5] });
        REG + c.get(ep(id) + 0x38)
    };
    put(c, DEV + 0x20, speed);
    put(c, DEV + 0x388, 42);
    put(c, DEV + 0x11c, 0);
    put(c, REG, 1);
    put(c, REG + 4, status);
    put(c, REG + 8, mask);
    put(c, REG + 0x18, 0);
    put(c, REG + 0x50, payload.len() as u32);
    put(c, reg, csr);
    {
        let mut bus = b.borrow_mut();
        bus.trace.clear();
        bus.layout.clear();
        bus.rx = payload.to_vec();
        bus.tx.clear();
        bus.pos = 0;
    }
    assert_eq!(call(c, 0x45e8, 0, DEV, 0), 1);
    let bus = b.borrow();
    assert_eq!(bus.layout.len(), if status & 0x8000 == 0 { 0 } else { 8 });
    assert!(bus.trace.len() <= 16);
    let trace = bus
        .trace
        .iter()
        .map(u8::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let trace = if trace.is_empty() { "0" } else { &trace };
    let actual = if id != 0 { c.get(REQ + 0x30) } else { 0 };
    let result = if id != 0 { c.get(REQ + 0x2c) as i32 } else { 0 };
    assert!(actual == 0 || actual == payload.len() as u32);
    if tx {
        assert_eq!(bus.tx, payload[..actual as usize]);
    } else if id != 0 {
        let mut bytes = [0; 5];
        assert_eq!(
            unsafe { uc_mem_read(c.0, BUF.into(), bytes.as_mut_ptr(), bytes.len()) },
            0
        );
        assert_eq!(bytes, if actual == 0 { [0xa5; 5] } else { payload });
    }
    println!(
        "{{{status},{mask},{speed},{addr},{csr},{{{trace}}},{},{},{},{},{actual},{result}}},",
        c.get(DEV + 0x20),
        c.get(DEV + 0x388) & 0xff,
        c.get(REG + 8),
        c.get(reg),
    );
}

pub(super) fn vectors(c: &Cpu, b: &RefCell<Bus>) {
    for off in [0x14, 0x18, 0x1c] {
        put(c, DRIVER + off, RET);
    }
    println!("static const struct irq_case irq_cases[] __initconst = {{");
    // All combinations of global events, mixed with pending endpoint
    // interrupts. Bit 9 exercises an unrelated, unacknowledged source.
    for speed in [0, 2, 3] {
        for global in 0..16 {
            for mask in [0, 0x1001, 0x155, 0xffff] {
                vector(c, b, global << 12 | 0x3ff, mask, speed, 0, 0x110);
            }
        }
    }
    for id in 1..=8 {
        for addr in [id, 0x80 | id] {
            for csr in [0, 1, 32, 33] {
                for (status, mask) in [(1 << id, 1 << id), (1 << id, 0), (0x8000 | 1 << id, 0x1ff)]
                {
                    vector(c, b, status, mask, 3, addr, csr);
                }
            }
        }
    }
    println!("}};");
    println!("static const struct reset_case reset_cases[] __initconst = {{");
    let counts = [0, 1, 2, 3, 64, 255];
    for a in counts {
        for b_count in counts {
            put(c, REG + 0x88, a << 8);
            put(c, REG + 0x98, b_count << 8);
            put(c, REG + 4, 0x8000);
            put(c, REG + 8, 0);
            let delay = [a % 4, b_count % 7];
            b.borrow_mut().delay = delay;
            assert_eq!(call(c, 0x45e8, 0, DEV, 0), 1);
            let bus = b.borrow();
            assert_eq!(c.get(REG + 8), 0x1001);
            println!(
                "{{{{{a},{b_count}}},{{{},{}}},{{{},{}}},{{{},{}}}}},",
                delay[0], delay[1], bus.polls[0], bus.polls[1], bus.drained[0], bus.drained[1]
            );
        }
    }
    println!("}};");
    put(c, REG + 0x88, 0);
    put(c, REG + 0x98, 0);
    b.borrow_mut().delay = [0; 2];
    call(c, 0x538, DEV, 0, 0);
}
