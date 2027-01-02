// SPDX-License-Identifier: GPL-2.0-only
//! Run the EHCI board code of the stock 8.11 ehci-hcd.ko and of the port in
//! the same register model. Compare every access in order, then the glue
//! around it. All registers are synthetic pages. This says nothing about the
//! controller's behavior on a physical board.
#![allow(dead_code, private_interfaces)]
include!("../../../tools/arm_cpu.rs");
include!("../difflab.rs");

// Each page is mapped at its physical address, so a trace holds the same
// addresses whether the driver maps one word or a whole window.
const PAGES: [u32; 9] = [
    0x9c00_0000,
    0x9c00_8000,
    0x9c00_a000,
    0x9c01_0000,
    0x9c01_1000,
    0x9c01_6000,
    0x9c03_8000,
    0x9c03_a000,
    0x9c03_b000,
];
const PORTS: [(u32, u32); 2] = [(0x9c00_a000, 159), (0x9c03_a000, 164)];
const REGS: u32 = 0x4000_0000;
const LEVEL_HIGH: u32 = 4;

fn pages(lab: &mut Lab) {
    for page in PAGES {
        lab.window(page, 4096, page, None);
    }
}

fn fill(lab: &mut Lab, seed: u32) {
    for page in PAGES {
        for at in (page..page + 4096).step_by(4) {
            let value = match seed {
                0 => 0,
                1 => u32::MAX,
                _ => at.wrapping_mul(seed).rotate_left(at % 31) ^ seed,
            };
            lab.set(at, value);
        }
    }
}

fn stock(ko: &[u8]) -> (Lab, Object) {
    let mut lab = Lab::new();
    pages(&mut lab);
    let object = lab.load(ko);
    lab.hook("__arm_ioremap", |c| {
        assert_eq!(c.arg(1), 4);
        c.arg(0)
    });
    lab.hook("usb_disabled", |_| 0);
    lab.hook("usbh_get_host_enableinfo", |_| 0);
    lab.hook("debugfs_create_dir", |_| HEAP);
    lab.ignore(&[
        "__arm_iounmap",
        "printk",
        "_set_bit",
        "_clear_bit",
        "__dynamic_pr_debug",
        "debugfs_remove",
        "platform_device_unregister",
        "platform_driver_unregister",
        "__platform_driver_register",
    ]);
    lab.log("msleep", 1, 0);
    (lab, object)
}

// The stock module describes its own two devices. Hold the port and its
// device tree to that record.
fn resources(lab: &mut Lab) -> Rc<RefCell<Vec<(u32, u32, u32)>>> {
    let found = Rc::new(RefCell::new(Vec::new()));
    let out = found.clone();
    lab.hook("platform_device_register_full", move |c| {
        let info = c.arg(0);
        assert_eq!(c.cstr(c.get(info + 4)), "panasonic-ehci");
        assert_eq!(c.get(info + 8), out.borrow().len() as u32 % 2);
        assert_eq!(c.get(info + 16), 2);
        let (mut mem, mut irq) = (None, None);
        for res in [c.get(info + 12), c.get(info + 12) + 28] {
            let (start, end, flags) = (c.get(res), c.get(res + 4), c.get(res + 12));
            match flags & 0x1f00 {
                0x200 => mem = Some((start, end + 1 - start)),
                0x400 => irq = Some(start),
                _ => panic!("unexpected resource {flags:#x}"),
            }
        }
        let (base, size) = mem.unwrap();
        out.borrow_mut().push((base, size, irq.unwrap()));
        c.alloc(64)
    });
    found
}

fn machine(lab: &mut Lab, vexpress: bool) {
    lab.hook("of_machine_compatible_match", move |c| {
        match c.cstr(c.get(c.arg(0))).as_str() {
            "panasonic,gerdac-hwe" => 1,
            "arm,vexpress" | "arm,vexpress,v2p-ca9" => u32::from(vexpress),
            _ => 0,
        }
    });
}

fn controls(object: &[u8]) -> (Lab, Object) {
    let mut lab = Lab::new();
    pages(&mut lab);
    let object = lab.load(object);
    machine(&mut lab, false);
    lab.hook("ioremap", |c| {
        assert_eq!(c.arg(1), 4);
        c.arg(0)
    });
    // REGION_DISJOINT, and a claim that always succeeds.
    lab.hook("region_intersects", |_| 1);
    lab.hook("__request_region", |c| c.alloc(32));
    lab.ignore(&[
        "iounmap",
        "__release_region",
        "mutex_lock",
        "mutex_unlock",
        "_raw_spin_lock_irq",
        "_raw_spin_unlock_irq",
        "_raw_spin_lock_irqsave",
        "_raw_spin_unlock_irqrestore",
    ]);
    lab.log("msleep", 1, 0);
    (lab, object)
}

