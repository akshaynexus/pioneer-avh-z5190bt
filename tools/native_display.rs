//! Display path: the write-combining framebuffer window, per-slot damage and
//! partial copies that are interrupted.
use super::{
    stock_pattern, Board, Cpu, B, BACK_SLOT, BUSY, DIRTY, FB_WINDOW, FOCUS, FRAMES,
    FRONT_SLOT, IDLE, LOST, PENDING, PIXELS, PRESENT, R0, ROOT, STOCK_GFX_SEM, STOCK_WINDOW_ONLY, SURFACE,
    TOP, VISIBLE, WC_OFFSET, WM_DEPTH, WM_STACK_BASE,
};

const TABLE: u32 = 0xa000_0000;
const INVALIDATE: u32 = 0x1d1b88;
const SCREEN: usize = 840 * 480;

/// Same CP15 state as the reset code at 0x20100360..0x201004a4.
pub(crate) fn mmu(d: &Cpu, on: bool) {
    d.set_cp15(2, 0, TABLE); // TTBR0
    d.set_cp15(2, 2, 0); // TTBCR
    d.set_cp15(3, 0, u32::MAX); // DACR
    d.set_cp15(1, 0, if on { 0x00c5_1805 } else { 0x00c5_1804 });
}

fn sections(d: &Cpu) -> Vec<u32> {
    (0..4).map(|i| d.get(TABLE + 4 * (0xb1a + i))).collect()
}

/// The constructor adds the second window only on the exact stock setup.
pub(crate) fn window_mapping(image: &[u8], state: u32) -> String {
    const FAULT: [u32; 4] = [0xb1a0_0000, 0xb1b0_0000, 0xb1c0_0000, 0xb1d0_0000];
    type Change = fn(&Cpu);
    let cases: [(&str, bool, Change); 8] = [
        ("stock setup", true, |_| {}),
        ("MMU off", false, |d| d.set_cp15(1, 0, 0x00c5_1804)),
        ("TEX remapping", false, |d| d.set_cp15(1, 0, 0x10c5_1805)),
        ("access flag", false, |d| {
            // Keep every stock entry accessible under AFE.
            for i in 0..4096 {
                let pte = d.get(TABLE + 4 * i);
                if pte & 3 == 2 {
                    d.put(TABLE + 4 * i, pte | 1 << 10);
                }
            }
            d.set_cp15(1, 0, 0x20c5_1805);
        }),
        ("split tables", false, |d| {
            d.set_cp15(2, 1, TABLE); // TTBR1 covers RAM from here on.
            d.set_cp15(2, 2, 1);
        }),
        ("table attributes", false, |d| d.set_cp15(2, 0, TABLE | 0x6a)),
        ("window in use", false, |d| d.put(TABLE + 4 * 0xb1c, 0xb1c1_2002)),
        ("framebuffer moved", false, |d| d.put(TABLE + 4 * 0xa9d, 0xa2d1_2002)),
    ];
    for (label, mapped, change) in cases {
        let d = Board::boot_raw(image, false);
        mmu(&d, true);
        change(&d);
        let before = sections(&d);
        d.go(B + 0x1a54, B + 0x1a84);
        assert_eq!(d.get(state), super::COOKIE_VAL, "{label}: constructor failed");
        let after = sections(&d);
        if mapped {
            assert_eq!(before, FAULT, "{label}");
            // Section, XN, AP=3, TEX=1 C=0 B=0, not Shareable.
            assert_eq!(after, [0xa1a0_1c12, 0xa1b0_1c12, 0xa1c0_1c12, 0xa1d0_1c12], "{label}");
        } else {
            assert_eq!(after, before, "{label}: changed the page table");
        }
        // No other first-level entry may change.
        let fresh = Board::boot_raw(image, false);
        if matches!(label, "stock setup" | "MMU off") {
            let (a, b) = (d.bytes(TABLE, 0x4000), fresh.bytes(TABLE, 0x4000));
            let diff = (0..4096).filter(|i| a[4 * i..4 * i + 4] != b[4 * i..4 * i + 4]);
            assert_eq!(diff.count(), if mapped { 4 } else { 0 }, "{label}");
        }
    }
    "Stock table and CP15 state map four write-combining sections at 0xb1a00000. Seven other setups keep the table and Pioneer's window.".into()
}

