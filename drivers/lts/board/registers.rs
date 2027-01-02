// Run the stock and LTS ARM callbacks with the same virtual MMIO window.
// A successful trace says nothing about the rates of the physical clocks.
include!("../../../tools/arm_cpu.rs");
use std::{env, fs, path::Path};

const BASE: u32 = 0xc0008000;
const IO: u32 = 0x02000000;
const STACK: u32 = OUT + 3584;

mod machine;

#[path = "../stock_image.rs"]
mod stock_image;
use stock_image::uncompress;

#[derive(Default, Debug, Eq, PartialEq)]
struct Trace {
    accesses: Vec<(u32, i32, Option<u32>)>,
    borrow: bool,
}

extern "C" fn mmio(uc: Handle, event: i32, address: u64, size: i32, value: i64, arg: *mut c_void) {
    // SAFETY: only installed synchronously by run() while the Trace is live.
    let t = unsafe { &mut *arg.cast::<Trace>() };
    let reg = address as u32 - IO;
    t.accesses
        .push((reg, size, (event == 17).then_some(value as u32)));
    // Exercise the retry paths by rejecting the first two submissions
    // and delaying completion once. Subsequent operations use slot 3.
    if t.borrow && event != 17 && (reg == 0x25c || reg == 0x2cc) {
        let reads = t.accesses.iter().filter(|a| a.0 == reg).count();
        let reply: u32 = match (reg, reads) {
            (0x25c, 1) => 1,
            (0x25c, 2) => 2,
            (0x25c, _) => 0x300,
            (_, 1) => 0,
            _ => {
                t.borrow = false;
                4
            }
        };
        unsafe {
            uc_mem_write(uc, address, reply.to_le_bytes().as_ptr(), 4);
        }
    }
    if t.borrow && reg == 0x10 {
        // Change the high word between samples. Both routines must retry.
        let high = 0x1020u32.to_le_bytes();
        let low = 0xffffu32.to_le_bytes();
        unsafe {
            uc_mem_write(uc, (IO + 0x50).into(), high.as_ptr(), 4);
            uc_mem_write(uc, (IO + 0x10).into(), low.as_ptr(), 4);
        }
        t.borrow = false;
    }
}

fn run(cpu: &Cpu, entry: u32, stop: u32, args: &[u32], borrow: bool) -> (u32, Trace) {
    run_bounded(cpu, entry, stop, args, borrow, 10000)
}

fn run_bounded(
    cpu: &Cpu,
    entry: u32,
    stop: u32,
    args: &[u32],
    borrow: bool,
    limit: usize,
) -> (u32, Trace) {
    let mut trace = Trace {
        borrow,
        ..Trace::default()
    };
    let mut hook = 0;
    cpu.set(SP, STACK);
    cpu.set(LR, stop);
    for (n, &arg) in args.iter().enumerate() {
        cpu.set(R0 + n as i32, arg);
    }
    // SAFETY: a non-reentrant callback scoped to this emulation, with no
    // access to host MMIO. The lifetime of trace covers hook removal.
    unsafe {
        assert_eq!(
            uc_hook_add(
                cpu.0,
                &mut hook,
                (1 << 10) | (1 << 11),
                mmio as *mut c_void,
                (&mut trace as *mut Trace).cast(),
                u64::from(IO),
                u64::from(IO + 4095)
            ),
            0
        );
        cpu.flush_tb();
        // The instruction limit bounds the run. The wall clock only catches a
        // stuck emulator, so a busy build machine cannot fail the check.
        let rc = uc_emu_start(cpu.0, entry.into(), stop.into(), 20_000_000, limit);
        assert_eq!(uc_hook_del(cpu.0, hook), 0);
        assert_eq!(rc, 0, "ARM callback {entry:#x}, PC {:#x}", cpu.reg(PC));
    }
    assert_eq!(cpu.reg(PC), stop, "instruction limit");
    (cpu.reg(R0), trace)
}

