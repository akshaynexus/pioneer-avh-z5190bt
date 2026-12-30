//! Run the India 8.11 time alignment UI paths against isolated STSMNG RAM.
//! The only skipped calls draw controls. Stop before the stock message queue.
include!("arm_cpu.rs");

const B: u32 = 0x200f_e600;
const BANK: u32 = 0xa041_5164;
const QUEUE: u32 = B + 0x26cc70;

fn run(cpu: &Cpu, start: u32, stop: u32) {
    // SAFETY: the CPU owns the mapped read-only code, RAM and isolated stack.
    let rc = unsafe { uc_emu_start(cpu.0, start.into(), stop.into(), 100_000, 2_000) };
    assert_eq!((rc, cpu.reg(PC)), (0, stop), "entry {start:#x}");
}

fn start(cpu: &Cpu, off: u32, stop: u32) {
    cpu.set(SP, OUT + 0xf00);
    cpu.set(LR, STOP);
    cpu.set(R0 + 6, 0); // Single tap, no autorepeat.
    run(cpu, B + off, stop);
}

fn main() {
    let stock = std::fs::read("firmware/CVJ2791-G.avh").unwrap();
    let d = Cpu::new(false);
    d.load(B + 0x1a00, &stock[0x1a00..0x56d000]);
    d.map(0xa041_5000, 0x44000, 3);
    d.map(0xa055_3000, 4096, 3);
    d.write(BANK - 4, &[0x10]); // Stock display getter selects bank 0.
    d.write(BANK + 0x1c4ab, &[0, 1, 80, 139, 140, 2, 2]);
    for (off, expected) in [
        (0x285d84, 0),
        (0x285d6c, 1),
        (0x285d54, 80),
        (0x285d3c, 139),
        (0x285d24, 140),
        (0x285db4, 2),
        (0x285d9c, 2),
    ] {
        start(&d, off, STOP);
        assert_eq!(d.reg(R0), expected, "getter {off:#x}");
    }
    for seat in 0..=5 {
        d.write(BANK + 0x1c4b1, &[seat]);
        start(&d, 0x41d2ac, STOP);
        assert_eq!(d.reg(R0), u32::from(matches!(seat, 2 | 3)));
    }
    for (mode, command) in [(1, 23), (2, 24)] {
        d.write(BANK + 0x1c4b0, &[mode]);
        start(&d, 0x41fb70, B + 0x30ecbc);
        run(&d, d.reg(LR), QUEUE);
        let msg = d.reg(R0);
        assert_eq!(d.get(msg), 0x002d_8000 | (command << 24));
        assert_eq!(d.get(msg + 4) & 255, 0);
        assert_eq!(d.get(msg + 12) & 255, 0);
    }
    // The step handlers return via pop {r3-r7, pc} when a tap is blocked.
    d.write(OUT + 0xf00 + 20, &STOP.to_le_bytes());
    d.write(0xa055_33bc, &[50; 5]);
    d.write(BANK + 0x1c4b1, &[2]);
    for mode in [1, 2] {
        d.write(BANK + 0x1c543, &[mode]);
        // Rear and subwoofer assignments come from the actual stock getters.
        d.write(BANK + 0x1c498, &[1]);
        d.write(BANK + 0x1c4c3, &[2]);
        for (code, off) in [
            0x41f55c, 0x41f87c, 0x41f690, 0x41f9b0, 0x41f5f0, 0x41f910, 0x41f724, 0x41fa44,
            0x41f7c4, 0x41fae4,
        ]
        .into_iter()
        .enumerate()
        {
            // Change only the selected UI field. This verifies channel order
            // and polarity independently of the packet emitted below.
            let ui_step = 0xa055_33bc + code as u32 / 2;
            d.write(ui_step, &[if code & 1 == 0 { 0 } else { 140 }]);
            start(&d, off, STOP);
            d.write(ui_step, &[50]);
            let paint = if code & 1 == 0 { 0x41c408 } else { 0x41c490 };
            start(&d, off, B + paint);
            run(&d, d.reg(LR), QUEUE);
            let msg = d.reg(R0);
            assert_eq!(d.get(msg), 0x032e_8000);
            assert_eq!(d.get(msg + 4) & 255, 3);
            let payload = d.get(d.get(msg + 8)).to_le_bytes();
            assert_eq!(&payload[..3], &[0, mode - 1, code as u8]);
            assert_eq!(d.get(msg + 12) & 255, 0);
        }
    }
    d.write(BANK + 0x1c543, &[1]); // Standard
    for (field, value, off) in [
        (0x1c498, 2, 0x41f5f0), // Rear assigned to Sub
        (0x1c4c3, 1, 0x41fae4), // Sub disabled
        (0x1c4b0, 1, 0x41f87c), // TA off
    ] {
        d.write(BANK + field, &[value]);
        start(&d, off, STOP);
    }
    println!("Stock TA getters, seats, bounds, output locks, both switches and 20 step packets passed.");
}