/// Stores per window while `run` executes: (stock, write-combining) pixels,
/// and the bounding rows written.
fn stores<R>(b: &Board, run: impl FnOnce() -> R) -> (R, usize, usize) {
    let (mut stock, mut wc) = (0usize, 0usize);
    let end = FRAMES[1] + PIXELS as u32 - 1;
    let out = b.d.with_store_hook(
        FB_WINDOW,
        end,
        |_, size| stock += size as usize,
        || {
            b.d.with_store_hook(
                FB_WINDOW + WC_OFFSET,
                end + WC_OFFSET,
                |_, size| wc += size as usize,
                run,
            )
        },
    );
    (out, stock / 4, wc / 4)
}

/// Both slots hold Material, the stock graphics layer accepts a flush and the
/// Rust side has press feedback enabled.
fn shown(image: &[u8], state: u32) -> Board {
    show(Board::init(image, state))
}

fn show(b: Board) -> Board {
    const GFX: u32 = 0xa031_5920;
    b.start();
    b.present(0, true);
    b.present(1, true);
    b.d.put(GFX + 0xf4, 2);
    b.d.put(GFX + 0xf8, 1);
    b.d.put(STOCK_GFX_SEM, 1);
    for i in 1..=10 {
        b.tick(3000 + i * 17);
        if b.s(DIRTY) != 0 {
            b.present(0, true);
        }
    }
    b
}

/// One touch whose frame must flip directly. Returns the pixels written.
fn flip(b: &Board, ms: u32, kind: u32, x: u32, y: u32) -> usize {
    let slot = b.d.get(BACK_SLOT);
    let front = b.d.bytes(FRAMES[1 - slot as usize], PIXELS);
    let ((), stock, wc) = stores(b, || b.touch(ms, kind, x, y));
    assert_eq!(b.d.get(FRONT_SLOT), slot, "no direct flip at {ms}");
    assert!(
        b.d.bytes(FRAMES[1 - slot as usize], PIXELS) == front,
        "wrote into the displayed buffer at {ms}"
    );
    let mut screen = b.d.bytes(FRAMES[slot as usize], PIXELS);
    for p in screen.chunks_exact_mut(4) {
        p.swap(0, 2);
    }
    assert!(
        screen == b.d.bytes(b.s(SURFACE), PIXELS),
        "slot {slot} differs from the Rust canvas at {ms}"
    );
    assert_eq!((b.s(DIRTY), b.s(VISIBLE), b.s(BUSY)), (0, 1, 0));
    let (used, unused) = if STOCK_WINDOW_ONLY.get() { (stock, wc) } else { (wc, stock) };
    assert_eq!(unused, 0, "{unused} pixels went through the wrong window");
    used
}