// Run a routine which loops forever and return what it touched.
fn spin(cpu: &Cpu, entry: u32, args: &[u32], limit: usize) -> Trace {
    let mut trace = Trace::default();
    let mut hook = 0;
    cpu.set(SP, STACK);
    for (n, &arg) in args.iter().enumerate() {
        cpu.set(R0 + n as i32, arg);
    }
    // SAFETY: as in run_bounded.
    unsafe {
        assert_eq!(
            uc_hook_add(
                cpu.0,
                &mut hook,
                (1 << 10) | (1 << 11),
                mmio as *mut c_void,
                (&mut trace as *mut Trace).cast(),
                u64::from(IO),
                u64::from(IO + 4095)
            ),
            0
        );
        cpu.flush_tb();
        let rc = uc_emu_start(cpu.0, entry.into(), STOP.into(), 300000, limit);
        assert_eq!(uc_hook_del(cpu.0, hook), 0);
        assert_eq!(rc, 0, "ARM loop {entry:#x}, PC {:#x}", cpu.reg(PC));
    }
    assert_ne!(cpu.reg(PC), STOP, "routine returned");
    trace
}

fn emulated(image: &[u8], timer: u32) -> Cpu {
    let cpu = Cpu::new(false);
    cpu.load(BASE, image);
    // Kernel zero-fill, including the optional outer-cache barrier pointers.
    let len = image.len().next_multiple_of(4096);
    cpu.map(BASE + len as u32, (32 << 20) - len, 3);
    cpu.map(IO, 4096, 3);
    cpu.write(timer, &IO.to_le_bytes());
    cpu.write(OUT + 8, &IO.to_le_bytes()); // port.membase
    for offset in [0xe8, 0xec] {
        cpu.write(OUT + offset, &u32::MAX.to_le_bytes()); // stock SDMA inactive
    }
    cpu
}

