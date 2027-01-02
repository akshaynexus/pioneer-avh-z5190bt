// Execute the pinned ARMv7 ISC routines directly. The fixture supplies only
// shared RAM, an emulated notification page and kernel helper stubs.
#![allow(dead_code)]
include!("../../../tools/arm_cpu.rs");
mod controller_boot;
mod funcmng;
const DRIVER: u32 = 0x20000c;
const CONTROL: u32 = 0x210000;
const FIFO: u32 = CONTROL + 16;
const RX_FIFO: u32 = FIFO + 12 + 4096;
const MEM: u32 = 0x250000;
const MGR: u32 = DRIVER + 0x4a18;
const NOTIFY: u32 = 0x230000;
const SEND: u32 = 0x1008b8;
const RECV: u32 = 0x100c9c;
const INPUT: u32 = 0x240000;
const REQUEST_IRQ: u32 = 0x1f0004;
const WAKE: u32 = 0x1f0008;
const PREPARE: u32 = 0x1f000c;
const SCHEDULE: u32 = 0x1f0010;
const FINISH: u32 = 0x1f0014;
const IOREMAP: u32 = 0x1f0018;
type KernelCall = (u32, [u32; 4]);

fn call(c: &Cpu, entry: u32, args: [u32; 4]) -> i32 {
    for (i, arg) in args.into_iter().enumerate() {
        c.set(R0 + i as i32, arg);
    }
    c.set(SP, 0x27f000);
    c.set(LR, STOP);
    assert_eq!(
        unsafe { uc_emu_start(c.0, entry.into(), STOP.into(), 0, 100_000) },
        0
    );
    assert_eq!(c.reg(PC), STOP, "entry {entry:x} {args:x?}");
    c.reg(R0) as i32
}

// Record calls to the kernel. All mapping requests receive synthetic RAM.
// A timed-out wait can publish a previously staged, unnotified record.
fn trace(cpu: &Cpu, entry: u32, args: [u32; 4], publish: Option<u16>) -> (i32, Vec<KernelCall>) {
    let mut log = Vec::new();
    let ret = cpu.with_code_hook(
        REQUEST_IRQ,
        IOREMAP,
        |pc| {
            log.push((pc, std::array::from_fn(|i| cpu.reg(R0 + i as i32))));
            if pc == SCHEDULE {
                if let Some(tail) = publish {
                    cpu.write(RX_FIFO + 6, &tail.to_le_bytes());
                }
            }
            let ret = if pc == IOREMAP {
                match cpu.reg(R0) {
                    0x00104000 => CONTROL,
                    0xa2000000 => MEM,
                    0x60400000 => NOTIFY,
                    _ => 0,
                }
            } else {
                0
            };
            cpu.set(R0, ret);
        },
        || call(cpu, entry, args),
    );
    (ret, log)
}

// Use the stock startup path to bind both FIFOs, initialize all 128
// pending slots, set the receive state and register the five interrupts.
fn start(cpu: &Cpu) -> Vec<KernelCall> {
    let put = |a, v: u32| cpu.write(a, &v.to_le_bytes());
    put(CONTROL, 0x1062 | (2 << 16));
    put(CONTROL + 4, 4096);
    put(MEM, 12 | (256 << 16));
    for (i, fifo) in [FIFO, RX_FIFO].into_iter().enumerate() {
        cpu.write(
            CONTROL + 12 + 2 * i as u32,
            &((fifo - CONTROL) as u16).to_le_bytes(),
        );
        put(fifo, i as u32 | (4096 << 16));
    }
    // Supply CPU 1 affinity after isc_start reads MPIDR in Unicorn.
    let (rc, mut calls) = cpu.with_code_hook(
        0x100e1c,
        0x100e1c,
        |_| cpu.set(R0 + 3, 1),
        || trace(cpu, 0x100d7c, [0; 4], None),
    );
    assert_eq!(rc, 0);
    assert_eq!(calls.len(), 8);
    for ((pc, [base, size, kind, _]), expected) in calls.drain(..3).zip([
        (0x00104000, 16384, 10),
        (0xa2000000, 4096, 10),
        (0x60400000, 4096, 0),
    ]) {
        assert_eq!(pc, IOREMAP);
        assert_eq!((base, size, kind), expected);
    }
    assert_eq!(cpu.get(DRIVER) & 0xffff, 0x101);
    assert_eq!(cpu.get(DRIVER + 0x4a34), FIFO);
    assert_eq!(cpu.get(DRIVER + 0x4a38), RX_FIFO);
    assert_eq!(cpu.get(FIFO) & 0xff00, 0);
    assert_eq!(cpu.get(RX_FIFO) & 0xff00, 3 << 8);
    assert_eq!(cpu.get(MGR + 8), MEM);
    let head = DRIVER + 0x404;
    let mut node = cpu.get(head);
    for _ in 0..128 {
        assert_ne!(node, head);
        node = cpu.get(node);
    }
    assert_eq!(node, head);
    calls
}

