// SPDX-License-Identifier: GPL-2.0-only
// Execute the factory vmem AVL allocator in Unicorn. The stock video base is
// just an integer for address arithmetic. Only metadata and stack RAM exist.
include!("../../../tools/arm_cpu.rs");

const TEXT: u32 = 0x10000;
const HEAP: u32 = 0x200000;
const VIDEO: u32 = 0xa539_dc00;
const SIZE: u32 = 3 << 20;
const UNIT: u32 = 1 << 14;

fn call(cpu: &Cpu, heap: &mut u32, entry: u32, arg: u32) -> u32 {
    cpu.set(R0, OUT);
    cpu.set(R0 + 1, arg);
    cpu.set(R0 + 2, if entry == 0xb54 { SIZE } else { 0 });
    cpu.set(SP, OUT + 4096);
    cpu.set(LR, STOP);
    let mut pc = entry;
    for _ in 0..20000 {
        match pc {
            // vmalloc for block metadata and AVL nodes. The bounded fixture
            // never reuses a node after vfree.
            0xba0 | 0x2fc => {
                let size = cpu.reg(R0);
                cpu.set(R0, *heap);
                *heap += (size + 7) & !7;
                assert!(*heap <= HEAP + 65536);
            }
            0xe1c | 0xfcc | 0x1024 | 0x1068 => {}
            _ => {
                let rc = unsafe { uc_emu_start(cpu.0, (TEXT + pc).into(), STOP.into(), 0, 1) };
                assert_eq!(rc, 0, "vmem at {pc:x}");
                if cpu.reg(PC) == STOP {
                    return cpu.reg(R0);
                }
                pc = cpu.reg(PC) - TEXT;
                continue;
            }
        }
        pc += 4;
    }
    panic!("vmem instruction bound at {pc:x}");
}

fn run(cpu: &Cpu, start: u32, end: u32) {
    let rc = unsafe { uc_emu_start(cpu.0, (TEXT + start).into(), (TEXT + end).into(), 0, 128) };
    assert_eq!(rc, 0);
    assert_eq!(cpu.reg(PC), TEXT + end);
}

// Execute the jump target for 0x560c with a synthetic system register bank.
// Skip only the relocated address loads and two printk calls.
fn efuse(cpu: &Cpu) {
    assert_eq!(cpu.get(TEXT + 0x1488), 0x1ad0);
    for (gate, fuse) in [(0u32, 0u32), (0xa512, 0x1234), (0x0041, 0x4321)] {
        cpu.write(OUT + 0x47c, &HEAP.to_le_bytes());
        cpu.write(HEAP + 4, &gate.to_le_bytes());
        cpu.write(HEAP + 0x6300, &fuse.to_le_bytes());
        cpu.set(R0 + 4, OUT);
        cpu.set(R0 + 5, OUT);
        run(cpu, 0x1ae0, 0x1af4);
        assert_eq!(cpu.reg(R0 + 1), gate | 0x8000);
        run(cpu, 0x1af8, 0x1b10);
        assert_eq!(cpu.reg(R0 + 1), fuse);
        run(cpu, 0x1b14, 0x14e4);
        assert_eq!(cpu.get(HEAP + 4), gate | 0x8000);
        assert_eq!(cpu.get(OUT), fuse);
        assert_eq!(cpu.reg(R0), gate | 0x8000);
        if gate == 0 {
            println!("#define GATE_RESULT {}U", cpu.reg(R0));
            println!("#define FUSE_RESULT {}U", cpu.get(OUT));
        }
    }
}

fn abandoned(cpu: &Cpu) {
    const POOL: u32 = 0x220000;
    const SIZE: u32 = 131252;
    cpu.map(POOL, 0x21000, 3);
    for index in 0..4u32 {
        cpu.set(SP, OUT + 3904);
        cpu.set(R0 + 5, OUT + 128);
        cpu.set(R0 + 6, 0);
        cpu.set(R0 + 7, 0);
        cpu.set(R0 + 11, OUT);
        cpu.write(OUT + 0x42c, &SIZE.to_le_bytes());
        cpu.write(OUT + 0x434, &POOL.to_le_bytes());
        cpu.write(OUT + 128 + 8, &index.to_le_bytes());
        cpu.write(POOL + 131072, &3u32.to_le_bytes());
        run(cpu, 0x1260, 0x12e8);
        assert_eq!(cpu.reg(R0), POOL + index * 32768);
        assert_eq!(cpu.reg(R0 + 1), 4);
        cpu.write(cpu.reg(R0), &[0; 4]);
        run(cpu, 0x12ec, 0x131c);
        assert_eq!(cpu.get(POOL + 131072), 2);
        for offset in [4, 8, 12, 16] {
            assert_eq!(cpu.get(POOL + SIZE - offset), 0xdead10cc);
        }
    }
    println!("#define ABANDONED_WORD {:#x}U", cpu.get(POOL + SIZE - 4));
}

