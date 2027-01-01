// SPDX-License-Identifier: GPL-2.0-only
// Run stock prepare, capture and playback paths in a CPU-only ARM guest.
include!("../../../tools/arm_cpu.rs");

const TEXT: u32 = 0x10000;
const DEV: u32 = OUT + 0x100;
const CHIP: u32 = OUT + 0x140;
const RUNTIME: u32 = OUT + 0x200;
const CARD: u32 = OUT + 0x400;
const STREAM: u32 = OUT + 0x500;
const PHYS: u32 = OUT + 0x600;
const RAM: u32 = OUT + 0x620;
const STATUS: u32 = OUT + 0x700;
const OPS: u32 = OUT + 0x800;
const TIMER: u32 = OUT + 0x900;

fn run(cpu: &Cpu, start: u32, end: u32) {
    let result = unsafe { uc_emu_start(cpu.0, (TEXT + start).into(), (TEXT + end).into(), 0, 250) };
    assert_eq!(result, 0, "stock {start:x}..{end:x} at {:#x}", cpu.reg(PC));
    assert_eq!(cpu.reg(PC), TEXT + end);
}

fn prepare(
    cpu: &Cpu,
    data: &[u8],
    id: u32,
    device: u32,
    rate: u32,
    format: u32,
    channels: u32,
) -> Vec<u8> {
    let index = id as usize;
    let table = 0xb8 + 104 * index;
    let phys = 0x364 + 28 * index;
    let capacity = word(data, phys + 4) - word(data, phys);
    let tx = word(data, table + 16);
    assert_eq!(tx, 2 + 2 * id);
    assert_eq!(word(data, table + 12), tx + 1);
    cpu.write(OUT, &[0; 4096]);
    cpu.write(PHYS, &data[phys..phys + 8]);
    for (ptr, val) in [
        (OUT, DEV),
        (OUT + 8, CHIP),
        (OUT + 0xa4, RUNTIME),
        (DEV + 12, device),
        (CHIP + 28, CARD),
        (CARD + 16, id),
        (CARD + 40, STREAM),
        (STREAM, PHYS),
        (STREAM + 4, RAM),
        (STREAM + 16, tx),
        (RAM, 0x200000),
        (RAM + 4, 0x200000 + capacity),
        (RUNTIME + 0x34, format),
        (RUNTIME + 0x3c, rate),
        (RUNTIME + 0x40, channels),
        (RUNTIME + 0x44, 512),
        (RUNTIME + 0x58, channels * if format == 2 { 16 } else { 32 }),
        (RUNTIME + 0xa4, STATUS),
        (STATUS, 1),
    ] {
        cpu.write(ptr, &val.to_le_bytes())
    }
    cpu.set(R0, OUT);
    cpu.set(SP, OUT + 4096);
    cpu.set(LR, STOP);
    // Stop before the blocking last_wait call, zeroing, and ARM division.
    // Each is supplied locally. Stop at the external isc_send relocation.
    let (entry, wait, zero, div) = if id < 3 {
        (0x1aec, 0x1b08, 0x1dbc, 0x1e30)
    } else {
        (0x177c, 0x1794, 0x1838, 0x1888)
    };
    run(cpu, entry, wait);
    cpu.set(R0, 0);
    run(cpu, wait + 4, zero);
    assert_eq!(cpu.reg(R0 + 1), 28);
    cpu.write(cpu.reg(R0), &[0; 28]);
    run(cpu, zero + 4, div);
    cpu.set(R0, cpu.reg(R0) / cpu.reg(R0 + 1));
    run(cpu, div + 4, 0x12e0);
    let mut record = Vec::with_capacity(48);
    for field in [id, device, rate, format, channels] {
        record.extend_from_slice(&field.to_le_bytes());
    }
    sent_packet(cpu, id, &mut record);
    record
}

fn word(data: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(data[offset..offset + 4].try_into().unwrap())
}

