// Execute the pinned ARMv7 ISC routines directly. The fixture supplies only
// shared RAM, an emulated notification page and two single-thread lock stubs.
#![allow(dead_code)]
include!("../../../tools/arm_cpu.rs");
const DRIVER: u32 = 0x20000c;
const CONTROL: u32 = 0x210000;
const FIFO: u32 = 0x220000;
const NOTIFY: u32 = 0x230000;
const SEND: u32 = 0x1008b8;
const RECV: u32 = 0x100c9c;
const INPUT: u32 = 0x240000;

fn call(c: &Cpu, entry: u32, args: [u32; 4]) -> i32 {
    for (i, arg) in args.into_iter().enumerate() {
        c.set(R0 + i as i32, arg);
    }
    c.set(SP, 0x27f000);
    c.set(LR, STOP);
    assert_eq!(
        unsafe { uc_emu_start(c.0, entry.into(), STOP.into(), 0, 20000) },
        0
    );
    assert_eq!(c.reg(PC), STOP);
    c.reg(R0) as i32
}

fn main() {
    let c = Cpu::new(false);
    let code = std::fs::read(std::env::args().nth(1).unwrap()).unwrap();
    assert_eq!(code.len(), 0x1c14);
    c.load(0x100000, &code);
    c.load(0x1f0000, &0xe12fff1eu32.to_le_bytes()); // bx lr
    c.map(0x200000, 0x80000, 3);
    let put = |a, v: u32| c.write(a, &v.to_le_bytes());
    c.write(DRIVER, &[1, 1]); // Linux CPU 1, started
    put(DRIVER + 0x4a0c, CONTROL);
    put(DRIVER + 0x4a14, NOTIFY);
    for cpu in 0..2 {
        put(DRIVER + 0x4a34 + 4 * cpu, FIFO);
    }
    for i in 0..32 {
        let head = DRIVER + 4 + i * 8;
        put(head, head);
        put(head + 4, head);
    }
    // One free message is enough for alternating write/read pairs.
    let free = DRIVER + 0x404;
    let msg = DRIVER + 0x40c;
    for off in [0, 4] {
        put(free + off, msg);
        put(msg + off, free);
    }
    c.write(FIFO + 2, &4096u16.to_le_bytes());
    let mut data = [0u8; 128];
    for (k, byte) in data.iter_mut().enumerate() {
        *byte = (k * 11 + 13) as u8;
    }
    let bells = [0, 1 << 11, 1 << 12, 1 << 29, 1 << 30, 1 << 31];
    println!("static const struct vector vectors[] = {{");
    for i in 0..2064u32 {
        let len = i % 129;
        let route = ((i % 6) << 28) | (i % 32);
        data[0] = i as u8;
        c.write(INPUT, &data);
        put(NOTIFY + 0x11c, 0);
        let tx = call(&c, SEND, [0, route, INPUT, len]);
        assert_eq!(tx, len as i32);
        assert_eq!(c.get(NOTIFY + 0x11c), bells[(route >> 28) as usize]);
        let cap = if i % 5 == 0 { len / 2 } else { 128 };
        c.write(OUT, &[0xa5; 132]);
        let rx = call(&c, RECV, [route, OUT, cap, 0]);
        assert_eq!(rx, len.min(cap) as i32);
        let mut bytes = [0u8; 132];
        for j in 0..33 {
            bytes[4 * j..4 * j + 4].copy_from_slice(&c.get(OUT + 4 * j as u32).to_le_bytes());
        }
        assert_eq!(bytes[..rx as usize], data[..rx as usize]);
        assert!(bytes[rx as usize..].iter().all(|&b| b == 0xa5));
        println!("{{{route}u, {len}, {cap}, {tx}, {rx}}},");
    }
    println!("}};");
    assert_eq!(call(&c, RECV, [7, OUT, 1, 0]), -5);
    for args in [
        [1, 7, INPUT, 1],
        [0, 32, INPUT, 1],
        [0, 0x60000007, INPUT, 1],
        [0, 7, INPUT, 129],
    ] {
        assert_eq!(call(&c, SEND, args), -1);
    }
}
