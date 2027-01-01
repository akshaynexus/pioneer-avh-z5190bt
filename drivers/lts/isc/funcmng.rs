// SPDX-License-Identifier: GPL-2.0-only
// Run only the pinned funcmng Thumb call sites. Stop before each PLT
// entry, pass its arguments to the 8.11 ISC module in a separate CPU,
// and emit the resulting synthetic exchange for the Linux 6 ARM guest.
use super::*;

const FRAME: u32 = OUT + 0x800;
const PACKET: u32 = OUT + 0x100;
const DESC: u32 = FRAME + 0x2d8;
const PAYLOAD: u32 = OUT + 0x1000;
const MEMCPY: u32 = 0xa6c0;
const ATTACH: u32 = 0xac94;
const DETACH: u32 = 0xa6fc;
const FREE: u32 = 0xaca0;

fn until(c: &Cpu, entry: u32, stop: u32) {
    // SAFETY: bounded emulation on this CPU, only synthetic data is mapped.
    let rc = unsafe { uc_emu_start(c.0, (entry | 1).into(), stop.into(), 0, 128) };
    assert_eq!((rc, c.reg(PC)), (0, stop), "funcmng from {entry:#x}");
}

fn bytes(c: &Cpu, addr: u32, len: u32) -> Vec<u8> {
    assert!(len <= 128);
    let mut buf = vec![0; len as usize];
    // SAFETY: bounded, live destination and Unicorn address space.
    assert_eq!(
        unsafe { uc_mem_read(c.0, addr.into(), buf.as_mut_ptr(), buf.len()) },
        0
    );
    buf
}

fn copy(c: &Cpu, dest: u32, src: u32, len: u32) {
    assert_eq!((c.reg(R0), c.reg(R0 + 1), c.reg(R0 + 2)), (dest, src, len));
    c.write(dest, &bytes(c, src, len));
    c.set(R0, dest);
}

fn emit(name: &str, data: &[u8]) {
    print!("static const u8 {name}[] = {{");
    for b in data {
        print!("{b},");
    }
    println!("}};");
}

