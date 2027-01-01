// SPDX-License-Identifier: GPL-2.0-only
//! 8.11 machine callbacks and grouped GPIO transfer comparison.
use super::{name, run, Cpu, BASE, IO, LR, OUT, R0, STACK, STOP};

pub fn board(old: &Cpu) {
    // Run gerdac_gpio_probe after ioremap, stopping at gpiochip_add.
    old.write(OUT, &[0; 0x68]);
    old.set(R0 + 5, OUT);
    run(old, 0xc01f8190, 0xc01f61f8, &[IO], false);
    assert_eq!(old.reg(R0), OUT);
    name(old, old.get(OUT), b"gerdac-gpio\0");
    assert_eq!(old.get(OUT + 0x3c), 0);
    assert_eq!(old.get(OUT + 0x40) & 0xffff, 195);
    assert_eq!(old.get(OUT + 0x5c), IO);
    for (offset, callback) in [
        (0x1c, 0x1efef4),
        (0x20, 0x1f0084),
        (0x24, 0x1effe4),
        (0x28, 0x1efeac),
        (0x2c, 0x1eff6c),
    ] {
        assert_eq!(old.get(OUT + offset), BASE + callback);
    }

    // backupoff_init maps the output word and requests one rising edge.
    run(old, 0xc001af9c, 0xc00183ac, &[], false);
    assert_eq!((old.reg(R0), old.reg(R0 + 1)), (0x9c016070, 4));
    old.write(IO + 0x70, &0x01010001u32.to_le_bytes());
    let setup = run(old, old.reg(LR), 0xc0056fc4, &[IO + 0x70], false).1;
    assert_eq!(
        setup.accesses,
        [(0x70, 4, None), (0x70, 4, Some(0x01410001))]
    );
    assert_eq!((old.reg(R0), old.reg(R0 + 1)), (122, 0xc001af68));
    assert_eq!((old.reg(R0 + 2), old.reg(R0 + 3)), (0, 0x21));
    name(old, old.get(STACK), b"gerdac_backupoff\0");
    assert_eq!(old.get(STACK + 4), IO + 0x70);

    // gerdac_restart calls gpio_to_desc(150) then gpiod_set_raw_value(desc, 0).
    run(old, 0xc001aecc, 0xc01f4c48, &[], false);
    assert_eq!(old.reg(R0), 150);
    run(old, old.reg(LR), 0xc01f536c, &[OUT + 0x80], false);
    assert_eq!((old.reg(R0), old.reg(R0 + 1)), (OUT + 0x80, 0));
}

pub fn banks(old: &Cpu, new: &Cpu, entry: u32) {
    const MASK: u32 = OUT + 0x200;
    const BITS: u32 = OUT + 0x240;
    let mut scalar = 0;
    let mut grouped = 0;
    // Sparse boundaries, the whole chip, and dirt beyond offset 194.
    let masks = [
        [0; 7],
        [0, 0, 0, 0, 0, 0, 0xfffffff8],
        [0x80000001, 1, 0, 0, 0x80400001, 0x80000000, 4],
        [0xaa55aa55; 7],
        [u32::MAX; 7],
    ];
    for mask in masks {
        for direction in [0u32, u32::MAX, 0x96695aa5] {
            for i in 0..7u32 {
                let off = i * 4;
                let data = 0x826f71d3u32.rotate_left(i * 3);
                let outputs = direction.rotate_left(i * 5);
                for cpu in [old, new] {
                    cpu.write(IO + off + 0x40, &(!data).to_le_bytes());
                    cpu.write(IO + off + 0x60, &data.to_le_bytes());
                    cpu.write(IO + off + 0x80, &outputs.to_le_bytes());
                }
                new.write(MASK + off, &mask[i as usize].to_le_bytes());
                new.write(BITS + off, &(data ^ 0x55555555).to_le_bytes());
            }
            for set in [1, 0] {
                let mut expected = Vec::new();
                let mut values = [0u32; 7];
                for (i, &raw) in mask.iter().enumerate() {
                    let selected = if i == 6 { raw & 7 } else { raw };
                    let off = i as u32 * 4;
                    values[i] = new.get(BITS + off);
                    if selected == 0 {
                        continue;
                    }
                    for n in 0..32 {
                        let bit = 1 << n;
                        if selected & bit == 0 {
                            continue;
                        }
                        let pin = i as u32 * 32 + n;
                        let (actual, trace) = if set == 1 {
                            let value = (values[i] >> n) & 1;
                            run(old, BASE + 0x1eff6c, STOP, &[OUT, pin, value], false)
                        } else {
                            run(old, BASE + 0x1efeac, STOP, &[OUT, pin], false)
                        };
                        scalar += trace.accesses.len();
                        if set == 0 {
                            values[i] = (values[i] & !bit) | (actual << n);
                        }
                    }
                    if set == 1 {
                        expected.push((off + 0x60, 4, None));
                        expected.push((off + 0x60, 4, Some(old.get(IO + off + 0x60))));
                    } else {
                        let outputs = old.get(IO + off + 0x80) & selected;
                        expected.push((off + 0x80, 4, None));
                        if outputs != 0 {
                            expected.push((off + 0x60, 4, None));
                        }
                        if outputs != selected {
                            expected.push((off + 0x40, 4, None));
                        }
                    }
                }
                let trace = run(new, entry, STOP, &[IO, MASK, BITS, set], false).1;
                assert_eq!(trace.accesses, expected);
                grouped += trace.accesses.len();
                for i in 0..7 {
                    let off = i as u32 * 4;
                    assert_eq!(new.get(MASK + off), mask[i]);
                    assert_eq!(new.get(BITS + off), values[i]);
                    assert_eq!(new.get(IO + off + 0x60), old.get(IO + off + 0x60));
                }
            }
        }
    }
    assert!(grouped < scalar);
    println!("Gerda GPIO MMIO accesses across 15 requests, scalar {scalar}, grouped {grouped}");
    println!("AVH-GERDA-GPIO-BANKS-PASS");
}
