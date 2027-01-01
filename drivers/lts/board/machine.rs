// SPDX-License-Identifier: GPL-2.0-only
//! ARM machine, IRQ and compressed-kernel checks for the pinned Gerda tree.
use super::{name, run, run_bounded, Cpu, BASE, OUT, R0, STACK, STOP};

pub fn placement(zimage: &[u8], entry: u32, avh: &[u8], derived: &[u8]) {
    let ram = 0xa6000000u32;
    let dt = OUT + 4096;
    let stock = &avh[0x225ea00..0x225ea00 + 2520];
    let header = &avh[0x1f02c00..0x1f02c00 + 0x218];
    assert_eq!(header[0x24..0x28], 0x016f2818u32.to_le_bytes());
    let size = u32::from_le_bytes(header[0x2c..0x30].try_into().unwrap());
    assert_eq!(0x1f02c00 + size, 0x225ea00);

    // Exercise only the 8.11 register moves around decompression. R3 is
    // supplied by the caller. These synthetic values do not establish
    // which addresses a physical bootloader supplies.
    let head = Cpu::new(false);
    head.load(BASE, header);
    let incoming = [0, u32::MAX, dt, ram + 0x8000];
    run(&head, BASE + 0x38, BASE + 0x40, &incoming, false);
    assert_eq!(head.reg(R0 + 8), dt);
    run(&head, BASE + 0xa0, BASE + 0xa4, &[], false);
    assert_eq!(head.reg(R0 + 4), incoming[3]);
    run(&head, BASE + 0x210, BASE + 0x218, &[0, 0, 0], false);
    assert_eq!(head.reg(R0 + 2), dt);

    // Pass the masked PC and a pointer to an external DT, just as
    // arch/arm/boot/compressed/head.S does with CONFIG_AUTO_ZRELADDR.
    let cpu = Cpu::new(false);
    cpu.load(BASE, zimage);
    cpu.map(dt, 4096, 3);
    assert_eq!(stock[28..32], 0u32.to_be_bytes());
    assert_eq!(derived[28..32], 1u32.to_be_bytes());
    for (tree, upper_result) in [(stock, 0xa8000000), (derived, ram)] {
        assert!(tree.len() <= 4096);
        // Neither the FDT reserve map nor a reserved-memory node carves
        // out RAM here. Bootloader amendments remain outside this check.
        let rsv = u32::from_be_bytes(tree[16..20].try_into().unwrap()) as usize;
        assert_eq!(tree[rsv..rsv + 16], [0; 16]);
        let reserved = b"reserved-memory\0";
        assert!(!tree.windows(reserved.len()).any(|s| s == reserved));
        cpu.write(dt, tree);
        for (pc, expected) in [
            (ram, ram),
            (0xa8000000, upper_result),
            (0xaf000000, upper_result),
        ] {
            let args = [pc & 0xf8000000, dt];
            // fdt_check_mem_start walks every property, including disabled
            // devices. Allow the larger tree a bounded 80 instructions/byte.
            let limit = 80 * tree.len().max(stock.len());
            let (base, trace) = run_bounded(&cpu, BASE + entry, STOP, &args, false, limit);
            assert_eq!(base, expected, "zImage placement at PC {pc:#x}");
            assert!(trace.accesses.is_empty());
        }
    }
    println!("AVH-GERDA-PLACEMENT-PASS");
}