fn main() {
    let args: Vec<_> = env::args_os().collect();
    let kernel = Path::new(&args[1]);
    let map = fs::read_to_string(kernel.join("System.map")).unwrap();
    let thumb = fs::read_to_string(kernel.join(".config"))
        .unwrap()
        .lines()
        .any(|line| line == "CONFIG_THUMB2_KERNEL=y");
    let sym = |name: &str| {
        let mut rows = map
            .lines()
            .filter(|s| s.split_whitespace().nth(2) == Some(name));
        let addr = rows
            .next()
            .unwrap_or_else(|| panic!("missing kernel symbol: {name}"));
        assert!(rows.next().is_none(), "ambiguous: {name}");
        // System.map contains aligned addresses. Select Thumb on entry to
        // the linked C functions only. Stock code, data and _text stay ARM
        // addresses, even when the 6.18 kernel is built with Thumb-2.
        let code = matches!(addr.split_whitespace().nth(1), Some("T" | "t"));
        let address = u32::from_str_radix(&addr[..8], 16).unwrap();
        address | u32::from(thumb && code && name != "_text")
    };
    assert_eq!(sym("_text"), BASE);
    let avh = fs::read(&args[2]).unwrap();
    let old = emulated(&uncompress(&avh), 0xc06083fc);
    let new = emulated(
        &fs::read(kernel.join("arch/arm/boot/Image")).unwrap(),
        sym("timer_base"),
    );
    let zimage = fs::read(kernel.join("arch/arm/boot/zImage")).unwrap();
    let entry = u32::from_str_radix(args[4].to_str().unwrap(), 16).unwrap();
    machine::placement(&zimage, entry, &avh, &fs::read(&args[3]).unwrap());
    if let Some(min_dtb) = args.get(5) {
        machine::placement(&zimage, entry, &avh, &fs::read(min_dtb).unwrap());
    }
    machine::bindings(&old, &new, &sym);
    // Stock inlined setup, starting after clock enable and ending before rate lookup.
    old.set(R0 + 4, 0xc06083fc);
    let writes = run(&old, BASE + 0x595464, BASE + 0x59550c, &[], false).1;
    assert_eq!(writes.accesses.len(), 5);
    assert_eq!(
        writes,
        run(&new, sym("gerda_program"), STOP, &[IO], false).1
    );
    for (count, borrow) in [
        (0, false),
        (u32::MAX, false),
        (0x10210000, true),
        (0x7fffaaaa, false),
    ] {
        let set_count = |cpu: &Cpu| {
            cpu.write(IO + 0x10, &(0x5aa50000 | (count & 65535)).to_le_bytes());
            cpu.write(IO + 0x50, &(0xa55a0000 | (count >> 16)).to_le_bytes());
        };
        set_count(&old);
        let result = run(&old, BASE + 0x12f3c, STOP, &[], borrow);
        assert_eq!(result.0, !(count - u32::from(borrow)));
        assert_eq!(result.1.accesses.len(), if borrow { 6 } else { 3 });
        for f in ["gerda_cycles", "gerda_read"] {
            set_count(&new);
            assert_eq!(result, run(&new, sym(f), STOP, &[], borrow));
        }
    }
    println!("AVH-GERDA-TIMER-PASS");
    let (input, output) = (sym("mn_in"), sym("mn_out"));
    let (div_read, div_write) = (sym("mn_read_divisor"), sym("mn_write_divisor"));
    for value in [
        0,
        0x01,
        0x36,
        0x7f,
        0x80,
        0xa5,
        0xff,
        0x1234,
        0xff00_0055,
        u32::MAX,
    ] {
        for cpu in [&old, &new] {
            cpu.write(IO, &[!value as u8; 64]);
        }
        for index in 0..=4 {
            let a = &[OUT, index, value];
            assert_eq!(
                run(&old, BASE + 0x214920, STOP, a, false).1,
                run(&new, output, STOP, a, false).1,
                "write register {index}"
            );
        }
        assert_eq!(old.get(IO + 0x10), new.get(IO + 0x10));
        for index in 0..=6 {
            let a = &[OUT, index];
            assert_eq!(
                run(&old, BASE + 0x214b48, STOP, a, false),
                run(&new, input, STOP, a, false),
                "read register {index}"
            );
        }
        let a = &[OUT, value | 0x1200];
        assert_eq!(
            run(&old, BASE + 0x2144e0, STOP, a, false).1,
            run(&new, div_write, STOP, a, false).1
        );
        assert_eq!(
            run(&old, BASE + 0x2144d4, STOP, &[OUT], false),
            run(&new, div_read, STOP, &[OUT], false)
        );
    }
    println!("AVH-GERDA-UART-PASS");
    // The extended serial controller has an unrelated register layout. Enter
    // the stock code after IRQ allocation and exit before arming the timer.
    old.write(OUT + 0x30, &64u32.to_le_bytes());
    old.write(OUT + 0x80, &1u32.to_le_bytes());
    old.write(OUT + 0x10, &IO.to_le_bytes());
    for pattern in [0, 0xff, 0x55, 0x83] {
        for cpu in [&old, &new] {
            cpu.write(IO, &[pattern; 256]);
        }
        for (entry, end, func) in [
            (0x215960, 0x215a10, "sio_enable"),
            (0x215800, 0x2158c0, "sio_disable"),
        ] {
            old.set(R0 + 4, OUT);
            old.set(R0, OUT);
            let trace = run(&old, BASE + entry, BASE + end, &[], false).1;
            assert_eq!(trace, run(&new, sym(func), STOP, &[IO], false).1, "{func}");
        }
        assert_eq!(
            run(&old, BASE + 0x2156dc, STOP, &[OUT], false),
            run(&new, sym("sio_tx_empty"), STOP, &[OUT], false)
        );
        for (offset, function) in [
            (0x215714, "sio_get_mctrl"),
            (0x21571c, "sio_stop_tx"),
            (0x215728, "sio_stop_rx"),
        ] {
            let before = run(&old, BASE + offset, STOP, &[OUT], false);
            let after = run(&new, sym(function), STOP, &[OUT], false);
            assert_eq!(before.1, after.1, "{function}");
            if function == "sio_get_mctrl" {
                assert_eq!(before.0, after.0);
            }
        }
        for status in [4, 8, 64, 76, 0x5a48] {
            old.set(R0 + 4, OUT);
            old.set(R0 + 5, status);
            old.set(R0 + 10, 0xc05d0394);
            let trace = run(&old, BASE + 0x216520, BASE + 0x216268, &[], false).1;
            assert_eq!(
                trace,
                run(&new, sym("sio_ack"), STOP, &[IO, status], false).1
            );
        }
    }
    // The stock TX path computes the bank and bit from GPIO number 81.
    // Stop immediately before the branch to the FIFO write or stop-TX.
    old.write(OUT + 0xfc, &IO.to_le_bytes());
    old.write(OUT + 0x100, &81u32.to_le_bytes());
    for bits in [0u32, 1 << 17, !(1 << 17), u32::MAX] {
        for cpu in [&old, &new] {
            cpu.write(IO + 0x48, &bits.to_le_bytes());
        }
        old.set(R0 + 4, OUT);
        let trace = run(&old, BASE + 0x2163dc, BASE + 0x216424, &[], false).1;
        assert_eq!(trace.accesses, [(0x48, 4, None)]);
        assert_eq!(
            (u32::from(old.reg(R0 + 3) != 0), trace),
            run(&new, sym("sio_cts_blocked"), STOP, &[IO + 0x48], false)
        );
    }
    // Check every combination of IGNBRK, BRKINT, IGNPAR, PARMRK,
    // INPCK and CREAD against the two masks in the old uart_port.
    let masks = sym("sio_status_masks");
    for iflag in 0..32u32 {
        for cflag in [0u32, 0x80] {
            old.write(OUT + 512, &iflag.to_le_bytes());
            old.write(OUT + 520, &cflag.to_le_bytes());
            old.set(R0 + 5, OUT);
            old.set(R0 + 7, OUT + 512);
            let old_trace = run(&old, BASE + 0x215e98, BASE + 0x215f18, &[], false).1;
            let args = [OUT + 0x38, OUT + 0x3c, iflag, cflag];
            let new_trace = run(&new, masks, STOP, &args, false).1;
            assert!(old_trace.accesses.is_empty() && new_trace.accesses.is_empty());
            for ptr in [OUT + 0x38, OUT + 0x3c] {
                assert_eq!(old.get(ptr), new.get(ptr), "iflag {iflag} cflag {cflag}");
            }
        }
    }
    // Use the actual stock termios arithmetic, including the silicon revision
    // branch and its five possible fractional corrections.
    let clk: u32 = 50_000_000;
    old.write(OUT + 0x2c, &clk.to_le_bytes());
    for rev in [0u32, 1, 2] {
        old.write(0xc0652728, &rev.to_le_bytes());
        for baud in [
            2400, 4800, 9600, 19200, 38400, 57600, 115200, 230400, 460800, 921600, 1000000,
            1500000, 2000000, 2500000, 3000000, 3125000,
        ] {
            old.set(R0 + 5, OUT);
            run(&old, BASE + 0x215c74, BASE + 0x215dc8, &[baud], false);
            assert_eq!(
                old.reg(R0 + 4),
                run(&new, sym("sio_divisor"), STOP, &[clk, rev, baud], false).0,
                "revision {rev}, baud {baud}"
            );
        }
    }
    for flags in [0x30u32, 0x20, 0x70, 0x120, 0x330, 0x40000120, 0x80000030] {
        for cpu in [&old, &new] {
            cpu.write(IO, &[0; 256]);
            cpu.write(IO, &0x100u32.to_le_bytes());
        }
        old.write(OUT + 512 + 8, &flags.to_le_bytes());
        old.set(R0 + 7, OUT + 512);
        run(&old, BASE + 0x215c24, BASE + 0x215c54, &[], false);
        old.set(R0 + 4, 0x123);
        old.set(R0 + 5, OUT);
        old.set(R0 + 6, 0xc05d0394);
        let trace = run(&old, BASE + 0x215fac, BASE + 0x215f78, &[], false).1;
        assert_eq!(
            trace,
            run(&new, sym("sio_configure"), STOP, &[IO, 0x123, flags], false).1
        );
    }
    // Stock uart_ops.verify_port. Apply the same eight TIOCSSERIAL
    // mutations as the guest, without assuming a Linux 6 uart_port layout.
    let (port, info) = (OUT + 0x400, OUT + 0x500);
    let verify = BASE + 0x215ab8;
    assert_eq!(old.get(BASE + 0x4659cc + 21 * 4), verify);
    let fields = [
        // uart_port offset, serial_struct offset, value, port field size.
        (0x24, 0x0c, 135u32, 4), // IRQ
        (0x04, 0x08, 0, 4),      // I/O port
        (0x36, 0x22, 3, 1),      // UPIO_MEM
        (0x94, 0x2c, 0x9c01c300, 4),
        (0x35, 0x30, 0, 1), // register shift
        (0x9c, 0x24, 0, 1), // HUB6
        (0x30, 0x14, 64, 4),
        (0x84, 0x00, 107, 4), // stock SIOEXT type
    ];
    old.write(port, &[0; 512]);
    for (offset, request, value, size) in fields {
        old.write(port + offset, &value.to_le_bytes()[..size]);
        old.write(info + request, &value.to_le_bytes()[..size]);
    }
    let check = || run(&old, verify, STOP, &[port, info], false).0 as i32;
    assert_eq!(check(), 0);
    for (_, request, value, _) in fields {
        old.write(info + request, &[value as u8 ^ 1]);
        assert_eq!(check(), -22, "serial_struct +{request:#x}");
        old.write(info + request, &[value as u8]);
    }
    assert_eq!(check(), 0);
    println!("AVH-GERDA-SIOEXT-PASS");
    nor_geometry(&old, &new, &sym);
    ethernet(&old, &new, &sym);
    boot_pins(&old, &new, &sym);
    gpio(&old, &new, &sym);
    if map.lines().any(|l| l.ends_with(" gerda_l2_base")) {
        cache(&old, &new, sym);
    }
}