fn interrupt_vectors(cpu: &Cpu, requests: Vec<KernelCall>) {
    const FLAG: u32 = DRIVER - 12;
    const WAIT: u32 = 0x1005c0;
    let mut first_queue = None;
    println!("static const struct irq_step irq_steps[] = {{");
    for (i, (pc, [irq, handler, thread, flags])) in requests.into_iter().enumerate() {
        assert_eq!((pc, handler, thread, flags), (REQUEST_IRQ, 0x100000, 0, 0));
        assert_eq!(irq, [235, 236, 253, 254, 255][i]); // legacy Linux numbers only
        let channel = 20 + i as u32;
        let route = ((i as u32 + 1) << 28) | channel;
        let value = 0x80 + i as u32;
        cpu.write(INPUT, &value.to_le_bytes());
        cpu.write(NOTIFY + 0x11c, &[0; 4]);
        cpu.write(NOTIFY + 0x19c, &[0; 4]);
        // TX holds bit 0 at control+8. The other destination's lock stays set.
        cpu.write(CONTROL + 8, &[2]);
        assert_eq!(call(cpu, SEND, [0, route, INPUT, 1]), 1);
        assert_eq!(cpu.get(CONTROL + 8), 2);
        let sent = cpu.get(NOTIFY + 0x11c);
        assert_ne!(sent, 0);
        cpu.write(DRIVER, &[0]);
        assert_eq!(call(cpu, RECV, [channel, OUT, 1, 0]), 1);
        assert_eq!(cpu.get(OUT) & 0xff, value);
        cpu.write(CONTROL + 8, &[1]);
        assert_eq!(call(cpu, SEND, [1, channel, INPUT, 1]), 1);
        assert_eq!(cpu.get(CONTROL + 8), 1);
        assert_eq!(cpu.get(NOTIFY + 0x11c), sent);
        cpu.write(CONTROL + 8, &[0]);
        cpu.write(DRIVER, &[1]);

        let (rc, wakes) = trace(cpu, handler, [irq, 0, 0, 0], None);
        assert_eq!((rc, wakes.len()), (1, 1));
        let (wake, [queue, mode, nr, key]) = wakes[0];
        assert_eq!((wake, mode, nr, key), (WAKE, 3, 1, 0));
        assert_eq!(queue, *first_queue.get_or_insert(queue) + i as u32 * 12);
        let ack = cpu.get(NOTIFY + 0x19c);
        assert_eq!(ack, sent);
        assert_eq!(cpu.get(FLAG), 1);
        assert!(trace(cpu, WAIT, [i as u32, 0, 0, 0], None).1.is_empty());
        assert_eq!(cpu.get(FLAG), 0);

        // Hide the return record until schedule_timeout(1). The original
        // receive loop then retries and delivers it without a new interrupt.
        let cursors = cpu.get(RX_FIFO + 4);
        cpu.write(RX_FIFO + 6, &(cursors as u16).to_le_bytes());
        cpu.write(OUT, &[0]);
        let (rc, waits) = trace(cpu, RECV, [route, OUT, 1, 0], Some((cursors >> 16) as u16));
        assert_eq!((rc, cpu.get(OUT) & 0xff), (1, value));
        assert_eq!(waits.len(), 4);
        assert_eq!((waits[0].0, waits[0].1[0]), (PREPARE, queue));
        assert_eq!(waits[0].1[2], 2); // TASK_UNINTERRUPTIBLE in 3.14
        assert_eq!((waits[1].0, waits[1].1[0]), (SCHEDULE, 1));
        assert_eq!((waits[2].0, waits[2].1[0]), (PREPARE, queue));
        assert_eq!((waits[3].0, waits[3].1[0]), (FINISH, queue));
        println!("    {{{route}u, {sent}u, {ack}u}},");
    }
    println!("}};");
}

fn memory_vectors(cpu: &Cpu) {
    const PAGE: u32 = 4096;
    // A synthetic page table (256 pages with page zero reserved for metadata).
    // Only allocator metadata is read by the ARM routines, never user pages.
    call(cpu, 0x1016dc, [MGR + 12, MGR + 20, 1, 255]); // initial free range
    call(cpu, 0x10164c, [MGR, 1, 0, 0]);
    println!("static const struct mem_step mem_steps[] = {{");
    // Zero pages free an earlier allocation. Check best fit, equal-size holes,
    // splitting a hole, two-sided merging, and an ID beyond the descriptor count.
    for (id, pages) in [
        (0, 4),
        (1, 1),
        (2, 2),
        (3, 1),
        (4, 2),
        (5, 1),
        (0, 0),
        (2, 0),
        (4, 0),
        (0, 2),
        (2, 1),
        (4, 3),
        (0, 0),
        (1, 0),
        (2, 0),
        (3, 0),
        (4, 0),
        (5, 0),
        (0, 129),
        (1, 2),
        (1, 0),
        (0, 0),
    ] {
        let m = OUT + id * 16;
        if pages == 0 {
            assert_eq!(call(cpu, 0x101158, [m, 0, 0, 0]), 0);
        } else {
            let bytes = pages * PAGE;
            cpu.write(m + 4, &bytes.to_le_bytes());
            assert_eq!(call(cpu, 0x10108c, [m, bytes, 0, 0]), 0);
        }
        let block = cpu.get(m) & 0xffff;
        println!("    {{{id}, {pages}, {block}}},");
    }
    println!("}};");
}