fn sent_packet(cpu: &Cpu, id: u32, records: &mut Vec<u8>) {
    assert_eq!(cpu.reg(R0), 0);
    assert_eq!(cpu.reg(R0 + 1), 2 + id * 2);
    assert_eq!(cpu.reg(R0 + 3), 28);
    for p in (0..28).step_by(4) {
        records.extend_from_slice(&cpu.get(cpu.reg(R0 + 2) + p).to_le_bytes());
    }
    cpu.set(R0, 28);
}

// PREPARED and XRUN both bypass isc_send. Run the complete ARM prepare
// path through last_wait to the timer setup call, checking that an old
// write cursor cannot survive either transition.
fn reprepare(cpu: &Cpu, capture: bool, state: u32) {
    cpu.write(STATUS, &state.to_le_bytes());
    let base = cpu.get(RAM);
    for offset in [0x28, 0x2c, 0x30, 0x34, 0x38] {
        cpu.write(STREAM + offset, &(base + 1024).to_le_bytes());
    }
    cpu.set(R0, OUT);
    cpu.set(SP, OUT + 4080);
    cpu.set(LR, STOP);
    let (entry, timer) = if capture {
        (0x177c, 0x1a50)
    } else {
        (0x1aec, 0x1d44)
    };
    run(cpu, entry, timer);
    assert_eq!(cpu.reg(R0), OUT);
    for offset in [0x28, 0x2c, 0x30, 0x34, 0x38] {
        assert_eq!(cpu.get(STREAM + offset), base);
    }
}

// Run STOP while the stream is still RUNNING, as in snd_pcm_do_stop.
// Supply the matching reply at isc_receive in the original timer callback.
// Only after the pending stop flag clears can last_wait finish normally.
fn recovery(cpu: &Cpu, data: &[u8], id: u32, device: u32) -> Vec<u8> {
    // These runs stop at different instruction boundaries than playback().
    cpu.flush_tb();
    let capture = id >= 3;
    let (rate, channels) = if capture { (16000, 1) } else { (48000, 2) };
    let mut records = prepare(cpu, data, id, device, rate, 2, channels);
    for (ptr, val) in [
        (CHIP + 32, OPS),
        (RUNTIME + 0x4c, 2048),
        (RUNTIME + 0xcc, TIMER),
        (RUNTIME + 0xfc, cpu.get(RAM + 4) - cpu.get(RAM)),
        (STREAM + 0x0c, 3 + 2 * id),
        (TIMER + 0x10, 1),
        (TIMER + 0x5c, OUT),
    ] {
        cpu.write(ptr, &val.to_le_bytes());
    }
    reprepare(cpu, capture, 2);
    cpu.write(STATUS, &3u32.to_le_bytes());
    cpu.set(R0, OUT);
    cpu.set(R0 + 1, 0);
    // A separate zeroed stack keeps the unused capture route byte at zero.
    cpu.write(OUT + 3328, &[0; 256]);
    cpu.set(SP, OUT + 3584);
    cpu.set(LR, STOP);
    if capture {
        cpu.write(STREAM + 0x46, &[1]); // capture START already acknowledged
        run(cpu, 0x2c7c, 0x2d4c);
        cpu.set(R0, cpu.reg(R0) / cpu.reg(R0 + 1));
        run(cpu, 0x2d50, 0x12e0);
    } else {
        run(cpu, 0x2aec, 0x2b1c);
        cpu.set(R0, cpu.reg(R0) / cpu.reg(R0 + 1));
        run(cpu, 0x2b20, 0x2b28);
        run(cpu, cpu.get(TEXT + 0x2b30), 0x1eb4);
        cpu.write(cpu.reg(R0), &[0; 28]);
        run(cpu, 0x1eb8, 0x12e0);
    }
    sent_packet(cpu, id, &mut records);
    run(cpu, 0x12e4, STOP - TEXT);
    assert_eq!(cpu.reg(R0), 0);
    let pending = if capture { 0x100 } else { 1 };
    assert_eq!(cpu.get(STREAM + 0x44) & 0xffff, pending);

    cpu.set(R0, TIMER);
    cpu.set(SP, OUT + 3584);
    cpu.set(LR, STOP);
    let (elapsed, zero, stop) = if capture {
        (0xbb4, 0xc08, 0xd30)
    } else {
        (0xd38, 0x340, 0xdb8)
    };
    run(cpu, elapsed, zero);
    cpu.write(cpu.reg(R0), &[0; 8]);
    run(cpu, zero + 4, 0x230);
    assert_eq!((cpu.reg(R0), cpu.reg(R0 + 2)), (3 + 2 * id, 8));
    cpu.write(cpu.reg(R0 + 1), &records[48..56]);
    cpu.set(R0, 8);
    run(cpu, 0x234, stop);
    assert_eq!(cpu.get(STREAM + 0x44) & 0xffff, 0);
    reprepare(cpu, capture, 4);
    records
}

