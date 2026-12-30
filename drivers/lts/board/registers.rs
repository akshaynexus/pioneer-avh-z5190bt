// Run the stock and LTS ARM callbacks with the same virtual MMIO window.
// A successful trace says nothing about the rates of the physical clocks.
include!("../../../tools/arm_cpu.rs");
use std::{env, fs, path::Path};

const BASE: u32 = 0xc0008000;
const IO: u32 = 0x02000000;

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
    let mut trace = Trace {
        borrow,
        ..Trace::default()
    };
    let mut hook = 0;
    cpu.set(SP, OUT + 3584);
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
        let rc = uc_emu_start(cpu.0, entry.into(), stop.into(), 300000, 10000);
        assert_eq!(uc_hook_del(cpu.0, hook), 0);
        assert_eq!(rc, 0, "ARM callback {entry:#x}, PC {:#x}", cpu.reg(PC));
    }
    assert_eq!(cpu.reg(PC), stop, "instruction limit");
    (cpu.reg(R0), trace)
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
    let sym = |name: &str| {
        let mut rows = map
            .lines()
            .filter(|s| s.split_whitespace().nth(2) == Some(name));
        let addr = rows
            .next()
            .unwrap_or_else(|| panic!("missing kernel symbol: {name}"));
        assert!(rows.next().is_none(), "ambiguous: {name}");
        u32::from_str_radix(&addr[..8], 16).unwrap()
    };
    assert_eq!(sym("_text"), BASE);
    let old = emulated(&uncompress(&fs::read(&args[2]).unwrap()), 0xc06083fc);
    let new = emulated(
        &fs::read(kernel.join("arch/arm/boot/Image")).unwrap(),
        sym("timer_base"),
    );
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
    for value in [0, 0x01, 0x36, 0x7f, 0x80, 0xa5, 0xff] {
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
    println!("AVH-GERDA-SIOEXT-PASS");
    gpio(&old, &new, &sym);
    if map.lines().any(|l| l.ends_with(" gerda_l2_base")) {
        cache(&old, &new, sym);
    }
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

fn gpio(old: &Cpu, new: &Cpu, sym: &impl Fn(&str) -> u32) {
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
    println!("AVH-GERDA-GPIO-PASS");
}