fn sequences(ko: &[u8], object: &[u8]) {
    let mut total = 0;
    for seed in [0, 1, 0x9e37_79b1, 0x0100_0193, 0x5bd1_e995, 0x2545_f491] {
        let (mut old, stock) = stock(ko);
        let found = resources(&mut old);
        let (mut new, port) = controls(object);
        fill(&mut old, seed);
        fill(&mut new, seed);
        assert_eq!(old.call(stock.sym("init_module"), &[]), 0);
        assert_eq!(new.call(port.sym("gerda_host_get"), &[]), 0);
        let (a, b) = (old.take(), new.take());
        assert_eq!(a.iter().filter(|e| matches!(e, Event::Write(..))).count(), 21);
        same_trace(&a, &b, "host power up");
        total += a.len();
        assert_eq!(
            *found.borrow(),
            PORTS.map(|(base, irq)| (base, 0x200, irq)).to_vec()
        );
        // Resources are absent here, so stock stops right after its pins.
        old.ignore(&["platform_get_resource"]);
        let pdev = old.alloc(1024);
        for id in [0, 1, 1, 0] {
            old.set(pdev + 4, id);
            assert_ne!(old.call(stock.sym("panasonic_ehci_probe"), &[pdev]), 1);
            new.call(port.sym("gerda_host_pins"), &[id]);
            let (a, b) = (old.take(), new.take());
            assert_eq!(a.len(), 10);
            same_trace(&a, &b, "host port pins");
            total += a.len();
        }
        old.call(stock.sym("cleanup_module"), &[]);
        new.call(port.sym("gerda_host_put"), &[]);
        let (a, b) = (old.take(), new.take());
        assert_eq!(a.iter().filter(|e| matches!(e, Event::Write(..))).count(), 6);
        same_trace(&a, &b, "host power down");
        total += a.len();
        // Both must be able to start again from the state they left behind.
        assert_eq!(old.call(stock.sym("init_module"), &[]), 0);
        assert_eq!(new.call(port.sym("gerda_host_get"), &[]), 0);
        same_trace(&old.take(), &new.take(), "second host power up");
        for page in PAGES {
            assert_eq!(old.read(page, 4096), new.read(page, 4096), "{page:#x}");
        }
        // One module instance owns the host at a time.
        assert_eq!(new.call(port.sym("gerda_host_get"), &[]) as i32, -16);
        assert!(new.take().is_empty());
    }
    println!("Gerda EHCI: {total} ordered accesses matched stock from 6 register states");
}

#[derive(Clone)]
struct Device {
    base: u32,
    size: u32,
    hwirq: u32,
    trigger: u32,
    sync: u32,
}

struct Glue {
    lab: Lab,
    object: Object,
    hcd: u32,
}