// Run gerda_hrtimer_capture_prepare with the original ARM integer rounding.
// Stand in only for tasklet_kill, __aeabi_uidiv[mod] and __do_div64.
fn capture_timer(cpu: &Cpu) -> u64 {
    cpu.set(R0, OUT);
    cpu.set(SP, OUT + 4080);
    cpu.set(LR, STOP);
    run(cpu, 0xaf8, 0xb18);
    run(cpu, 0xb1c, 0xb30);
    cpu.set(R0, cpu.reg(R0) / cpu.reg(R0 + 1));
    run(cpu, 0xb34, 0xb44);
    let (n, d) = (cpu.reg(R0), cpu.reg(R0 + 1));
    cpu.set(R0, n / d);
    cpu.set(R0 + 1, n % d);
    run(cpu, 0xb48, 0xb70);
    let ns = ((cpu.reg(R0 + 1) as u64) << 32) | cpu.reg(R0) as u64;
    let quotient = ns / cpu.reg(R0 + 4) as u64;
    cpu.set(R0 + 2, quotient as u32);
    cpu.set(R0 + 3, (quotient >> 32) as u32);
    run(cpu, 0xb74, 0xb90);
    ((cpu.get(TIMER + 12) as u64) << 32) | cpu.get(TIMER + 8) as u64
}

// Run the capture callback to its snd_pcm_period_elapsed call, substituting
// the reply at the nonblocking ISC receive. Keep its producer and ALSA cursors.
fn capture_elapsed(cpu: &Cpu, addr: u32, bytes: u32) {
    cpu.set(R0, TIMER);
    // Keep the callback on its own stack. Capture copy does not initialize
    // packet byte 21 (unused route), which starts at zero in this fixture.
    cpu.set(SP, OUT + 3584);
    cpu.set(LR, STOP);
    run(cpu, 0xbb4, 0xc08);
    cpu.write(cpu.reg(R0), &[0; 8]);
    run(cpu, 0xc0c, 0xc1c);
    assert_eq!((cpu.reg(R0), cpu.reg(R0 + 2)), (9, 0));
    let reply = cpu.reg(R0 + 1);
    cpu.write(reply, &addr.to_le_bytes());
    cpu.write(reply + 4, &bytes.to_le_bytes());
    cpu.set(R0, 0);
    run(cpu, 0xc20, 0xc74);
    cpu.set(R0, cpu.reg(R0) / cpu.reg(R0 + 1));
    run(cpu, 0xc78, 0xcd4);
    cpu.set(R0, cpu.reg(R0) / cpu.reg(R0 + 1));
    run(cpu, 0xcd8, 0xd00);
    assert_eq!(cpu.reg(R0), OUT);
}

