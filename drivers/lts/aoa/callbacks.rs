// SPDX-License-Identifier: GPL-2.0-only
//! Run the pinned 8.11 ARM callbacks in private Unicorn memory. Stop before
//! external kernel helpers, checking their arguments and supplying results.
include!("../../../tools/arm_cpu.rs");

const INTF: u32 = OUT + 0x100;
const ACS: u32 = OUT + 0x200;
const HID: u32 = OUT + 0x300;
const USB: u32 = OUT + 0x400;
const URB: u32 = OUT + 0x500;
const FILE: u32 = OUT + 0x600;
const SETUP: u32 = OUT + 0x700;
const DATA: u32 = OUT + 4096;
const USER: u32 = OUT + 0xa00;

const GET_DATA: u32 = 0xc0224fe8;
const WAIT: u32 = 0xc02600d4;
const KILL_ANCHOR: u32 = 0xc025feec;
const KILL_URB: u32 = 0xc025fe18;
const LOCK_IRQ: u32 = 0xc0442258;
const UNLOCK: u32 = 0xc0441070;
const SUBMIT: u32 = 0xc025f910;
const ERROR: u32 = 0xc0222490;
const COPY: u32 = 0xc01d5844;

fn run(cpu: &Cpu, start: u32, end: u32) {
    let rc = unsafe { uc_emu_start(cpu.0, start.into(), end.into(), 0, 300) };
    assert_eq!(rc, 0, "ARM {start:x}..{end:x} at {:x}", cpu.reg(PC));
    assert_eq!(cpu.reg(PC), end);
}

fn resume(cpu: &Cpu, result: u32, end: u32) {
    cpu.set(R0, result);
    run(cpu, cpu.reg(LR), end);
}

fn enter(cpu: &Cpu, function: u32) {
    cpu.set(SP, OUT + 4096);
    cpu.set(LR, STOP);
    cpu.set(R0, INTF);
    run(cpu, function, GET_DATA);
    assert_eq!(cpu.reg(R0), INTF + 32);
}

fn suspend(cpu: &Cpu, timeout: bool) {
    enter(cpu, 0xc026bb78);
    resume(cpu, ACS, WAIT);
    for (anchor, next) in [(ACS + 8, KILL_URB), (HID + 24, STOP)] {
        assert_eq!((cpu.reg(R0), cpu.reg(R0 + 1)), (anchor, 1000));
        if timeout {
            resume(cpu, 0, KILL_ANCHOR);
            assert_eq!(cpu.reg(R0), anchor);
        }
        resume(cpu, 1, next);
        if next == KILL_URB {
            assert_eq!(cpu.reg(R0), URB);
            resume(cpu, 0, WAIT);
        }
    }
    assert_eq!(cpu.reg(R0), 0);
}

fn wake(cpu: &Cpu, active: bool, status: i32) {
    // The probe initializes the first-open counter to one. An active
    // stream has already consumed it. A closed interface needs no RX.
    cpu.write(ACS + 0x68, &u32::from(!active).to_le_bytes());
    enter(cpu, 0xc026c324);
    if active {
        resume(cpu, ACS, LOCK_IRQ);
        assert_eq!(cpu.reg(R0), ACS + 72);
        resume(cpu, 0, SUBMIT);
        assert_eq!(cpu.reg(R0), URB);
        assert_eq!(cpu.get(URB + 0x28), USB);
        assert_eq!(cpu.get(URB + 0x30), 0xc040_8780); // dev 7, endpoint 0x81
        assert_eq!(cpu.get(URB + 0x40), DATA);
        assert_eq!(cpu.get(URB + 0x54), 5120);
        assert_eq!(cpu.get(URB + 0x74), ACS);
        assert_eq!(cpu.get(URB + 0x78), 0xc026bb18);
        assert_eq!(cpu.get(ACS + 0x44) & 255, 1);
        if status != 0 {
            resume(cpu, status as u32, ERROR);
            resume(cpu, 0, LOCK_IRQ);
            resume(cpu, 0, ERROR);
            assert_eq!(cpu.get(ACS + 0x44) & 255, 0);
            assert_eq!(cpu.reg(R0 + 2) as i32, if status == -12 { -12 } else { -5 });
        }
        resume(cpu, 0, STOP);
    } else {
        resume(cpu, ACS, STOP);
    }
    assert_eq!(cpu.reg(R0), 0);
}