fn name(cpu: &Cpu, address: u32, bytes: &[u8]) {
    let mut value = vec![0u8; bytes.len()];
    // SAFETY: Unicorn only copies into this bounded, writable buffer.
    unsafe {
        assert_eq!(
            uc_mem_read(cpu.0, address.into(), value.as_mut_ptr(), value.len()),
            0
        );
    }
    assert_eq!(value, bytes);
}

fn nor_geometry(old: &Cpu, new: &Cpu, sym: &impl Fn(&str) -> u32) {
    // The stock probe walks three 36-byte entries ending at the pointer
    // loaded at Image+0x240b84. The pinned DT selects the middle entry.
    let chip = old.get(BASE + 0x24144c) - 2 * 36;
    name(old, chip, b"mx66l51235f\0");
    let desc = old.get(chip + 32);
    assert_eq!(old.get(desc), 0xc2201a);
    let sector = old.get(desc + 8);
    let count = old.get(desc + 12) & 0xffff;
    let aperture = 64 << 20;
    assert_eq!(sector * count, aperture);

    // Only multiplier 1 fits the 64 MiB window. Start after controller
    // access and stop before the next register read. The stock private
    // struct embeds struct mtd_info at +8, the port at +0.
    let base = OUT + 1024;
    old.write(base + 0x1e0, &1u32.to_le_bytes());
    old.set(R0 + 6, OUT + 2048);
    old.set(R0 + 8, base);
    old.set(R0 + 12, desc);
    let stock = run(old, BASE + 0x240d18, BASE + 0x240dd0, &[], false).1;
    assert!(stock.accesses.is_empty());
    let args = [base, aperture];
    let port = run(new, sym("mn_nor_geometry"), STOP, &args, false).1;
    assert_eq!(port, stock);

    // Compare the ARM32 mtd_info size, erasesize, writesize and
    // writebufsize fields. The port is explicitly a read-only ROM.
    for (offset, expected) in [(8, aperture), (12, 0), (16, 4096), (20, 1), (24, 256)] {
        assert_eq!(old.get(base + 8 + offset), expected);
        assert_eq!(new.get(base + offset), expected);
    }
    assert_eq!(new.get(base) & 0xff, 2); // MTD_ROM
    assert_eq!(new.get(base + 4), 0x1000); // MTD_NO_ERASE
    println!("AVH-GERDA-NOR-GEOMETRY-PASS");
}