// The preceding 2064 pairs leave both cursors at 1056. Split a header at
// byte 4095, then leave exactly two bytes free. Another empty message would
// put the tail on the head, which isc_send must reject.
fn burst(cpu: &Cpu) {
    // Fill the return FIFO without draining it from CPU 1.
    cpu.write(DRIVER, &[0]);
    assert_eq!(cpu.get(RX_FIFO + 4), (1056 << 16) | 1056);
    let mut lengths = [128; 33];
    lengths[23] = 47;
    lengths[32] = 13;
    println!("static const u8 burst[] = {{");
    for (i, &length) in lengths.iter().enumerate() {
        if i == 24 {
            assert_eq!(cpu.get(RX_FIFO + 4) >> 16, 4095);
        }
        cpu.write(INPUT, &[i as u8]);
        assert_eq!(call(cpu, SEND, [1, 19, INPUT, length]), length as i32);
        println!("    {length},");
    }
    println!("}};");
    cpu.write(NOTIFY + 0x11c, &[0; 4]);
    assert_eq!(call(cpu, SEND, [1, 0x50000013, INPUT, 0]), -4);
    assert_eq!(cpu.get(NOTIFY + 0x11c), 0);
    cpu.write(DRIVER, &[1]);
    for (i, &length) in lengths.iter().enumerate() {
        assert_eq!(call(cpu, RECV, [19, OUT, 128, 0]), length as i32);
        for j in 0..length {
            let byte = (cpu.get(OUT + (j & !3)) >> ((j & 3) * 8)) as u8;
            assert_eq!(byte, if j == 0 { i as u8 } else { (j * 11 + 13) as u8 });
        }
    }
    assert_eq!(call(cpu, RECV, [19, OUT, 128, 0]), -5);
}

// Allocation requires whole pages. The receiving peer can describe the
// same block by its payload size. memblock_check compares the page count.
fn attachment_vectors(cpu: &Cpu) {
    const ALLOC: u32 = 0x10108c;
    const FREE: u32 = 0x101158;
    const ATTACH: u32 = 0x10124c;
    const DETACH: u32 = 0x10137c;
    const ATTACH_POST: u32 = 0x101468;
    const DETACH_POST: u32 = 0x10151c;
    let run = |entry| call(cpu, entry, [OUT, 0, 0, 0]);
    assert_eq!(call(cpu, ALLOC, [OUT, 4097, 0, 0]), -1);
    println!("static const struct attach_step attach_steps[] = {{");
    for (pages, bytes) in [
        (1, 0u32),
        (1, 1),
        (1, 4095),
        (1, 4096),
        (1, 4097),
        (2, 4096),
        (2, 4097),
        (2, 8191),
        (2, 8192),
        (2, 8193),
        (33, 32 * 4096),
        (33, 32 * 4096 + 1),
    ] {
        let allocated = pages * 4096;
        cpu.write(OUT, &[0; 16]);
        assert_eq!(call(cpu, ALLOC, [OUT, allocated, 0, 0]), 0);
        cpu.write(OUT + 4, &bytes.to_le_bytes());
        let rc = run(ATTACH);
        assert_eq!(rc, if bytes.div_ceil(4096) == pages { 0 } else { -1 });
        let offset = cpu.get(OUT + 8);
        if rc == 0 {
            assert_eq!(offset, (cpu.get(OUT) & 0xffff) * 4096);
            assert_eq!(run(ATTACH), -3);
            assert_eq!(run(FREE), -3);
            run(ATTACH_POST);
            assert_eq!(run(ATTACH), -3);
            assert_eq!(run(FREE), -3);
            assert_eq!(run(DETACH), 0);
            run(DETACH_POST);
            assert_eq!(run(DETACH), -1);
        } else {
            assert_eq!(run(FREE), -1);
            cpu.write(OUT + 4, &allocated.to_le_bytes());
        }
        assert_eq!(run(FREE), 0);
        println!("    {{{allocated}, {bytes}, {rc}, {offset}}},");
    }
    println!("}};");
}