fn glue(object: &[u8], dev: Device, vexpress: bool, node: bool) -> Glue {
    let mut lab = Lab::new();
    lab.window(REGS, 0x200, 0, None);
    // The glue only asks whether the L2 operation exists.
    let outer = lab.external("outer_cache");
    lab.write(outer, &[0; 64]);
    lab.set(outer + 0x14, dev.sync);
    let object = lab.load(object);
    machine(&mut lab, vexpress);
    lab.hook("usb_disabled", |_| 0);
    lab.ignore(&[
        "_set_bit",
        "_clear_bit",
        "_printk",
        "of_node_put",
        "__platform_register_drivers",
        "platform_unregister_drivers",
        "dma_set_mask",
        "dma_set_coherent_mask",
        "debugfs_create_dir",
        "debugfs_remove",
    ]);
    lab.hook("of_find_compatible_node", move |c| {
        assert_eq!(c.cstr(c.arg(2)), "panasonic,gerda-ehci");
        u32::from(node && c.arg(0) == 0) * HEAP
    });
    lab.hook("of_device_is_available", |_| 1);
    lab.log("gerda_host_get", 0, 0);
    lab.log("gerda_host_put", 0, 0);
    lab.log("gerda_host_pins", 1, 0);
    lab.log("__platform_driver_register", 0, 0);
    lab.log("platform_driver_unregister", 0, 0);
    let res = lab.alloc(64);
    lab.set(res, dev.base);
    lab.set(res + 4, dev.base + dev.size - 1);
    lab.hook("platform_get_resource", move |c| {
        assert_eq!((c.arg(1), c.arg(2)), (0x200, 0));
        res
    });
    lab.hook("platform_get_irq", |_| 77);
    // struct irq_data: mask, irq, hwirq, common. The trigger is in the first
    // word of the common part.
    let data = lab.alloc(64);
    lab.set(data + 8, dev.hwirq);
    lab.set(data + 12, data + 32);
    lab.set(data + 32, dev.trigger);
    lab.hook("irq_get_irq_data", move |c| {
        assert_eq!(c.arg(0), 77);
        data
    });
    lab.hook("dev_err_probe", |c| c.arg(1));
    let hcd = lab.alloc(8192);
    lab.hook("usb_create_hcd", move |_| hcd);
    lab.hook("devm_ioremap_resource", move |c| {
        assert_eq!(c.arg(1), res);
        REGS
    });
    lab.hook("usb_add_hcd", move |c| {
        let args = vec![c.arg(0) - hcd, c.arg(1), c.arg(2)];
        c.event(Event::Call("usb_add_hcd", args));
        0
    });
    lab.log("usb_put_hcd", 0, 0);
    Glue { lab, object, hcd }
}

fn called(name: &'static str, args: &[u32]) -> Event {
    Event::Call(name, args.to_vec())
}

fn lifecycle(object: &[u8]) {
    let good = Device {
        base: PORTS[0].0,
        size: 0x200,
        hwirq: PORTS[0].1,
        trigger: LEVEL_HIGH,
        sync: 1,
    };
    // Loads as a plain library in the VM, and on a board without the node.
    for (vexpress, node) in [(true, true), (true, false), (false, false)] {
        let mut g = glue(object, good.clone(), vexpress, node);
        assert_eq!(g.lab.call(g.object.sym("init_module"), &[]), 0);
        g.lab.call(g.object.sym("cleanup_module"), &[]);
        assert!(g.lab.take().is_empty());
    }
    let mut g = glue(object, good.clone(), false, true);
    // No probe may reach the pins before the module has powered the host.
    let pdev = g.lab.alloc(2048);
    assert_eq!(g.lab.call(g.object.sym("pan_ehci_probe"), &[pdev]) as i32, -19);
    assert!(g.lab.take().is_empty());
    assert_eq!(g.lab.call(g.object.sym("init_module"), &[]), 0);
    assert_eq!(
        g.lab.take(),
        [called("gerda_host_get", &[]), called("__platform_driver_register", &[])]
    );
    g.lab.call(g.object.sym("cleanup_module"), &[]);
    assert_eq!(
        g.lab.take(),
        [called("platform_driver_unregister", &[]), called("gerda_host_put", &[])]
    );
    // A failed registration must power the host down again.
    g.lab.log("__platform_driver_register", 0, -12i32 as u32);
    assert_eq!(g.lab.call(g.object.sym("init_module"), &[]) as i32, -12);
    assert_eq!(
        g.lab.take(),
        [
            called("gerda_host_get", &[]),
            called("__platform_driver_register", &[]),
            called("gerda_host_put", &[])
        ]
    );
    g.lab.log("gerda_host_get", 0, -16i32 as u32);
    assert_eq!(g.lab.call(g.object.sym("init_module"), &[]) as i32, -16);
    assert_eq!(g.lab.take(), [called("gerda_host_get", &[])]);

    let wrong = |f: fn(&mut Device)| {
        let mut d = good.clone();
        f(&mut d);
        d
    };
    for (dev, error) in [
        (wrong(|d| d.sync = 0), -19),
        (wrong(|d| d.base += 0x1000), -22),
        (wrong(|d| d.size = 0x100), -22),
        (wrong(|d| d.hwirq = 127), -22),
        (wrong(|d| d.hwirq = PORTS[1].1), -22),
        (wrong(|d| d.trigger = 1), -22),
    ] {
        let mut g = glue(object, dev, false, true);
        assert_eq!(g.lab.call(g.object.sym("init_module"), &[]), 0);
        g.lab.take();
        let pdev = g.lab.alloc(2048);
        let rc = g.lab.call(g.object.sym("pan_ehci_probe"), &[pdev]) as i32;
        assert_eq!(rc, error);
        assert!(g.lab.take().is_empty(), "refused device touched the board");
    }
}