pub fn replay(driver: &Cpu, path: &str) {
    let image = std::fs::read(path).unwrap();
    let app = Cpu::new(true);
    // ELF's read-only LOAD starts at 0x8000. Only the two BSS halfwords at
    // 0x47830 are touched before the driver call. No application startup.
    app.load(0x8000, &image[..0x364d4]);
    app.map(0x47000, 4096, 3);
    app.map(PAYLOAD, 8192, 3);
    app.set(R0 + 7, FRAME);
    app.set(SP, FRAME - 16);
    let word = |a, v: u32| app.write(a, &v.to_le_bytes());
    let op = |entry| call(driver, entry, [OUT, 0, 0, 0]);
    let payload = 4104u32;

    // The allocating side rounds its payload to pages at +0x13d9a.
    word(FRAME + 4, DESC);
    word(FRAME + 0x14, payload);
    until(&app, 0x13d9a, 0xa9e8);
    let allocated = app.reg(R0 + 1);
    assert_eq!((app.reg(R0), allocated), (DESC, 8192));
    driver.write(OUT, &[0; 16]);
    driver.write(OUT + 4, &allocated.to_le_bytes());
    assert_eq!(call(driver, 0x10108c, [OUT, allocated, 0, 0]), 0);
    let block = driver.get(OUT);
    assert_eq!(block, 1);
    app.write(DESC, &bytes(driver, OUT, 16));
    app.set(R0, 0);
    until(&app, app.reg(LR), ATTACH);
    assert_eq!(app.reg(R0), DESC);
    assert_eq!(op(0x10124c), 0);
    op(0x101468);
    // funcmng passes only the useful bytes to read(), even though it
    // requested whole pages from ISC. Supply a synthetic file descriptor.
    word(FRAME + 8, FRAME + 0x38);
    word(FRAME + 0x18, 5);
    app.set(R0, PAYLOAD);
    until(&app, app.reg(LR), 0xa624);
    assert_eq!(
        (app.reg(R0), app.reg(R0 + 1), app.reg(R0 + 2)),
        (5, PAYLOAD, payload)
    );
    app.set(R0, payload);
    until(&app, app.reg(LR), 0x13e04);
    assert_eq!(app.get(FRAME + 0x38), payload);
    // A held block takes precedence over a positive but stale length for
    // FREE, whereas ATTACH checks the run length first. The receiver at
    // 0xd4e0 attempts FREE on a failed attach without dereferencing it.
    driver.write(OUT + 4, &4096u32.to_le_bytes());
    app.write(DESC, &bytes(driver, OUT, 16));
    let error = op(0x10124c);
    assert_eq!(error, -1);
    app.set(R0, error as u32);
    until(&app, 0xd4e0, FREE);
    assert_eq!(app.reg(R0), DESC);
    assert_eq!(op(0x101158), -3);
    driver.write(OUT + 4, &allocated.to_le_bytes());
    app.write(DESC, &bytes(driver, OUT, 16));
    until(&app, 0x13e78, DETACH);
    assert_eq!(app.reg(R0), DESC);
    assert_eq!(op(0x10137c), 0);
    op(0x10151c);

    let mut packet = [0u8; 48];
    packet[6..8].copy_from_slice(&48u16.to_le_bytes());
    packet[8..12].copy_from_slice(&block.to_le_bytes());
    packet[12..16].copy_from_slice(&payload.to_le_bytes());
    packet[34..40].copy_from_slice(&[6, 1, 21, 17, 64, 128]);
    packet[47] = 0xab;
    driver.write(INPUT, &packet);
    driver.write(DRIVER, &[0]);
    assert_eq!(call(driver, SEND, [1, 1, INPUT, 48]), 48);
    driver.write(DRIVER, &[1]);
    word(FRAME + 0x10, PACKET);
    until(&app, 0xd6be, 0xa5ac);
    let (route, cap) = (app.reg(R0), app.reg(R0 + 2));
    assert_eq!((route, app.reg(R0 + 1), cap), (1, PACKET, 128));
    let n = call(driver, RECV, [route, OUT, cap, 0]);
    assert_eq!(n, 48);
    let request = bytes(driver, OUT, n as u32);
    assert_eq!(request, packet);
    app.write(PACKET, &request);
    // The receive loop rejects a short read before dispatch.
    for (size, stop) in [(47, 0xd6e4), (48, 0xd6d8), (49, 0xd6d8)] {
        app.set(R0, size);
        until(&app, 0xd6ca, stop);
    }

    word(FRAME + 4, PACKET);
    until(&app, 0xd482, MEMCPY);
    copy(&app, DESC, PACKET + 8, 40);
    until(&app, app.reg(LR), 0xac40); // syslog
    until(&app, app.reg(LR), ATTACH);
    assert_eq!(app.reg(R0), DESC);
    driver.write(OUT, &bytes(&app, DESC, 16));
    assert_eq!(op(0x10124c), 0);
    op(0x101468);
    let pattern: Vec<u8> = (0..192).map(|i| i as u8 ^ 0x71).collect();
    app.write(PAYLOAD, &pattern);
    app.set(R0, PAYLOAD);
    for (dest, pair) in [0x294, 0x250, 0x20c]
        .into_iter()
        .zip(packet[34..40].chunks_exact(2))
    {
        until(&app, app.reg(LR), MEMCPY);
        copy(
            &app,
            FRAME + dest,
            PAYLOAD + u32::from(pair[1]),
            pair[0].into(),
        );
    }
    until(&app, app.reg(LR), DETACH);
    assert_eq!(app.reg(R0), DESC);
    assert_eq!(op(0x10137c), 0);
    op(0x10151c);
    until(&app, app.reg(LR), FREE);
    assert_eq!(app.reg(R0), DESC);
    assert_eq!(op(0x101158), 0);

    word(FRAME, PACKET);
    app.write(PACKET, &[0xb7, 0, 0, 0, 0, 0, 8, 0]);
    until(&app, 0xda52, 0xa91c);
    let args: [u32; 4] = std::array::from_fn(|i| app.reg(R0 + i as i32));
    assert_eq!(args, [0, 0, PACKET, 8]);
    driver.write(INPUT, &bytes(&app, args[2], args[3]));
    assert_eq!(call(driver, SEND, [args[0], args[1], INPUT, args[3]]), 8);
    driver.write(DRIVER, &[0]);
    assert_eq!(call(driver, RECV, [0, OUT, 128, 0]), 8);
    driver.write(DRIVER, &[1]);
    println!("#define HANDOFF_ALLOCATION {allocated}u");
    emit("handoff_packet", &request);
    emit("handoff_reply", &bytes(driver, OUT, 8));
}