pub(crate) fn slot_damage(image: &[u8], state: u32) -> String {
    let b = shown(image, state);
    flip(&b, 3200, 0, 44, 144);
    let second = flip(&b, 3217, 1, 44, 144); // Opens the equalizer.
    assert_eq!(second, SCREEN, "a new page must cover the whole slot");
    b.tick(3500);
    for i in 0..4 {
        b.tick(3520 + 17 * i);
    }
    // Dragging a band changes one rectangle. The first copies also carry what
    // the other slot has not shown yet, then the cost settles.
    let mut costs = vec![flip(&b, 3700, 0, 128, 141)];
    for (i, y) in [130, 120, 110, 100, 112, 124].into_iter().enumerate() {
        costs.push(flip(&b, 3720 + 17 * i as u32, 0, 128, y));
    }
    let steady = *costs.last().unwrap();
    assert!(steady > 0 && steady < SCREEN * 4 / 5, "steady drag copied {steady} pixels: {costs:?}");

    // Stock content the presenter never saw, outside the changed rectangle.
    // One kept tile satisfies the witness, so the probes have to notice.
    let back = FRAMES[b.d.get(BACK_SLOT) as usize];
    let from = 400 * 840 * 4;
    b.d.write(back + from as u32, &stock_pattern(0xda3a_6e00)[from..]);
    b.d.write(back, &stock_pattern(0x0da3_a6e1)[..13 * 840 * 4]);
    let full = flip(&b, 3850, 0, 128, 118);
    assert_eq!(full, SCREEN, "skipped tiles that stock had overwritten");
    flip(&b, 3870, 0, 128, 110);
    assert!(flip(&b, 3890, 0, 128, 118) < SCREEN);

    // A stock Home repaint goes through the other path and is covered whole.
    b.d.put(IDLE, 0);
    b.touch(3910, 0, 128, 104);
    b.d.put(IDLE, 0x505);
    let (_, stock, wc) = stores(&b, || b.present(0, true));
    let (used, unused) = if STOCK_WINDOW_ONLY.get() { (stock, wc) } else { (wc, stock) };
    assert_eq!((used, unused), (SCREEN, 0), "repaint must be one write-only copy");
    flip(&b, 3930, 0, 128, 112);
    flip(&b, 3950, 0, 128, 120);
    assert!(flip(&b, 3970, 0, 128, 126) < SCREEN);
    b.touch(3990, 1, 128, 126);
    format!("Pixels per drag frame {costs:?} of {SCREEN}. Both slots matched the canvas after every flip, and overwritten slots were copied whole.")
}

/// The controller runs its NEON loops only after the check approves them, and
/// the screens do not depend on that.
pub(crate) fn neon_gate(image: &[u8], state: u32) -> String {
    const SAVES_NEON: u32 = 0xa0d9_1128; // Set by the stock kernel's VFP setup.
    const FPEXC: i32 = 4; // UC_ARM_REG_FPEXC
    const ACCESS: u32 = 0x00f0_0000;
    let env = std::env::var("AVH_NEON").expect("missing AVH_NEON addresses");
    let mut env = env.split(' ').map(|v| v.parse::<u32>().expect("address"));
    let (flag, check) = (env.next().unwrap(), env.next().unwrap());
    let screens = |allowed: bool| {
        let b = Board::init(image, state);
        b.d.put(SAVES_NEON, allowed.into());
        b.d.grant_vfp(); // These fixtures skip the boot code that does this.
        let b = show(b);
        assert_eq!(b.d.bytes(flag, 1), [u8::from(allowed)], "gate after opening");
        let mut out = vec![b.d.bytes(b.s(SURFACE), PIXELS)];
        let mut ms = 3200;
        // Settings, a category, the equalizer and a drag, with every slide.
        for (x, y) in [(58, 432), (284, 104), (58, 144), (128, 141), (58, 48)] {
            b.touch(ms, 0, x, y);
            b.touch(ms + 33, 1, x, y);
            for i in 1..=17 {
                b.tick(ms + 33 + 17 * i);
                out.push(b.d.bytes(b.s(SURFACE), PIXELS));
            }
            ms += 600;
        }
        (b, out)
    };
    let (b, neon) = screens(true);
    let (_, portable) = screens(false);
    for (i, (a, b)) in neon.iter().zip(&portable).enumerate() {
        assert!(a == b, "screen {i} differs with NEON");
    }
    // Each missing condition alone must turn the loops off again.
    let approve = |label: &str, want: u32| {
        assert_eq!(b.d.run(check - B, 0, &[]), want, "{label}");
        assert_eq!(b.d.bytes(flag, 1), [want as u8], "{label}");
    };
    approve("everything present", 1);
    for count in [0, 2, 0xffff_ffff] {
        b.d.put(SAVES_NEON, count);
        approve("kernel does not save NEON", 0);
    }
    b.d.put(SAVES_NEON, 1);
    for access in [0, 0x0030_0000, 0x00c0_0000, 0x0050_0000] {
        b.d.set_cp15(1, 2, access);
        approve("no coprocessor access", 0);
    }
    b.d.set_cp15(1, 2, ACCESS);
    b.d.set(FPEXC, 0);
    approve("FPEXC.EN clear", 0);
    b.d.set(FPEXC, 1 << 30);
    approve("restored", 1);
    format!("{} screens identical with and without NEON. Each missing condition turned it off.", neon.len())
}