fn ethernet(old: &Cpu, new: &Cpu, sym: &impl Fn(&str) -> u32) {
    // Stop at platform_device_register() to capture its actual argument.
    // Layouts here are the stock ARM32 platform_device and non-LPAE
    // 6.18 platform_device_info. The latter has a 32-byte struct resource.
    let (pdev, trace) = run(old, BASE + 0x595564, BASE + 0x21f2e4, &[], false);
    assert!(trace.accesses.is_empty());
    assert_eq!(pdev, BASE + 0x5cccf0);
    let info = sym("gerda_smsc_device");
    name(old, old.get(pdev), b"smsc911x\0");
    name(new, new.get(info + 12), b"smsc911x\0");
    assert_eq!(old.get(pdev + 4), 0);
    assert_eq!(new.get(info + 16), old.get(pdev + 4));
    assert_eq!(old.get(pdev + 0xe0), 2);
    assert_eq!(new.get(info + 24), old.get(pdev + 0xe0));
    let (orig, port) = (old.get(pdev + 0xe4), new.get(info + 20));
    name(old, old.get(orig + 8), b"smsc911x-memory\0");
    name(new, new.get(port + 8), b"smsc911x-memory\0");
    for (old_off, new_off, expected) in [
        (0, 0, 0x9c041804),
        (4, 4, 0x9c041950),
        (12, 12, 0x200),
        (28, 32, 124),
        (32, 36, 124),
        (36, 40, 0),
        (40, 44, 0x400),
    ] {
        assert_eq!(old.get(orig + old_off), expected);
        assert_eq!(new.get(port + new_off), expected);
    }
    // Polarity, output mode, 16-bit flag, shift, PHY and MAC.
    let (orig_cfg, port_cfg) = (old.get(pdev + 0x64), new.get(info + 28));
    assert_eq!(new.get(info + 32), 28);
    for (i, word) in [1, 1, 1, 0, 0, 0, 0].into_iter().enumerate() {
        let off = 4 * i as u32;
        assert_eq!(old.get(orig_cfg + off), word);
        assert_eq!(new.get(port_cfg + off), word);
    }

    let vm = OUT + 128;
    for (start, size, flags, irq, valid) in [
        (0x9c041804u32, 0x14d, 0x200u32, 124, false),
        (0x4e000000, 0xff, 0x200, 41, false),
        (0x4e000000, 0x10000, 0x400, 41, false),
        (0x4e000000, 0x10000, 0x200, 0, false),
        (0x4e000000, 0x10000, 0x200, 41, true),
    ] {
        new.write(vm, &start.to_le_bytes());
        new.write(vm + 4, &(start + size - 1).to_le_bytes());
        new.write(vm + 12, &flags.to_le_bytes());
        let (ret, trace) = run(
            new,
            sym("gerda_smsc_translate"),
            STOP,
            &[OUT, vm, irq],
            false,
        );
        assert!(trace.accesses.is_empty());
        if !valid {
            assert_eq!(ret as i32, -22);
            continue;
        }
        assert_eq!(ret, 0);
        assert_eq!(new.get(OUT), start);
        assert_eq!(new.get(OUT + 4), start + 0x14c);
        assert_eq!(new.get(OUT + 8), new.get(port + 8));
        assert_eq!(new.get(OUT + 12), 0x200);
        assert_eq!(new.get(OUT + 32), irq);
        assert_eq!(new.get(OUT + 36), irq);
        assert_eq!(new.get(OUT + 44), 0x400);
    }
    println!("AVH-GERDA-SMSC911X-PLATFORM-PASS");
}