// Execute the 0x5603 clock gate enable/disable paths, verify 0x5604/0x5607
// no-op jump targets, and check vpu_irq_handler's conditional hardware ACK.
fn clock_reset_and_irq(cpu: &Cpu) {
    assert_eq!(cpu.get(TEXT + 0x1464), 0x1984);
    assert_eq!(cpu.get(TEXT + 0x1468), 0x14e0);
    assert_eq!(cpu.get(TEXT + 0x1474), 0x1c90);
    for seed in [0u32, u32::MAX, 0xa5a5_5a5a, 0x1234_024f] {
        // 0x5603 enable (.text+0x19c0..0x19dc): sets bits 0x180 at +0x1010.
        cpu.write(OUT + 0x47c, &HEAP.to_le_bytes());
        cpu.write(HEAP + 0x1010, &seed.to_le_bytes());
        cpu.set(R0 + 2, OUT);
        cpu.set(R0 + 3, 0x1010);
        run(cpu, 0x19c0, 0x19dc);
        assert_eq!(cpu.get(HEAP + 0x1010), seed | 0x180);
        assert_eq!(cpu.reg(R0 + 1), seed | 0x180);
        // 0x5603 disable (.text+0x1d74..0x1d90): clears bits 0x180 at +0x1010.
        cpu.write(HEAP + 0x1010, &seed.to_le_bytes());
        cpu.set(R0 + 2, OUT);
        cpu.set(R0 + 3, 0x1010);
        run(cpu, 0x1d74, 0x1d90);
        assert_eq!(cpu.get(HEAP + 0x1010), seed & !0x180);
        assert_eq!(cpu.reg(R0 + 1), seed & !0x180);
    }
    // vpu_irq_handler (.text+0x710..0x73c): ACK +0x0c only if firmware staged and +0x10 nonzero.
    for (fw_size, status, expected_clear) in [
        (0u32, 1u32, 0u32),
        (0x40cu32, 0u32, 0u32),
        (0x40cu32, 1u32, 1u32),
    ] {
        cpu.write(OUT + 0x0c, &fw_size.to_le_bytes());
        cpu.write(OUT + 0x14, &0u32.to_le_bytes());
        cpu.write(OUT + 0x418, &HEAP.to_le_bytes());
        cpu.write(HEAP + 0x0c, &0u32.to_le_bytes());
        cpu.write(HEAP + 0x10, &status.to_le_bytes());
        cpu.set(R0 + 4, OUT);
        run(cpu, 0x710, 0x73c);
        assert_eq!(cpu.get(HEAP + 0x0c), expected_clear);
    }
}

fn main() {
    let cpu = Cpu::new(false);
    let text = std::fs::read(std::env::args().nth(1).unwrap()).unwrap();
    cpu.load(TEXT, &text);
    cpu.map(HEAP, 65536, 3);
    let mut heap = HEAP;
    assert_eq!(call(&cpu, &mut heap, 0xb54, VIDEO), 0);
    let base = cpu.get(OUT + 0x10);
    assert_eq!(base, VIDEO.next_multiple_of(UNIT));
    assert_eq!(base, 0xa53a0000);
    assert_eq!((VIDEO + SIZE - base) / UNIT, 191);
    assert_eq!(cpu.get(OUT + 0xc), SIZE / UNIT);
    let mut slots = [0u32; 6];
    println!("static const struct step steps[] = {{");
    // A zero size releases an earlier allocation. Include best-fit selection,
    // adjacent free ranges, an exact fit and three allocation failures.
    for (id, size) in [
        (0, UNIT * 4),
        (1, 8193),
        (2, UNIT + 1),
        (3, 4096),
        (0, 0),
        (2, 0),
        (4, UNIT),
        (5, 1),
        (4, 0),
        (1, 0),
        (5, 0),
        (3, 0),
        (0, SIZE + 1),
        (0, SIZE),
        (1, 1),
        (0, 0),
        (0, 2552064),
        (1, SIZE - 156 * UNIT),
        (2, 1),
        (1, 0),
        (0, 0),
    ] {
        let offset = if size == 0 {
            let address = std::mem::take(&mut slots[id]);
            assert_ne!(address, 0);
            assert_eq!(call(&cpu, &mut heap, 0xf28, address), 0);
            address - base
        } else {
            assert_eq!(slots[id], 0);
            let address = call(&cpu, &mut heap, 0xce8, size);
            if address == u32::MAX {
                address
            } else {
                slots[id] = address;
                address - base
            }
        };
        println!("    {{{id}, {size}, {offset:#x}U}},");
    }
    assert_eq!(slots, [0; 6]);
    assert_eq!(cpu.get(OUT + 0x18), SIZE / UNIT);
    println!("}};");
    efuse(&cpu);
    abandoned(&cpu);
    clock_reset_and_irq(&cpu);
}