pub(crate) fn lost_partial_copy(image: &[u8], state: u32) -> String {
    type Act = fn(&Board);
    let cases: [(&str, Act, Act); 5] = [
        ("camera byte", |b| b.d.write(0xa040_3ade, &[1]), |b| b.d.write(0xa040_3ade, &[0])),
        ("call window", |b| b.d.put(TOP, 50), |b| b.d.put(TOP, 43)),
        (
            "popup",
            |b| {
                b.d.put(WM_DEPTH, 2);
                b.d.put(WM_STACK_BASE + 4, ROOT + 0x100);
            },
            |b| {
                b.d.put(WM_DEPTH, 1);
                b.d.put(WM_STACK_BASE + 4, 0);
            },
        ),
        ("accelerator", |b| b.d.put(IDLE, 0), |b| b.d.put(IDLE, 0x505)),
        ("stock draw", |b| b.d.put(PENDING, 1), |_| {}),
    ];
    for (i, (label, lose, restore)) in cases.into_iter().enumerate() {
        let b = shown(image, state);
        flip(&b, 3200, 0, 44, 144);
        flip(&b, 3217, 1, 44, 144);
        b.tick(3500);
        let mut ms = 3700;
        for y in [141, 130, 120, 110] {
            flip(&b, ms, 0, 128, y);
            ms += 17;
        }
        let slot = b.d.get(BACK_SLOT);
        let front = b.d.bytes(FRAMES[1 - slot as usize], PIXELS);
        let window = if STOCK_WINDOW_ONLY.get() { 0 } else { WC_OFFSET };
        let mut written = 0u32;
        let mut repaints = 0;
        b.d.with_code_hook(
            B + INVALIDATE,
            B + INVALIDATE,
            |_| repaints += 1,
            || {
                b.d.with_store_hook(
                    FB_WINDOW + window,
                    FRAMES[1] + PIXELS as u32 - 1 + window,
                    |_, _| {
                        written += 1;
                        if written == 30_000 {
                            lose(&b);
                        }
                    },
                    || b.touch(ms, 0, 128, 104),
                )
            },
        );
        assert!(written >= 30_000, "{label}: copy ended after {written} pixels");
        assert_eq!(b.d.get(BACK_SLOT), slot, "{label}: flipped an interrupted copy");
        assert!(b.d.bytes(FRAMES[1 - slot as usize], PIXELS) == front, "{label}: front changed");
        assert_eq!((b.s(VISIBLE), b.s(LOST), b.s(BUSY)), (0, 1, 0), "{label}");
        assert_eq!(repaints, 1, "{label}: no stock redraw requested");

        // Even with stock's draw flag up, the half-written slot never flips.
        b.d.put(PENDING, 1);
        let pc = PRESENT[0];
        assert_eq!(b.call(pc, pc + 4, &[0]), 1);
        assert_eq!(b.d.get(BACK_SLOT), slot, "{label}: flipped the interrupted slot");

        // The new owner's complete frame does, byte for byte.
        let fresh = stock_pattern(0x1057_0000 + i as u32);
        b.d.write(FRAMES[slot as usize], &fresh);
        assert_eq!(b.call(pc, pc + 4, &[0]), 1);
        if label != "accelerator" {
            assert_eq!(b.d.get(FRONT_SLOT), slot, "{label}: priority frame blocked");
            assert!(b.d.bytes(FRAMES[slot as usize], PIXELS) == fresh, "{label}: priority frame changed");
        }
        restore(&b);

        // A new grant starts from whole copies of both slots.
        ms += 50;
        b.touch(ms, 1, 128, 104);
        assert_eq!(b.s(FOCUS), 0, "{label}: kept the grant");
        ms += 50;
        b.tick(ms);
        ms += 2100;
        b.tick(ms);
        b.present(0, true);
        b.present(1, true);
        assert_eq!(b.d.reg(R0), 1);
    }
    "Camera, call, popup, busy graphics and a stock draw during a partial copy each kept the old frame up, then passed the new owner's frame untouched.".into()
}