pub fn bindings(old: &Cpu, new: &Cpu, sym: &impl Fn(&str) -> u32) {
    // machine_desc begins with the same four ARM32 fields in both trees.
    let orig = BASE + 0x5ade70;
    let port = sym("__mach_desc_AVH_GERDA_C");
    // 3.14's reserve hook is empty. Its map_io and init_machine callbacks
    // are not safe defaults for 6.18 and are deliberately not dispatched.
    assert_eq!(old.get(orig + 0x34), 0);
    assert_eq!(old.get(orig + 0x38), BASE + 0x595398);
    assert_eq!(old.get(orig + 0x48), BASE + 0x595230);
    assert!((sym("__arch_info_begin")..sym("__arch_info_end")).contains(&port));
    for (cpu, desc) in [(old, orig), (new, port)] {
        assert_eq!(cpu.get(desc), u32::MAX);
        name(cpu, cpu.get(desc + 4), b"Panasonic GERDA-C (Device Tree)\0");
        let matches = cpu.get(desc + 12);
        name(cpu, cpu.get(matches), b"panasonic,gerdac-hwe\0");
        assert_eq!(cpu.get(matches + 4), 0);
    }
    // Check both the compatibility strings and the real callback pointers.
    // struct of_device_id has 64 bytes before compatible and 128 bytes in it.
    for (offset, callback, table, routine, compat) in [
        (
            0x5bb91c,
            0x29d068,
            "__of_table_fixed_clk",
            "__fixed_clk_of_clk_init_declare",
            "fixed-clock",
        ),
        (
            0x5bc32c,
            0x5a0d9c,
            "__of_table_cortex_a9_gic",
            "gic_of_init",
            "arm,cortex-a9-gic",
        ),
        (
            0x5bbc30,
            0x592720,
            "__of_table_arm_twd_a9",
            "twd_local_timer_of_register",
            "arm,cortex-a9-twd-timer",
        ),
        (
            0x5bbcf4,
            0x5953e0,
            "__of_table_gerda_timer",
            "gerda_timer_init",
            "panasonic,gerda-timer",
        ),
    ] {
        let text = format!("{compat}\0");
        name(old, BASE + offset, text.as_bytes());
        name(new, sym(table) + 64, text.as_bytes());
        assert_eq!(old.get(BASE + offset + 128), BASE + callback);
        assert_eq!(new.get(sym(table) + 192), sym(routine));
    }
    // Follow the actual ARM32 platform_driver objects. Their first field
    // is probe. The embedded device_driver.of_match_table moved from +40
    // to +44 with the addition of probe_type. Check the physical bindings
    // independently of the VM-only compatible strings used during boot.
    for (driver, callback, object, probe, compat) in [
        (
            0x5d8554,
            0x2150c8,
            "mn_uart",
            "mn_uart_probe",
            "panasonic,mn-uart",
        ),
        (
            0x5d8660,
            0x2168b0,
            "sio_platform",
            "sio_probe",
            "panasonic,mn-sioext",
        ),
        (
            0x5da0c8,
            0x240a84,
            "mn_nor",
            "mn_nor_probe",
            "panasonic,mn-nor",
        ),
    ] {
        let text = format!("{compat}\0");
        assert_eq!(old.get(BASE + driver), BASE + callback);
        assert_eq!(new.get(sym(object)), sym(probe));
        name(old, old.get(BASE + driver + 40) + 64, text.as_bytes());
        name(new, new.get(sym(object) + 44) + 64, text.as_bytes());
    }
    // Stock gic_init_bases passes this irq_domain_ops to irq_domain_add_legacy.
    // The fourth pointer is xlate. Linux 6 takes a struct irq_fwspec instead.
    let xlate = old.get(BASE + 0x463b90 + 12);
    assert_eq!(xlate, BASE + 0x1ebf40);
    let domain = OUT + 1024;
    let node = domain + 64;
    let spec = domain + 128;
    let irq = domain + 192;
    let mode = irq + 4;
    old.write(domain + 20, &node.to_le_bytes());
    old.write(STACK, &irq.to_le_bytes());
    old.write(STACK + 4, &mode.to_le_bytes());
    new.write(node + 4, &sym("of_fwnode_ops").to_le_bytes());
    new.write(spec, &node.to_le_bytes());
    // Stock FDT order is TWD, UART, SIOEXT TX and SIOEXT RX. These are
    // hardware IRQ identities. Linux virtual IRQ numbers are allocated later.
    for (cells, id, kind) in [
        ([1u32, 13, 0x104], 29, 4),
        ([0, 101, 1], 133, 1),
        ([0, 102, 4], 134, 4),
        ([0, 103, 4], 135, 4),
        // Platform resources supplied outside the pinned FDT. Exercise
        // their translated SPI cells with both kernels as well.
        ([0, 90, 1], 122, 1),
        ([0, 92, 4], 124, 4),
        ([0, 112, 4], 144, 4),
        ([0, 128, 4], 160, 4),
        ([0, 133, 4], 165, 4),
        ([0, 143, 4], 175, 4),
        ([0, 144, 4], 176, 4),
        ([0, 145, 4], 177, 4),
        ([0, 146, 4], 178, 4),
        ([0, 201, 4], 233, 4),
        ([0, 203, 4], 235, 4),
        ([0, 204, 4], 236, 4),
        ([0, 221, 4], 253, 4),
        ([0, 222, 4], 254, 4),
        ([0, 223, 4], 255, 4),
    ] {
        for cpu in [old, new] {
            for (n, word) in cells.iter().enumerate() {
                cpu.write(spec + 8 + 4 * n as u32, &word.to_le_bytes());
            }
        }
        for count in [2u32, 3] {
            new.write(spec + 4, &count.to_le_bytes());
            let a = [domain, node, spec + 8, count];
            let b = [domain, spec, irq, mode];
            let before = run(old, xlate, STOP, &a, false);
            let after = run(new, sym("gic_irq_domain_translate"), STOP, &b, false);
            assert_eq!(before, after);
            assert!(before.1.accesses.is_empty());
            if count == 2 {
                assert_eq!(before.0 as i32, -22);
                continue;
            }
            assert_eq!(before.0, 0);
            for cpu in [old, new] {
                assert_eq!(cpu.get(irq), id);
                assert_eq!(cpu.get(mode), kind);
            }
        }
    }
    println!("AVH-GERDA-MACHINE-PASS");
}