// Execute the original gerda_pcm_capture_copy across both ring boundaries.
// A zero-sized reply means consume more data from the previous notification.
fn capture(cpu: &Cpu, data: &[u8], wrap: bool) -> Vec<u8> {
    // (period frames, channels, timer ns, [(reply bytes, read bytes, packets)])
    let (period, channels, interval, steps): (u32, u32, u64, &[(u32, u32, usize)]) = if wrap {
        // Eight aligned 65,472-byte slots. The last reply spans the window end.
        (
            8179,
            2,
            85_187_500,
            &[
                (130944, 130944, 2),
                (130944, 130944, 2),
                (130944, 130944, 2),
                (98208, 98208, 1),
                (98208, 98208, 2),
            ],
        )
    } else {
        (
            513,
            1,
            5_333_334,
            &[
                (512, 512, 0),
                (5824, 1600, 1),
                (0, 4224, 2),
                (2112, 2112, 1),
            ],
        )
    };
    prepare(cpu, data, 3, 0, 48000, 6, channels);
    let base = cpu.get(RAM);
    for (ptr, val) in [
        (RUNTIME + 0x44, period),
        (RUNTIME + 0x4c, 4 * period),
        (RUNTIME + 0xcc, TIMER),
        (RUNTIME + 0xfc, cpu.get(RAM + 4) - base),
        (STREAM + 0x0c, 9),
        (TIMER + 0x10, 1),
        (TIMER + 0x5c, OUT),
    ] {
        cpu.write(ptr, &val.to_le_bytes());
    }
    cpu.write(STREAM + 0x46, &[1]);
    assert_eq!(capture_timer(cpu), interval);
    let mut records = Vec::new();
    for value in [period, channels, steps.len() as u32] {
        records.extend_from_slice(&value.to_le_bytes());
    }
    for &(len, n, expected) in steps {
        let addr = cpu.get(PHYS) + (cpu.get(STREAM + 0x2c) - base);
        if len != 0 {
            capture_elapsed(cpu, addr, len);
        }
        for value in [addr, len, cpu.get(STREAM + 0x50), n, expected as u32] {
            records.extend_from_slice(&value.to_le_bytes());
        }
        let before = records.len();
        cpu.set(R0, OUT);
        cpu.set(R0 + 3, 0x400000);
        cpu.set(SP, OUT + 4080);
        cpu.set(LR, STOP);
        cpu.write(cpu.reg(SP), &(n / (4 * channels)).to_le_bytes());
        let mut offset = 0x1334;
        let mut copied = 0;
        for _ in 0..500 {
            match offset {
                0x138c | 0x14b8 | 0x1658 | 0x1738 => cpu.set(R0, cpu.reg(R0) / cpu.reg(R0 + 1)),
                0x1580 | 0x1770 => {
                    assert_eq!(cpu.reg(R0), 0x400000 + copied);
                    copied += cpu.reg(R0 + 2);
                    cpu.set(R0, 0);
                }
                0x12e0 => sent_packet(cpu, 3, &mut records),
                _ => {
                    let rc =
                        unsafe { uc_emu_start(cpu.0, (TEXT + offset).into(), STOP.into(), 0, 1) };
                    assert_eq!(rc, 0, "capture at {offset:x}");
                    if cpu.reg(PC) == STOP {
                        break;
                    }
                    offset = cpu.reg(PC) - TEXT;
                    continue;
                }
            }
            offset += 4;
        }
        assert_eq!(cpu.reg(PC), STOP);
        assert_eq!(cpu.reg(R0), n);
        assert_eq!(copied, n);
        assert_eq!(records.len() - before, expected * 28);
    }
    records
}

#[derive(Clone, Copy, PartialEq)]
enum Playback {
    Timed,
    Drain { device: u32, frames: u32 },
    Prefetch,
    Wrap,
}

// Execute gerda_hrtimer_pointer, substituting just the current ktime,
// ns_to_timeval and ARM's 64-bit division helper. The module truncates to
// microseconds, rounds UP to frames, then returns a ring-relative position.
fn playback_clock(cpu: &Cpu, elapsed_ns: u64) -> u32 {
    let start = 4_294_960_000u64; // exercise carry across the low word
    cpu.write(RUNTIME + 0xcc, &TIMER.to_le_bytes());
    cpu.write(TIMER, &start.to_le_bytes());
    cpu.write(TIMER + 0x3c, &OPS.to_le_bytes());
    cpu.set(R0, OUT);
    cpu.set(SP, OUT + 4080);
    cpu.set(LR, STOP);
    run(cpu, 0x90c, 0x934);
    cpu.write(cpu.reg(R0), &(start + elapsed_ns).to_le_bytes());
    run(cpu, 0x938, 0x954);
    let delta = (u64::from(cpu.reg(R0 + 3)) << 32) | u64::from(cpu.reg(R0 + 2));
    assert_eq!(delta, elapsed_ns);
    cpu.write(cpu.reg(R0), &((delta / 1_000_000_000) as u32).to_le_bytes());
    cpu.write(
        cpu.reg(R0) + 4,
        &((delta / 1000 % 1_000_000) as u32).to_le_bytes(),
    );
    run(cpu, 0x958, 0x9c0);
    let frames = (u64::from(cpu.reg(R0 + 1)) << 32) | u64::from(cpu.reg(R0));
    assert_eq!(frames, ((elapsed_ns / 1000) * 48000).div_ceil(1_000_000));
    let size = cpu.reg(R0 + 4);
    assert_eq!(size, 2048);
    cpu.set(R0 + 1, (frames % u64::from(size)) as u32);
    run(cpu, 0x9c4, STOP - TEXT);
    cpu.reg(R0)
}