// Stock field offsets come from its own setup function. The port's are found
// from the values its probe and setup store.
fn setup(ko: &[u8], object: &[u8]) {
    let mut old = Lab::new();
    old.window(REGS, 0x200, 0, None);
    let stock = old.load(ko);
    old.ignore(&["outer_cache"]);
    old.external("outer_cache");
    let outer = old.external("outer_cache");
    old.write(outer, &[0; 64]);
    let hcd = old.alloc(8192);
    old.set(hcd + 0xa0, REGS);
    old.intercept(stock.sym("ehci_setup"), "ehci_setup");
    old.hook("ehci_setup", |c| {
        let hcd = c.arg(0);
        assert_eq!(c.get(hcd + 0x1bc), REGS + 0x100);
        c.set(hcd + 0x1c0, REGS + 0x110);
        0
    });
    assert_eq!(old.call(stock.sym("panasonic_ehci_setup"), &[hcd]), 0);
    assert_eq!(old.get(hcd + 0x98) & 0xff, 0x80);
    let expected = old.take();
    assert_eq!(
        expected,
        [Event::Write(0x130, 4, 0x1010), Event::Write(0x134, 4, 0x80000)]
    );

    for (id, (base, hwirq)) in PORTS.into_iter().enumerate() {
        let dev = Device {
            base,
            size: 0x200,
            hwirq,
            trigger: LEVEL_HIGH,
            sync: 1,
        };
        let mut g = glue(object, dev, false, true);
        assert_eq!(g.lab.call(g.object.sym("init_module"), &[]), 0);
        g.lab.take();
        let pdev = g.lab.alloc(2048);
        assert_eq!(g.lab.call(g.object.sym("pan_ehci_probe"), &[pdev]), 0);
        // Stock also shares the line (IRQF_SHARED) without a trigger flag.
        assert_eq!(
            g.lab.take(),
            [
                called("gerda_host_pins", &[id as u32]),
                called("usb_add_hcd", &[0, 77, 0x80])
            ]
        );
        let entry = g.object.sym("ehci_setup");
        g.lab.intercept(entry, "ehci_setup");
        if entry & 1 != 0 {
            // bx lr for a Thumb build
            g.lab.write(entry & !1, &0x4770u16.to_le_bytes());
        }
        g.lab.cpu.flush_tb();
        let caps = Rc::new(RefCell::new(0));
        let out = caps.clone();
        g.lab.hook("ehci_setup", move |c| {
            let hcd = c.arg(0);
            let at: Vec<u32> = (0..8192)
                .step_by(4)
                .filter(|o| c.get(hcd + o) == REGS + 0x100)
                .collect();
            let [at] = at[..] else {
                panic!("capability registers stored {} times", at.len())
            };
            *out.borrow_mut() = at;
            // struct ehci_hcd: regs follows caps.
            c.set(hcd + at + 4, REGS + 0x110);
            0
        });
        let before = g.lab.read(g.hcd, 8192);
        assert_eq!(g.lab.call(g.object.sym("pan_ehci_setup"), &[g.hcd]), 0);
        same_trace(&expected, &g.lab.take(), "controller setup");
        let after = g.lab.read(g.hcd, 8192);
        let at = *caps.borrow() as usize;
        let bits: u32 = (0..8192)
            .filter(|i| !(at..at + 8).contains(i))
            .map(|i| (before[i] ^ after[i]).count_ones())
            .sum();
        assert_eq!(bits, 1, "only has_tt changes beside the register pointers");
        // An error from the core must leave the bus settings alone.
        g.lab.hook("ehci_setup", |_| -5i32 as u32);
        assert_eq!(g.lab.call(g.object.sym("pan_ehci_setup"), &[g.hcd]) as i32, -5);
        assert!(g.lab.take().is_empty());
    }
}

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [stock, controls, ehci] = &args[..] else {
        panic!("usage: ehci-reference STOCK-EHCI-KO GERDA-CONTROLS-O EHCI-HCD-O");
    };
    let stock = std::fs::read(stock).unwrap();
    let controls = std::fs::read(controls).unwrap();
    let ehci = std::fs::read(ehci).unwrap();
    sequences(&stock, &controls);
    lifecycle(&ehci);
    setup(&stock, &ehci);
    println!("AVH-GERDA-EHCI-REFERENCE-PASS");
}