fn cache(old: &Cpu, new: &Cpu, sym: impl Fn(&str) -> u32) {
    // gerda_map_io stores PHYS_OFFSET >> 12 in an init-data page. Permit
    // data writes to just that page in the emulated old image.
    extern "C" {
        fn uc_mem_protect(uc: Handle, addr: u64, len: usize, perms: u32) -> i32;
    }
    // SAFETY: 0xc05bf000 is wholly within the mapped stock ARM Image.
    unsafe {
        assert_eq!(uc_mem_protect(old.0, 0xc05bf000, 4096, 3), 0);
    }
    old.write(0xc05d31c4, &0xa6000000u64.to_le_bytes());
    run(old, BASE + 0x595398, BASE + 0x5953c8, &[], false);
    run(new, sym("gerda_l2_desc"), STOP, &[OUT, 0xa6000], false);
    for (i, val) in [0xfe000000, 0xa6000, 4096, 4].into_iter().enumerate() {
        let off = (i * 4) as u32;
        assert_eq!(old.get(0xc05bfc4c + off), val);
        assert_eq!(new.get(OUT + off), val);
    }
    for address in [0xc06083dc, 0xc06083e0, 0xc06083e4] {
        old.write(address, &IO.to_le_bytes());
    }
    new.write(sym("gerda_l2_base"), &IO.to_le_bytes());
    for (cpu, ptr) in [(old, 0xc06083e8), (new, sym("gerda_drain"))] {
        cpu.write(ptr, &(IO + 0xf00).to_le_bytes());
    }
    let reset = |slot: u32, ctrl: u32| {
        for cpu in [old, new] {
            cpu.write(IO, &[0; 4096]);
            cpu.write(IO, &ctrl.to_le_bytes());
            cpu.write(IO + 0x25c, &(slot << 8).to_le_bytes());
            cpu.write(IO + 0x2c0 + 4 * slot, &4u32.to_le_bytes());
        }
    };
    for (slot, ctrl) in [(0, 0), (1, 0x100), (2, 1), (3, 0x40)] {
        reset(slot, ctrl);
        old.set(R0 + 4, 0xc06083dc);
        let trace = run(
            old,
            BASE + 0x59515c,
            BASE + 0x5951a0,
            &[0, 0, IO],
            slot == 3,
        )
        .1;
        assert!(!trace.borrow);
        assert_eq!(
            trace,
            run(new, sym("gerda_l2_enable"), STOP, &[], slot == 3).1
        );
        assert_eq!(new.get(IO), ctrl | 1);
    }
    for (offset, name) in [(0x12980, "gerda_l2_sync"), (0x12bb8, "gerda_l2_flush_all")] {
        reset(2, 1);
        assert_eq!(
            run(old, BASE + offset, STOP, &[], false).1,
            run(new, sym(name), STOP, &[], false).1
        );
    }
    let ranges = [
        (0, 0),
        (128, 127),
        (0, 1),
        (0, 128),
        (1, 127),
        (127, 128),
        (127, 256),
        (128, 257),
        (1, 256),
        (1, 257),
        (0xfffff, 0x100001),
        (0xa6000000, 0xa6100000),
        (0xa6000080, 0xa6200000),
        (0xa6000023, 0xa6bffec1),
        (0xa62fff80, 0xa7300001),
        (0xa6300000, 0xa7b00000),
        (0xa6000000, 0xafc00000),
        (0xffffffe0, u32::MAX),
        (0xfffffe00, u32::MAX),
    ];
    for (offset, name) in [
        (0x12e4c, "gerda_l2_inv"),
        (0x12e38, "gerda_l2_clean"),
        (0x12e24, "gerda_l2_flush"),
    ] {
        let entry = sym(name);
        for (i, (start, end)) in ranges.into_iter().enumerate() {
            let retry = i == 15;
            reset(if retry { 3 } else { i as u32 % 4 }, 1);
            let trace = run(old, BASE + offset, STOP, &[start, end], retry).1;
            assert!(!trace.borrow);
            assert_eq!(
                trace,
                run(new, entry, STOP, &[start, end], retry).1,
                "{name} {start:#x}..{end:#x}"
            );
        }
    }
    println!("AVH-GERDA-L2-PASS");
}