// Feed deterministic elapsed frames into the stock timer callback. Run the
// controller packet building paths, including the actual ARM dispatch table,
// without entering the old kernel's timer, ISC or user access implementations.
fn playback(cpu: &Cpu, data: &[u8], case: Playback) -> Vec<u8> {
    const COPY: u32 = 0x1fdc;
    const POINTER: u32 = 0x2498;
    const TRIGGER: u32 = 0x2aec;
    let special = matches!(case, Playback::Prefetch | Playback::Wrap);
    let wrap = case == Playback::Wrap;
    let id = u32::from(special);
    let period = if wrap { 24577 } else { 512 + id };
    let stride = period * 4 & !63;
    let device = match case {
        Playback::Drain { device, .. } => device,
        _ => 4 * id,
    };
    let rate = if case == Playback::Timed { 8000 } else { 48000 };
    prepare(cpu, data, id, device, rate, 2, 2);
    let base = cpu.get(RAM);
    for (ptr, val) in [
        (CHIP + 32, OPS),
        (RUNTIME + 0x44, period),
        (RUNTIME + 0x4c, 4 * period),
        (STREAM + 0x24, 4),
        (STREAM + 0x28, base),
        (STREAM + 0x2c, base),
        (STREAM + 0x30, base),
        (STREAM + 0x34, base),
        (STREAM + 0x38, base),
        (STREAM + 0x3c, stride),
    ] {
        cpu.write(ptr, &val.to_le_bytes());
    }
    // (entry, bytes / elapsed frames / trigger command, ALSA state, sends)
    let mut ring = Vec::new();
    let events: &[(u32, u32, u32, usize)] = if let Playback::Drain { frames, .. } = case {
        ring.push((COPY, frames * 4, 2, 0));
        // The one-frame tail crosses a period by less than 21 us. Include
        // a delayed first poll and a complete ALSA ring returning to zero.
        let (elapsed, sends) = match frames {
            1 => {
                assert_eq!(playback_clock(cpu, 10_666_666), 512);
                assert_eq!(playback_clock(cpu, 10_667_000), 513);
                assert_eq!(playback_clock(cpu, 1_042_666_667), 896);
                (20_834, 2)
            }
            512 => (10_666_667, 2),
            513 => (19_000_000, 3),
            2048 => {
                ring.push((POINTER, playback_clock(cpu, 21_333_334), 5, 2));
                (42_666_667, 3)
            }
            _ => unreachable!(),
        };
        ring.push((POINTER, playback_clock(cpu, elapsed), 5, sends));
        &ring
    } else if wrap {
        // Ten 96 KiB slots. Leave one pending between writes, then
        // cross the 64 KiB of unusable space in a single user copy.
        ring.extend([(COPY, 2 * stride, 2, 2), (POINTER, 0, 3, 0)]);
        for _ in 2..9 {
            ring.extend([(COPY, stride, 3, 0), (POINTER, 0, 3, 1)]);
        }
        ring.extend([
            (COPY, 2 * stride + 512, 3, 0),
            (POINTER, 0, 3, 2),
            // Device 4 leaves a partial slot pending even in DRAINING.
            (POINTER, 0, 5, 0),
            (TRIGGER, 0, 5, 1),
        ]);
        &ring
    } else if special {
        &[
            (COPY, 512, 2, 0),
            (COPY, 5632, 2, 2),
            (POINTER, 0, 3, 1),
            (TRIGGER, 0, 3, 1),
        ]
    } else {
        &[
            (COPY, 6656, 2, 0),
            (TRIGGER, 3, 3, 1),
            (TRIGGER, 4, 6, 0),
            (POINTER, 512, 3, 1),
            (POINTER, 1800, 5, 4),
        ]
    };
    let mut records = Vec::new();
    let mut padded = false;
    let mut primed = false;
    for &(entry, arg, state, sends) in events {
        let previous = records.len();
        if wrap && entry == COPY && state == 3 {
            // Supply the peer consumption cursor, one slot behind.
            let consumed = previous as u32 / 28 - 1;
            cpu.write(STREAM + 0x28, &(base + consumed * stride).to_le_bytes());
        }
        cpu.write(STATUS, &state.to_le_bytes());
        cpu.set(R0, OUT);
        cpu.set(R0 + 1, arg);
        cpu.set(R0 + 3, 0x400000);
        cpu.set(SP, OUT + 4080);
        cpu.set(LR, STOP);
        cpu.write(cpu.reg(SP), &(arg / 4).to_le_bytes());
        let mut pc = entry;
        for _ in 0..2000 {
            match pc {
                0x2028 | 0x22c4 | 0x22dc | 0x2538 | 0x26e8 | 0x26fc | 0x281c | 0x2b1c => {
                    cpu.set(R0, cpu.reg(R0) / cpu.reg(R0 + 1))
                }
                0x2418 | 0x23fc => {
                    assert!(wrap);
                    let (dst, n) = if pc == 0x2418 {
                        (base + 9 * stride, stride)
                    } else {
                        (base, stride + 512)
                    };
                    assert_eq!((cpu.reg(R0), cpu.reg(R0 + 2)), (dst, n));
                    cpu.set(R0, 0);
                }
                0x23e4 => {
                    assert_eq!(cpu.reg(R0 + 2), arg);
                    cpu.set(R0, 0);
                }
                0x2288 | 0x1eb4 | 0x2adc => {
                    let n = cpu.reg(R0 + 1);
                    if pc == 0x2288 && !special {
                        assert_eq!((cpu.reg(R0), n), (base + arg, stride - arg % stride));
                        primed = true;
                    }
                    if pc == 0x2adc {
                        let bytes = match case {
                            Playback::Drain { frames, .. } => frames * 4,
                            _ => 6656,
                        };
                        assert_eq!((cpu.reg(R0), n), (base + bytes, stride - bytes % stride));
                        padded = true;
                    }
                    if wrap && pc == 0x2288 && arg == 2 * stride + 512 {
                        assert_eq!((cpu.reg(R0), n), (base + stride + 512, stride - 512));
                        padded = true;
                    }
                    assert!(n <= stride);
                    cpu.write(cpu.reg(R0), &vec![0; n as usize]);
                }
                0x2b28 => {
                    // Follow the relocated .text jump target for this trigger.
                    pc = cpu.get(TEXT + 0x2b30 + arg * 4);
                    continue;
                }
                0x24ec => cpu.set(R0, arg),
                0x2bbc => cpu.set(R0, 0),
                0x2628 | 0x29f4 => cpu.set(R0, 1), // no pending peer replies
                0x2bec | 0x2b6c | 0x2650 => break, // pause wait or final timer callback
                0x12e0 => sent_packet(cpu, id, &mut records),
                _ => {
                    let rc = unsafe { uc_emu_start(cpu.0, (TEXT + pc).into(), STOP.into(), 0, 1) };
                    assert_eq!(rc, 0, "playback at {pc:x}");
                    if cpu.reg(PC) == STOP {
                        break;
                    }
                    pc = cpu.reg(PC) - TEXT;
                    continue;
                }
            }
            pc += 4;
        }
        assert!(cpu.reg(PC) == STOP || matches!(pc, 0x2bec | 0x2b6c | 0x2650));
        if let Playback::Drain { frames, .. } = case {
            if entry == POINTER && cpu.reg(PC) == STOP {
                assert_eq!(cpu.reg(R0), frames % (4 * period));
                assert_eq!(cpu.get(STREAM + 0x40) >> 24, 2);
            }
        }
        assert_eq!(
            records.len() - previous,
            sends * 28,
            "entry {entry:x}, arg {arg}"
        );
    }
    let tail = match case {
        Playback::Drain { frames, .. } => frames % period != 0,
        _ => !special || wrap,
    };
    assert_eq!(padded, tail);
    assert_eq!(primed, !special);
    records
}

