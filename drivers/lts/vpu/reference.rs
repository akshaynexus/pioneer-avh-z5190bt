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

fn main() {
    let cpu = Cpu::new(false);
    let text = std::fs::read(std::env::args().nth(1).unwrap()).unwrap();
    cpu.load(TEXT, &text);
    cpu.map(HEAP, 65536, 3);
    let mut heap = HEAP;
    assert_eq!(call(&cpu, &mut heap, 0xb54, VIDEO), 0);
    let base = cpu.get(OUT + 0x10);
    assert_eq!(base, VIDEO.next_multiple_of(UNIT));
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
}