// Run the machine initialization between its ioremap/iounmap calls.
// The addresses are offsets into the pinned 3.14 ARM Image.
fn boot_pins(old: &Cpu, new: &Cpu, sym: &impl Fn(&str) -> u32) {
    let setup = sym("gerda_boot_pins");
    let release = sym("gerda_backup_off");
    for seed in [0u32, u32::MAX, 0x96c34a5d, 0x693cb5a2] {
        for cpu in [old, new] {
            for off in [0x68, 0x70, 0x90, 0x108] {
                cpu.write(IO + off, &seed.rotate_left(off / 4).to_le_bytes());
            }
        }
        let mut stock = Vec::new();
        for (start, end, offset) in [
            (0x59527c, 0x5952c8, 0),
            (0x5952e4, 0x595308, 0x68),
            (0x595324, 0x595348, 0x108),
            (0x595364, 0x595388, 0x70),
            (0x12fc0, 0x12fe8, 0x70),
        ] {
            old.set(R0 + 4, IO + offset);
            let t = run(old, BASE + start, BASE + end, &[IO + offset], false).1;
            stock.extend(t.accesses);
        }
        let port = run(new, setup, STOP, &[IO, IO + 0x108], false).1;
        assert_eq!(stock.len(), 12);
        assert_eq!(port.accesses, stock, "boot pins {seed:#x}");
        // Only the first write of the stock backup-off ISR is meaningful.
        // Stop before its nonreturning back edge.
        let down = run(
            old,
            BASE + 0x12f68,
            BASE + 0x12f98,
            &[122, IO + 0x70],
            false,
        )
        .1;
        assert_eq!(down.accesses.len(), 2);
        assert_eq!(run(new, release, STOP, &[IO], false).1, down);
        for (off, set, clear) in [
            (0x68, 0, 1 << 7),
            (0x70, 0x10001, 1 << 22),
            (0x90, 1, 0),
            (0x108, 1 << 22, 0),
        ] {
            let expected = (seed.rotate_left(off / 4) | set) & !clear;
            assert_eq!(old.get(IO + off), expected);
            assert_eq!(new.get(IO + off), expected);
        }
    }
    // The backup-off handler never returns. Compare a bounded prefix.
    for cpu in [old, new] {
        cpu.write(IO + 0x70, &u32::MAX.to_le_bytes());
    }
    let stock = spin(old, BASE + 0x12f68, &[122, IO + 0x70], 400);
    let port = run(new, release, STOP, &[IO], false).1;
    assert!(stock.accesses.len() > 8);
    assert_eq!(stock.accesses[..2], port.accesses);
    assert!(stock.accesses[2..].iter().all(|x| *x == port.accesses[1]));
    println!("AVH-GERDA-BOOT-PINS-PASS");
}

