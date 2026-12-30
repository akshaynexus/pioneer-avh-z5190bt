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

fn run(cpu: &Cpu, start: u32, end: u32) {
    let result = unsafe { uc_emu_start(cpu.0, (TEXT + start).into(), (TEXT + end).into(), 0, 250) };
    assert_eq!(result, 0, "stock code at {:#x}", cpu.reg(PC));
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
    assert_eq!(cpu.reg(R0), 0);
    assert_eq!(cpu.reg(R0 + 1), tx);
    assert_eq!(cpu.reg(R0 + 3), 28);
    let mut record = Vec::with_capacity(48);
    for field in [id, device, rate, format, channels] {
        record.extend_from_slice(&field.to_le_bytes());
    }
    for pos in (0..28).step_by(4) {
        record.extend_from_slice(&cpu.get(cpu.reg(R0 + 2) + pos).to_le_bytes());
    }
    record
}

fn word(data: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(data[offset..offset + 4].try_into().unwrap())
}

// Original ARM gerda_pcm_capture_copy, 513-frame S24_LE mono periods.
// Preserve the copy and packet cursors across calls. Model only the external
// kernel helpers. Controller transfers never touch a physical address.
fn capture(cpu: &Cpu, data: &[u8]) -> Vec<u8> {
    prepare(cpu, data, 3, 0, 48000, 6, 1);
    let base = cpu.get(RAM);
    for (ptr, val) in [
        (RUNTIME + 0x44, 513),
        (RUNTIME + 0xfc, cpu.get(RAM + 4) - base),
        (STREAM + 0x24, 4),
        (STREAM + 0x28, base),
        (STREAM + 0x38, base),
    ] {
        cpu.write(ptr, &val.to_le_bytes());
    }
    cpu.write(STREAM + 0x46, &[1]);
    let mut records = Vec::new();
    for (n, expected) in [(512u32, 0), (1600, 1), (4224, 2), (2112, 1)] {
        let before = records.len();
        cpu.set(R0, OUT);
        cpu.set(R0 + 3, 0x400000);
        cpu.set(SP, OUT + 4080);
        cpu.set(LR, STOP);
        cpu.write(cpu.reg(SP), &(n / 4).to_le_bytes());
        let mut offset = 0x1334;
        for _ in 0..500 {
            match offset {
                0x138c | 0x14b8 => cpu.set(R0, cpu.reg(R0) / cpu.reg(R0 + 1)),
                0x1580 => {
                    assert_eq!(cpu.reg(R0 + 2), n);
                    cpu.set(R0, 0);
                }
                0x12e0 => {
                    assert_eq!(cpu.reg(R0 + 1), 8);
                    assert_eq!(cpu.reg(R0 + 3), 28);
                    for p in (0..28).step_by(4) {
                        records.extend_from_slice(&cpu.get(cpu.reg(R0 + 2) + p).to_le_bytes());
                    }
                    cpu.set(R0, 28);
                }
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
        assert_eq!(records.len() - before, expected * 28);
    }
    records
}

// Feed deterministic elapsed frames into the stock timer callback. Run the
// controller packet building paths, including the actual ARM dispatch table,
// without entering the old kernel's timer, ISC or user access implementations.
fn playback(cpu: &Cpu, data: &[u8], special: bool) -> Vec<u8> {
    const COPY: u32 = 0x1fdc;
    const POINTER: u32 = 0x2498;
    const TRIGGER: u32 = 0x2aec;
    const OPS: u32 = OUT + 0x800;
    let id = u32::from(special);
    let period = 512 + id;
    prepare(
        cpu,
        data,
        id,
        4 * id,
        if special { 48000 } else { 8000 },
        2,
        2,
    );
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
        (STREAM + 0x3c, 2048),
    ] {
        cpu.write(ptr, &val.to_le_bytes());
    }
    // (entry, bytes / elapsed frames / trigger command, ALSA state, sends)
    let events: &[(u32, u32, u32, usize)] = if special {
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
    for &(entry, arg, state, sends) in events {
        let previous = records.len();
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
                0x23e4 => {
                    assert_eq!(cpu.reg(R0 + 2), arg);
                    cpu.set(R0, 0);
                }
                0x2288 | 0x1eb4 | 0x2adc => {
                    let n = cpu.reg(R0 + 1);
                    if pc == 0x2adc {
                        assert_eq!((cpu.reg(R0), n), (base + 6656, 1536));
                        padded = true;
                    }
                    assert!(n <= 2048);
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
                0x12e0 => {
                    assert_eq!(cpu.reg(R0 + 1), 2 + id * 2);
                    assert_eq!(cpu.reg(R0 + 3), 28);
                    for p in (0..28).step_by(4) {
                        records.extend_from_slice(&cpu.get(cpu.reg(R0 + 2) + p).to_le_bytes());
                    }
                    cpu.set(R0, 28);
                }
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
        assert_eq!(
            records.len() - previous,
            sends * 28,
            "entry {entry:x}, arg {arg}"
        );
    }
    assert_eq!(padded, !special);
    records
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
    records.extend(capture(&cpu, &data));
    cpu.map(0x200000, 0x100000, 3);
    records.extend(playback(&cpu, &data, false));
    records.extend(playback(&cpu, &data, true));
    std::fs::write(&args[3], records).unwrap();
}