// Device 4 advances by whole words in *each* reply, including on mono S16.
// Run gerda_playback_receive_audio_message through the real receive loop.
fn mono_replies(cpu: &Cpu, data: &[u8]) -> Vec<u8> {
    prepare(cpu, data, 1, 4, 48000, 2, 1);
    cpu.write(RUNTIME + 0x4c, &2048u32.to_le_bytes());
    cpu.write(STREAM + 0x0c, &5u32.to_le_bytes());
    cpu.set(R0, OUT);
    cpu.set(R0 + 1, 0);
    cpu.set(SP, OUT + 4080);
    cpu.set(LR, STOP);
    run(cpu, 0x29c, 0x340);
    let mut addr = cpu.get(PHYS);
    let mut records = Vec::new();
    for len in [2u32, 510, 514, 1022, 0] {
        cpu.write(cpu.reg(R0), &[0; 8]);
        run(cpu, 0x344, 0x230);
        assert_eq!((cpu.reg(R0), cpu.reg(R0 + 2)), (5, 8));
        if len == 0 {
            cpu.set(R0, (-5i32) as u32); // ISC queue empty
            run(cpu, 0x234, 0x478);
            assert_eq!(cpu.reg(R0), 1);
            break;
        }
        cpu.write(cpu.reg(R0 + 1), &addr.to_le_bytes());
        cpu.write(cpu.reg(R0 + 1) + 4, &len.to_le_bytes());
        records.extend_from_slice(&addr.to_le_bytes());
        records.extend_from_slice(&len.to_le_bytes());
        addr += len;
        cpu.set(R0, 8);
        run(cpu, 0x234, 0x340);
    }
    let pos = cpu.get(STREAM + 0x54);
    assert_eq!(pos, 510);
    records.extend_from_slice(&pos.to_le_bytes());
    records
}