#[path = "gpio-reference.rs"]
mod gpio_reference;

fn gpio(old: &Cpu, new: &Cpu, sym: &impl Fn(&str) -> u32) {
    let resource = sym("gerda_gpio_resource");
    for offset in [0, 4, 12] {
        assert_eq!(
            new.get(resource + offset),
            old.get(BASE + 0x5ccbd0 + offset)
        );
    }
    gpio_reference::board(old);
    // The old gpio_chip has its base word at +0x5c and its lock at +0x60.
    // Compare every valid line and both data states against synthetic banks.
    old.write(OUT + 0x5c, &IO.to_le_bytes());
    old.write(OUT + 0x60, &0u32.to_le_bytes());
    let mode = sym("gerda_gpio_mode");
    let write = sym("gerda_gpio_write");
    let sample = sym("gerda_gpio_sample");
    let direction = sym("gerda_gpio_direction");
    for pin in 0..195u32 {
        let bank = (pin / 32) * 4;
        let bit = 1u32 << (pin % 32);
        let seed = 0x5ac30f69u32.rotate_left(pin);
        for cpu in [old, new] {
            cpu.write(IO + bank, &seed.to_le_bytes());
            cpu.write(IO + 0x40 + bank, &(seed ^ bit).to_le_bytes());
            cpu.write(IO + 0x60 + bank, &seed.to_le_bytes());
            cpu.write(IO + 0x80 + bank, &(!seed).to_le_bytes());
        }
        for (output, entry) in [(0, 0x1f0084), (1, 0x1effe4)] {
            let trace = run(old, BASE + entry, STOP, &[OUT, pin, 0], false).1;
            assert_eq!(trace.accesses.len(), 4);
            assert_eq!(
                trace,
                run(new, mode, STOP, &[IO, pin, output], false).1,
                "direction write {pin}"
            );
            let dir = run(old, BASE + 0x1efef4, STOP, &[OUT, pin], false);
            assert_eq!(dir.0, 1 - output);
            assert_eq!(
                dir,
                run(new, direction, STOP, &[IO, pin], false),
                "direction read {pin}"
            );
            let data = run(old, BASE + 0x1efeac, STOP, &[OUT, pin], false);
            assert_eq!(
                data,
                run(new, sample, STOP, &[IO, pin], false),
                "sample {pin}"
            );
        }
        for value in [1, 0] {
            let trace = run(old, BASE + 0x1eff6c, STOP, &[OUT, pin, value], false).1;
            assert_eq!(trace.accesses.len(), 2);
            assert_eq!(
                trace,
                run(new, write, STOP, &[IO, pin, value], false).1,
                "output {pin}"
            );
            assert_eq!(new.get(IO + 0x60 + bank) & bit, value * bit);
        }
    }
    gpio_reference::banks(old, new, sym("gerda_gpio_banks"));
    println!("AVH-GERDA-GPIO-PASS");
}