fn reset(cpu: &Cpu) {
    enter(cpu, 0xc026b9e0);
    resume(cpu, ACS, UNLOCK);
    assert_eq!(cpu.get(ACS + 0x40) as i32, -32);
    assert_eq!(cpu.reg(R0), ACS + 80);
    resume(cpu, 0, UNLOCK);
    assert_eq!(cpu.get(HID + 0x38) as i32, -32);
    assert_eq!(cpu.reg(R0), HID + 68);
    resume(cpu, 0, STOP);
    assert_eq!(cpu.reg(R0), 0);
}

fn report(cpu: &Cpu, length: u32, busy: bool) {
    cpu.set(SP, OUT + 4096);
    cpu.set(LR, STOP);
    cpu.set(R0, FILE);
    cpu.set(R0 + 1, USER);
    cpu.set(R0 + 2, length + 2);
    run(cpu, 0xc026c8a0, 0xc004fbd4); // down_trylock
    assert_eq!(cpu.reg(R0), HID + 8);
    if busy {
        resume(cpu, 1, STOP);
        assert_eq!(cpu.reg(R0) as i32, -11);
        return;
    }
    resume(cpu, 0, LOCK_IRQ);
    let saved = cpu.get(HID + 0x38) as i32;
    if saved < 0 {
        resume(cpu, 0, 0xc004fd50); // release slot before copying anything
        assert_eq!(cpu.reg(R0), HID + 8);
        assert_eq!(cpu.get(HID + 0x38), 0);
        resume(cpu, 0, STOP);
        assert_eq!(cpu.reg(R0) as i32, if saved == -32 { -32 } else { -5 });
        return;
    }
    resume(cpu, 0, 0xc025f514); // usb_alloc_urb
    resume(cpu, URB, 0xc00a13b0); // kmalloc
    assert_eq!(cpu.reg(R0), length);
    resume(cpu, DATA, COPY);
    assert_eq!((cpu.reg(R0 + 1), cpu.reg(R0 + 2)), (USER, 2));
    cpu.write(cpu.reg(R0), &0x8a11u16.to_le_bytes());
    resume(cpu, 0, COPY);
    assert_eq!(
        (cpu.reg(R0), cpu.reg(R0 + 1), cpu.reg(R0 + 2)),
        (DATA, USER + 2, length)
    );
    resume(cpu, 0, 0xc00a14ec); // kmem_cache_alloc
    resume(cpu, SETUP, 0xc04412f8); // mutex_lock
    resume(cpu, 0, 0xc025f6bc); // usb_anchor_urb
    assert_eq!((cpu.reg(R0), cpu.reg(R0 + 1)), (URB, HID + 24));
    assert_eq!(cpu.get(URB + 0x5c), SETUP);
    assert_eq!(cpu.get(SETUP), 0x8a11_3940);
    assert_eq!(cpu.get(SETUP + 4), length << 16);
    assert_eq!(cpu.get(URB + 0x40), DATA);
    assert_eq!(cpu.get(URB + 0x54), length);
    resume(cpu, 0, SUBMIT);
    resume(cpu, 0, UNLOCK);
    resume(cpu, 0, 0xc025f588); // usb_free_urb
    resume(cpu, 0, STOP);
    assert_eq!(cpu.reg(R0), length);
}

pub fn verify(image: &[u8]) {
    let cpu = Cpu::new(false);
    cpu.load(0xc0008000, image);
    cpu.map(DATA, 8192, 3); // ten 512-byte packets, separate from the kernel stack
    cpu.map(0xc064c000, 4096, 3); // slab cache pointer, allocator substituted
    for (at, value) in [
        (OUT + 8, 0xc0000000), // thread_info.addr_limit
        (FILE + 0x20, 2048),   // O_NONBLOCK
        (FILE + 0x90, HID),
        (ACS, USB),
        (HID, USB),
        (USB, 7),
        (ACS + 4, INTF),
        (HID + 4, INTF),
        (ACS + 0x28, URB),
        (ACS + 0x2c, DATA),
        (ACS + 0x30, 5120),
        (ACS + 0x3c, 0x81),
        (ACS + 0x78, HID),
    ] {
        cpu.write(at, &value.to_le_bytes());
    }
    suspend(&cpu, false);
    suspend(&cpu, true);
    wake(&cpu, false, 0);
    for status in [0, -12, -71] {
        wake(&cpu, true, status);
    }
    reset(&cpu);
    report(&cpu, 7, true);
    report(&cpu, 7, false);
    cpu.write(HID + 0x38, &(-71i32).to_le_bytes());
    report(&cpu, 7, false);
    for length in [1, 63, 64, 65, 127, 128, 129, 255] {
        report(&cpu, length, false);
    }
    println!("AVH-AOA stock ARM suspend, resume, reset and asynchronous reports matched");
}