// Run the actual START trigger through its 50th receive attempt. Feed
// PREPARE replies before a final START or one more unrelated command.
fn capture_start(cpu: &Cpu, data: &[u8], success: bool) -> Vec<u8> {
    cpu.flush_tb();
    prepare(cpu, data, 3, 0, 48000, 6, 1);
    for (ptr, val) in [
        (CHIP + 32, OPS),
        (STREAM + 12, 9),
        (RUNTIME + 0xfc, 512 * 1024),
        (STREAM + 0x50, 77),
    ] {
        cpu.write(ptr, &val.to_le_bytes());
    }
    cpu.write(OUT + 3200, &[0; 384]);
    cpu.set(R0, OUT);
    cpu.set(R0 + 1, 1);
    cpu.set(SP, OUT + 3584);
    cpu.set(LR, STOP);
    run(cpu, 0x2c7c, 0x2dfc);
    cpu.set(R0, cpu.reg(R0) / cpu.reg(R0 + 1));
    run(cpu, 0x2e00, 0x12e0);
    let mut record = Vec::new();
    sent_packet(cpu, 3, &mut record);
    run(cpu, 0x12e4, 0x2e78);
    for off in [0x28, 0x2c, 0x38] {
        assert_eq!(cpu.get(STREAM + off), cpu.get(RAM));
    }
    assert_eq!(cpu.get(STREAM + 0x50), 0);
    for i in 1..=50 {
        cpu.write(cpu.reg(R0), &[0; 8]);
        run(cpu, 0x2e7c, 0x230);
        assert_eq!((cpu.reg(R0), cpu.reg(R0 + 2)), (9, 8));
        let addr = if success && i == 50 {
            0xffffaaaau32
        } else {
            0xffffbbbb
        };
        cpu.write(cpu.reg(R0 + 1), &addr.to_le_bytes());
        cpu.set(R0, 8);
        if i != 50 {
            run(cpu, 0x234, 0x2e78);
        } else if success {
            run(cpu, 0x234, 0x2ed0); // timer start
            assert_eq!((cpu.get(STREAM + 0x44) >> 16) & 255, 1);
        } else {
            run(cpu, 0x234, 0x2eec); // printk
            run(cpu, 0x2ef0, STOP - TEXT);
            assert_eq!(cpu.reg(R0) as i32, -16);
            assert_eq!((cpu.get(STREAM + 0x44) >> 16) & 255, 2);
        }
    }
    record
}