// Capture synthetic allocator metadata only. The controller alias is an
// integer used by ARM attach arithmetic, never mapped into Unicorn.
fn table_trace(cpu: &Cpu, path: String) {
    const PAGE: u32 = 4096;
    const ENTRIES: [u32; 6] = [0x10108c, 0x101158, 0x10124c, 0x10137c, 0x101468, 0x10151c];
    const BASE: u32 = 0xa2000000;
    const ATTACHED: u32 = MEM + 8 + 256 * 4 + 2 * 32;
    let mut bytes = Vec::new();
    cpu.write(MEM + 8, &[0; 4096 - 8]);
    cpu.write(CONTROL + 9, &[0xc0]);
    cpu.write(RX_FIFO + 8, &BASE.to_le_bytes());
    call(cpu, 0x1016dc, [MGR + 12, MGR + 20, 1, 255]);
    call(cpu, 0x10164c, [MGR, 1, 0, 0]);
    let mut step = |cmd: u32, page: u32, count: u32| {
        cpu.write(OUT, &page.to_le_bytes());
        cpu.write(OUT + 4, &(count * PAGE).to_le_bytes());
        let result = if cmd <= 6 {
            call(cpu, ENTRIES[cmd as usize - 1], [OUT, count * PAGE, 0, 0])
        } else {
            let addr = ATTACHED + (cmd - 7) * 64 + page / 32 * 4;
            let mask = 1 << (page % 32);
            let word = (cpu.get(addr) & !mask) | (count * mask);
            cpu.write(addr, &word.to_le_bytes());
            0
        };
        let p = cpu.get(OUT) & 0xffff;
        if cmd == 3 && result == 0 {
            assert_eq!(cpu.get(OUT + 8), BASE + p * PAGE);
        }
        assert_eq!(cpu.get(CONTROL + 8) & 0xff00, 0xc000);
        let errno: i32 = match (cmd, result) {
            (5 | 6, _) | (_, 0) => 0,
            (_, -3) => -16,
            (_, -4) => -12,
            _ => panic!("unexpected command {cmd} result {result}"),
        };
        for value in [cmd, p, count, errno as u32] {
            bytes.extend(value.to_le_bytes());
        }
        for off in (0..8 + 256 * 4 + 6 * 32).step_by(4) {
            bytes.extend(cpu.get(MEM + off).to_le_bytes());
        }
        p
    };
    let mut blocks = Vec::new();
    for n in [1, 30, 1, 1, 2, 3, 30, 32, 2, 1, 2, 33, 1, 1, 115] {
        let p = step(1, 0, n);
        assert_ne!(p, 0);
        blocks.push((p, n));
        step(3, p, n);
        step(3, p, n);
        step(2, p, n);
        step(5, p, n);
        step(4, p, n);
        step(6, p, n);
        for flag in [7, 8] {
            step(flag, p, 1);
            step(2, p, n);
            step(flag, p, 0);
        }
    }
    assert_eq!(step(1, 0, 1), 0);
    for i in [2, 3, 1, 10, 8, 6, 4, 11, 13, 0, 5, 14, 7, 9, 12] {
        let (p, n) = blocks[i];
        step(2, p, n);
        let q = step(1, 0, 1);
        step(2, q, 1);
    }
    cpu.write(CONTROL + 9, &[0]);
    std::fs::write(path, bytes).unwrap();
}

fn main() {
    let c = Cpu::new(false);
    let code = std::fs::read(std::env::args().nth(1).unwrap()).unwrap();
    assert_eq!(code.len(), 0x1c14);
    c.load(0x100000, &code);
    c.load(0x1f0000, &0xe12fff1eu32.to_le_bytes().repeat(8)); // bx lr stubs
    c.map(0x200000, 0x80000, 3);
    let put = |a, v: u32| c.write(a, &v.to_le_bytes());
    let requests = start(&c);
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
        // Exercise the reverse FIFO with the same ARM code acting as a
        // controlled stimulus. This does not emulate the controller OS.
        let channel = route & 31;
        c.write(DRIVER, &[0]);
        assert_eq!(call(&c, RECV, [channel, OUT, 128, 0]), tx);
        assert_eq!(call(&c, SEND, [1, channel, OUT, len]), tx);
        c.write(DRIVER, &[1]);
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
    burst(&c);
    memory_vectors(&c);
    attachment_vectors(&c);
    interrupt_vectors(&c, requests);
    funcmng::replay(&c, &std::env::args().nth(3).expect("8.11 funcmng"));
    if let Some(path) = std::env::args().nth(2) {
        table_trace(&c, path);
    }
    if let (Some(avh), Some(boot_out)) = (std::env::args().nth(4), std::env::args().nth(5)) {
        controller_boot::verify(&code, &avh, &boot_out);
    }
}