// +0x2bec calls the playback reply loop with flags=5. Feed each command
// at the real isc_receive relocation and follow the trigger's return test.
fn pause_results(cpu: &Cpu, data: &[u8]) {
    cpu.flush_tb();
    prepare(cpu, data, 0, 0, 8000, 2, 2);
    cpu.write(STREAM + 12, &3u32.to_le_bytes());
    cpu.write(RUNTIME + 0x4c, &2048u32.to_le_bytes());
    for (command, flag) in [
        (0xffffddddu32, 4),
        (0xffffcccc, 8),
        (0xffffeeee, 2),
        (0xffffbbbb, 16),
    ] {
        cpu.set(R0, OUT);
        cpu.set(R0 + 1, 5);
        cpu.flush_tb(); // The previous case ran through the current return breakpoint.
        cpu.set(R0 + 5, 0); // timer stop returned success
        cpu.set(SP, OUT + 3584);
        cpu.set(LR, TEXT + 0x2bf0);
        run(cpu, 0x29c, 0x2f0);
        cpu.set(R0, cpu.reg(R0) / cpu.reg(R0 + 1));
        run(cpu, 0x2f4, 0x340);
        cpu.write(cpu.reg(R0), &[0; 8]);
        run(cpu, 0x344, 0x230);
        assert_eq!(cpu.reg(R0), 3);
        cpu.write(cpu.reg(R0 + 1), &command.to_le_bytes());
        cpu.set(R0, 8);
        run(cpu, 0x234, 0x2bf0);
        assert_eq!(cpu.reg(R0), flag);
        run(cpu, 0x2bf0, if flag == 4 { 0x2c04 } else { 0x2bfc });
        assert_eq!(cpu.reg(R0) as i32, if flag == 4 { -22 } else { 0 });
    }
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    let cpu = Cpu::new(false);
    cpu.load(TEXT, &std::fs::read(&args[1]).unwrap());
    let data = std::fs::read(&args[2]).unwrap();
    let mut records = Vec::new();
    for id in 0..5 {
        let (rates, count) = if id < 3 { (0x330, 13) } else { (0x318, 6) };
        for dev in 0..if id < 2 { 5 } else { 4 } {
            for i in 0..count {
                for format in [2, 6] {
                    for channels in [1, 2] {
                        records.extend(prepare(
                            &cpu,
                            &data,
                            id,
                            dev,
                            word(&data, rates + i * 4),
                            format,
                            channels,
                        ));
                    }
                }
            }
        }
    }
    assert_eq!(records.len(), 920 * 48);
    cpu.map(0x200000, 0x100000, 3);
    for case in [Playback::Timed, Playback::Prefetch, Playback::Wrap] {
        records.extend(playback(&cpu, &data, case));
    }
    for (device, frames) in [(2, 1), (0, 512), (2, 513), (0, 2048)] {
        let packets = playback(&cpu, &data, Playback::Drain { device, frames });
        records.extend(device.to_le_bytes());
        records.extend(frames.to_le_bytes());
        records.extend(packets);
    }
    records.extend(mono_replies(&cpu, &data));
    records.extend(capture(&cpu, &data, false));
    records.extend(capture(&cpu, &data, true));
    for (id, device) in [(0, 2), (0, 0), (3, 0)] {
        records.extend(recovery(&cpu, &data, id, device));
    }
    let start = capture_start(&cpu, &data, true);
    assert_eq!(start, capture_start(&cpu, &data, false));
    records.extend(start);
    pause_results(&cpu, &data);
    std::fs::write(&args[3], records).unwrap();
}
