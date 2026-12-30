//! Packaged-image ARMv7-A Unicorn regressions for Material Home touch
//! interoperability on India AVH-Z5190BT 8.11 (`CVJ2791-G`).
//!
//! Submodule of `tools/native-check.rs`. Exercises stock ARM32 touch routines
//! (`0x313e10`, `0x313e2c`, `0x214b0c`, `0x2144c8`, `0x22c500`, `0x362004`,
//! `0x325af0`, `0x1d1ca4`, `0x1d0fb4`) alongside packaged `avh_dispatch`,
//! `avh_drain`, and `avh_present` hooks across both panel-width strap modes.
//!
//! Scope: CPU-only software fixture against local images; never a physical
//! touchscreen, panel, USB, or in-car test.
use std::cell::{Cell, RefCell};

use super::{
    Board, B, BUSY, CLAIMED, DIRTY, DISABLED, DISPATCH, FLOOR, FOCUS, LIGHT_CTX, LR, MSG, OUT,
    PAGE, PC, PIC_BOOT_DONE, PRESSED, R0, REDRAW_INHIBIT, REVISION, ROOT, SOUND, SP, STACK_TOP,
    STOP, TICK_MS, TOP, UI_TCB, VISIBLE, WM_DEPTH, WM_STACK_BASE,
};

// Verified India 8.11 stock addresses and service boundaries.
const STRAP_REG: u32 = 0x9c05_6050;
const STOCK_WIN_OPEN: u32 = 0x2042_4fbc;
const STOCK_WIN_CLOSE: u32 = 0x2042_5270;
const STOCK_SELECT_SOURCE: u32 = 0x2045_fe90;
const STOCK_AAP_SHOW: u32 = 0x2046_3ba0;
const ARM_BX_LR: u32 = 0xe12f_ff1e;

// Verified India 8.11 stock status-manager / light-readback RAM addresses.
const STSMNG_CFG_PTR: u32 = 0xa040_3758;
const STSMNG_CFG_BUF: u32 = 0xa05a_0000;
const STSMNG_COMMON: u32 = 0xa040_3abc;
const STSMNG_DISP_SEL: u32 = 0xa041_5160;
const STSMNG_DISP: u32 = 0xa041_5164;
const STSMNG_TEXT_SEL: u32 = 0xa045_8a58;
const USB_CONNECTED_FLAG: u32 = 0xa000_73a8;
const USB_DEV_TYPE_RAW: u32 = 0xa000_73ac;
const IDL_STATE_BYTE: u32 = 0xa008_8695;
const AAP_DISALLOW_FLAG: u32 = 0xa047_0198;

const AVAIL_ALL: [u8; 4] = [1 << 6, (1 << 1) | (1 << 3), 1 << 4, 0];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Handoff {
    SelectSource(u32, u32),
    WinOpen(u32, u32, u32, u32),
    WinClose(u32, u32),
    AapShow(u32),
}

fn rd16(b: &Board, addr: u32) -> u16 {
    let raw = b.d.bytes(addr, 2);
    u16::from_le_bytes([raw[0], raw[1]])
}

fn wr16(b: &Board, addr: u32, val: u16) {
    b.d.write(addr, &val.to_le_bytes());
}

fn set_strap(b: &Board, wide_840: bool) {
    b.d.put(STRAP_REG, if wide_840 { 1 << 20 } else { 0 });
    b.d.run(0x313e2c, 0, &[]);
    assert_eq!(b.d.run(0x313e10, 0, &[]), u32::from(!wide_840));
    assert_eq!(b.d.get(0xa000_96e0), u32::from(!wide_840));
}

/// Run stock `0x325af0(down, 0, raw_xy)` up to `0x319f4c`, copy the 16-byte
/// message to `MSG`, and return `(kind, target, x, y)`.
fn produce_raw(b: &Board, down: u32, raw_x: i16, raw_y: i16) -> (u32, u32, i32, i32) {
    let d = &b.d;
    d.put(OUT, u32::from(raw_x as u16) << 16);
    d.put(OUT + 4, u32::from(raw_y as u16));
    let p = d.run(0x325af0, 0x319f4c, &[down, 0, OUT]);
    let msg = (d.get(p), d.get(p + 4), d.get(p + 8) as i32, d.get(p + 12) as i32);
    d.write(MSG, &d.bytes(p, 16));
    msg
}

fn dispatch_msg_swallowed(b: &Board, ms: u32, msg: (u32, u32, i32, i32)) {
    b.write_msg(msg.0, msg.1, msg.2 as u32, msg.3 as u32);
    b.d.put(TICK_MS, ms);
    assert_eq!(b.call(DISPATCH, DISPATCH + 4, &[0, MSG]), 0);
}

fn touch_msg(b: &Board, ms: u32, msg: (u32, u32, i32, i32)) {
    dispatch_msg_swallowed(b, ms, msg);
    b.tick(ms);
}

fn touch_raw(b: &Board, ms: u32, down: u32, raw_x: i16, raw_y: i16) -> (u32, u32, i32, i32) {
    let msg = produce_raw(b, down, raw_x, raw_y);
    b.d.put(TICK_MS, ms);
    assert_eq!(b.call(DISPATCH, DISPATCH + 4, &[0, MSG]), 0);
    b.tick(ms);
    msg
}

fn tap_ui(b: &Board, ms: u32, wide: bool, ui_x: i32, ui_y: i32) {
    let raw_x = if wide { ui_x } else { ui_x - 20 } as i16;
    touch_raw(b, ms, 1, raw_x, ui_y as i16);
    touch_raw(b, ms + 60, 0, raw_x, ui_y as i16);
}

/// Run stock `0x362004` (Task-16 -> `0x325af0` producer) with a 20-byte input
/// packet and capture every 16-byte UI event submitted to `0x319f4c`.
fn run_stock_362004(
    b: &Board,
    pkt_type: u8,
    count: u8,
    status: u8,
    x: u16,
    y: u16,
) -> Vec<(u32, u32, i32, i32)> {
    let mut pkt = [0u8; 20];
    pkt[2] = pkt_type;
    pkt[3] = count;
    pkt[8] = status;
    pkt[10..12].copy_from_slice(&x.to_le_bytes());
    pkt[12..14].copy_from_slice(&y.to_le_bytes());
    b.d.write(OUT + 0x400, &pkt);
    let emitted = RefCell::new(Vec::new());
    let d = &b.d;
    d.with_code_hook(
        B + 0x319f4c,
        B + 0x319f4c,
        |_| {
            let p = d.reg(R0);
            emitted.borrow_mut().push((
                d.get(p),
                d.get(p + 4),
                d.get(p + 8) as i32,
                d.get(p + 12) as i32,
            ));
            d.set(R0, 0);
            d.set(PC, d.reg(LR));
        },
        || {
            d.run(0x362004, 0, &[OUT + 0x400]);
        },
    );
    emitted.into_inner()
}

/// Phase 1: Both width strap modes (compact 800px & wide 840px), stock
/// calibration/crop/dispatch alignment, genuine `0x362004` release caching,
/// 125 ms repeat cadence, and real Material tap/slider operation.
fn width_straps_and_stock_producer(image: &[u8], state: u32) {
    for wide in [false, true] {
        let label = if wide { "wide-840" } else { "compact-800" };
        let b = Board::init(image, state);
        set_strap(&b, wide);

        // Verify touch width (0x214b0c) and 4-zone X table (0xa000_7320) + 0x2144c8 clamp.
        b.d.run(0x214b0c, 0x214b40, &[]);
        let touch_w = rd16(&b, 0xa0c1_cc94);
        assert_eq!(touch_w, if wide { 840 } else { 800 }, "{label}: touch width");
        b.d.run(0x214b44, if wide { 0x214ba0 } else { 0x214ca0 }, &[]);
        assert_eq!(
            (rd16(&b, 0xa000_7320), rd16(&b, 0xa000_7322)),
            if wide { (0, 209) } else { (1, 199) },
            "{label}: zone 0 bounds"
        );
        assert_eq!(
            (rd16(&b, 0xa000_732c), rd16(&b, 0xa000_732e)),
            if wide { (630, 839) } else { (600, 799) },
            "{label}: zone 3 bounds"
        );
        wr16(&b, 0xa01c_3780 + 124, 0);
        wr16(&b, 0xa01c_3780 + 126, 0);
        let c0 = b.d.run(0x2144c8, 0, &[0, 0]);
        assert_eq!(
            (c0 & 0xffff, c0 >> 16),
            if wide { (0, 1) } else { (1, 1) },
            "{label}: calibrated (0,0) clamp"
        );
        wr16(&b, 0xa01c_3780 + 124, 3);
        wr16(&b, 0xa01c_3780 + 126, 3);
        let ce = b.d.run(0x2144c8, 0, &[(480u32 << 16) | u32::from(touch_w), 0]);
        assert_eq!(
            (ce & 0xffff, ce >> 16),
            (u32::from(touch_w) - 1, 479),
            "{label}: calibrated max-edge clamp"
        );

        // Verify display crop 0x22c500 -> 0x95d90(layer=12, width, height, x_src).
        wr16(&b, 0xa031_d6a0 + 920, 840);
        wr16(&b, 0xa031_d6a0 + 0x39a, 480);
        b.d.put(0xa031_d6a0 + 0x390, 0);
        b.d.put(0xa031_d6a0 + 0x394, 0);
        let crop_args = Cell::new(None);
        b.d.with_code_hook(
            B + 0x95d90,
            B + 0x95d90,
            |_| {
                crop_args.set(Some((
                    b.d.reg(R0),
                    b.d.reg(R0 + 1),
                    b.d.reg(R0 + 2),
                    b.d.reg(R0 + 3),
                )));
                b.d.stop();
            },
            || {
                b.d.set(SP, 0xa069_cdd0);
                b.d.set(LR, STOP);
                b.d.set(R0, 1);
                b.d.set(R0 + 1, 0);
                b.d.set(R0 + 2, 0);
                b.d.set(R0 + 3, 255);
                let _ = b.d.emu(B + 0x22c500, STOP, 5_000_000);
            },
        );
        assert_eq!(
            crop_args.get(),
            Some(if wide {
                (12, 840, 480, 0)
            } else {
                (12, 800, 480, 20)
            }),
            "{label}: display crop mismatch"
        );

        // Verify genuine 0x362004 -> 0x325af0 flow: DOWN, 125ms repeat (kind=0),
        // and zeroed Task-20/16 release packet reusing cached coords with kind=1.
        let inset: i32 = if wide { 0 } else { 20 };
        wr16(&b, 0xa019_236c + 20, 125);
        let ev_down = run_stock_362004(&b, 3, 1, 1, (468 - inset) as u16, 264);
        let ev_rep = run_stock_362004(&b, 3, 2, 1, (615 - inset) as u16, 264);
        let ev_up = run_stock_362004(&b, 0, 0, 0, 0, 0);
        assert_eq!(ev_down, vec![(0, 0, 468, 264)], "{label}: 0x362004 DOWN");
        assert_eq!(ev_rep, vec![(0, 0, 615, 264)], "{label}: 0x362004 125ms repeat");
        assert_eq!(
            ev_up,
            vec![(1, 0, 615, 264)],
            "{label}: 0x362004 release must reuse cached coords"
        );
        assert_eq!(
            rd16(&b, 0xa019_236c + 20),
            125,
            "{label}: Home repeat interval must remain 125ms"
        );

        // Drive Material Home with those genuine producer outputs on both widths.
        b.start();
        b.present(0, true);
        // Left-edge rail tap (compact calibrated min x=21, wide edge x=5).
        tap_ui(&b, 3200, wide, if wide { 5 } else { 21 }, 144);
        assert_eq!(b.s(PAGE), 1, "{label}: left rail edge tap failed");
        b.present(1, true);

        // Replay the exact 0x362004 DOWN -> 125ms repeat -> cached UP on Bass slider.
        let rev0 = b.s(REVISION);
        let snd0 = b.s(SOUND);
        touch_msg(&b, 3400, ev_down[0]);
        touch_msg(&b, 3525, ev_rep[0]);
        assert_eq!(b.s(REVISION), rev0, "{label}: slider committed before UP");
        touch_msg(&b, 3600, ev_up[0]);
        assert_ne!(b.s(REVISION), rev0, "{label}: EQ slider did not commit on cached UP");
        assert_ne!(b.s(SOUND), snd0);
        b.present(0, true);

        // Rightmost 13th EQ band (band 12, x=776) vertical drag at 125ms cadence.
        let rev1 = b.s(REVISION);
        let b_down = run_stock_362004(&b, 3, 1, 1, (776 - inset) as u16, 141);
        let b_rep = run_stock_362004(&b, 3, 2, 1, (776 - inset) as u16, 105);
        let b_up = run_stock_362004(&b, 0, 0, 0, 0, 0);
        touch_msg(&b, 3800, b_down[0]);
        touch_msg(&b, 3925, b_rep[0]);
        touch_msg(&b, 4000, b_up[0]);
        assert_ne!(b.s(REVISION), rev1, "{label}: band 12 vertical drag failed");
        b.present(1, true);
    }
}

/// Phase 2: Anomalous zero-coordinate releases (`(20, 0)` compact / `(0, 0)`
/// wide) and anomalous zero-coordinate presses must reject/cancel safely
/// without firing any target or promoting invalid input to a command.
fn anomalous_zero_coord_rejection(image: &[u8], state: u32) {
    for wide in [false, true] {
        let label = if wide { "wide-840" } else { "compact-800" };
        let b = Board::init(image, state);
        set_strap(&b, wide);
        b.start();
        b.present(0, true);

        b.tick(3100); // settle initial telemetry before cancellation tests
        if b.s(DIRTY) != 0 {
            b.present(1, true);
        }

        // 2A. Press valid Equalizer rail tap target, release with anomalous raw (0, 0)
        //     -> compact (20, 0) or wide (0, 0): must NOT navigate or retire.
        let zero_x = if wide { 0 } else { 20 };
        let rev0 = b.s(REVISION);
        touch_raw(&b, 3200, 1, if wide { 44 } else { 24 }, 144);
        assert_eq!(b.s(PRESSED), 1, "{label}: expected PRESSED=1 on rail down");
        let z_up = touch_raw(&b, 3260, 0, 0, 0);
        assert_eq!(z_up, (1, 0, zero_x, 0), "{label}: expected zero-coord UP");
        assert_eq!(b.s(PAGE), 0, "{label}: zero-coord UP fired Equalizer navigation");
        assert_eq!(b.s(REVISION), rev0, "{label}: zero-coord UP mutated revision");
        assert_eq!(b.s(PRESSED), 0, "{label}: PRESSED not cleared after zero-coord UP");
        assert_eq!(b.s(CLAIMED), 0, "{label}: CLAIMED not cleared after zero-coord UP");
        assert_eq!(b.s(DISABLED), 0);
        assert_eq!(b.s(VISIBLE), 1);

        // 2B. Anomalous zero-coord DOWN followed by repeated valid kind=0 and UP
        //     must never promote hidden/invalid input into a command.
        touch_raw(&b, 3400, 1, 0, 0);
        touch_raw(&b, 3525, 1, if wide { 44 } else { 24 }, 144);
        touch_raw(&b, 3600, 0, if wide { 44 } else { 24 }, 144);
        assert_eq!(b.s(PAGE), 0, "{label}: zero-coord DOWN promoted into navigation");
        assert_eq!(b.s(PRESSED), 0);
        assert_eq!(b.s(CLAIMED), 0);
        assert_eq!(b.s(DISABLED), 0);

        // 2C. Valid drag on Display Brightness slider terminated by anomalous
        //     zero-coord UP must cancel safely without committing.
        tap_ui(&b, 3800, wide, 44, 330);
        assert_eq!(b.s(PAGE), 3, "{label}: follow-up tap to Display failed");
        b.present(1, true);
        let rev_disp = b.s(REVISION);
        let inset = if wide { 0 } else { 20 };
        touch_raw(&b, 4000, 1, (300 - inset) as i16, 247);
        touch_raw(&b, 4125, 1, (680 - inset) as i16, 247);
        touch_raw(&b, 4200, 0, 0, 0);
        assert_eq!(
            b.s(REVISION),
            rev_disp,
            "{label}: zero-coord UP committed Brightness slider"
        );
        assert_eq!(b.s(PRESSED), 0);
        assert_eq!(b.s(CLAIMED), 0);
        assert_eq!(b.s(DISABLED), 0);
        if b.s(DIRTY) != 0 {
            b.present(0, true);
        }

        // Subsequent legitimate tap must still work cleanly.
        tap_ui(&b, 4400, wide, 44, 51);
        assert_eq!(b.s(PAGE), 0, "{label}: legitimate tap failed after zero-coord UP");
        assert_eq!(b.s(DISABLED), 0);
    }
}

/// Phase 3: Held/repeated `kind == 0` after an invalid, out-of-range, or `-99`
/// sentinel press or mid-gesture move must be ignored through `UP` with zero
/// phantom `MATERIAL_DOWN`.
fn sentinel_and_oob_ignored_through_up(image: &[u8], state: u32) {
    let b = Board::init(image, state);
    b.start();
    b.present(0, true);

    b.tick(3100); // settle initial telemetry before sentinel tests
    if b.s(DIRTY) != 0 {
        b.present(1, true);
    }

    // 3A. Invalid/sentinel initial kind==0 (-99 -> compact -79) followed by
    //     held repeated kind==0 on a single real button, then UP (both EQ and Pioneer).
    let s0 = touch_raw(&b, 3200, 1, -99, -99);
    assert_eq!(s0, (0, 0, -79, -99));
    assert_eq!(b.s(PRESSED), 0);
    b.touch(3325, 0, 44, 144); // held repeat over Equalizer rail
    b.touch(3450, 1, 44, 144); // release on same target
    assert_eq!(b.s(PAGE), 0, "initial sentinel press allowed phantom EQ navigation");
    assert_eq!(b.s(PRESSED), 0);
    assert_eq!(b.s(CLAIMED), 0);

    touch_raw(&b, 3550, 1, -99, -99);
    b.touch(3675, 0, 545, 42); // held repeat over Pioneer button
    b.touch(3740, 1, 545, 42); // release on same target
    assert_eq!(
        (b.s(DISABLED), b.s(VISIBLE)),
        (0, 1),
        "phantom Pioneer exit"
    );
    assert_ne!(b.s(FOCUS), 0);
    assert_eq!(b.s(PRESSED), 0);
    assert_eq!(b.s(CLAIMED), 0);

    // 3B. Valid initial kind==0 -> mid-gesture sentinel (-99 -> -79) kind==0 ->
    //     held repeated kind==0 on Equalizer rail (including >3s total hold) -> UP.
    b.touch(3900, 0, 100, 42);
    assert_eq!(b.s(PRESSED), 1);
    assert_eq!(b.s(CLAIMED), 1);
    touch_raw(&b, 4025, 1, -99, -99);
    assert_eq!(b.s(PRESSED), 0, "mid-gesture sentinel did not cancel active press");
    b.touch(5500, 0, 44, 144); // held repeat (+1475ms)
    b.touch(7100, 0, 44, 144); // held repeat (+1600ms, >3000ms since initial sentinel)
    b.touch(7200, 1, 44, 144); // release on Equalizer rail
    assert_eq!(b.s(PAGE), 0, "mid-gesture sentinel allowed phantom DOWN to EQ");
    assert_eq!(b.s(DISABLED), 0);
    assert_eq!(b.s(PRESSED), 0);
    assert_eq!(b.s(CLAIMED), 0);
    if b.s(DIRTY) != 0 {
        b.present(1, true);
    }

    // 3C. Out-of-bounds x==840 and y==480 mid-gesture during an EQ slider drag:
    //     cancels drag and ignores subsequent repeated kind==0 through UP.
    b.tap(7400, 44, 144);
    assert_eq!(b.s(PAGE), 1);
    b.present(0, true);
    let rev_eq = b.s(REVISION);
    let snd_eq = b.s(SOUND);
    b.touch(7600, 0, 468, 264);
    b.dispatch_raw_swallowed(7725, 0, 840, 264); // x == WIDTH
    b.tick(7725);
    assert_eq!(b.s(PRESSED), 0);
    b.touch(7850, 0, 615, 264); // held repeat back on slider
    b.touch(7910, 1, 615, 264); // UP
    assert_eq!(b.s(REVISION), rev_eq, "OOB x==840 mid-drag allowed phantom slider commit");
    assert_eq!(b.s(SOUND), snd_eq);
    assert_eq!(b.s(DISABLED), 0);
    assert_eq!(b.s(CLAIMED), 0);
    if b.s(DIRTY) != 0 {
        b.present(1, true);
    }

    // Out-of-bounds y==480 initial press followed by held repeat over Home rail.
    b.dispatch_raw_swallowed(8100, 0, 44, 480);
    b.tick(8100);
    b.touch(8225, 0, 44, 51);
    b.touch(8300, 1, 44, 51);
    assert_eq!(b.s(PAGE), 1, "OOB y==480 initial press allowed phantom Home navigation");
    assert_eq!(b.s(CLAIMED), 0);

    // Fresh legitimate tap after UP recovers cleanly.
    b.tap(8500, 44, 51);
    assert_eq!(b.s(PAGE), 0, "fresh tap failed after sentinel/OOB release");
}

struct SourceHarness {
    b: Board,
    log: RefCell<Vec<Handoff>>,
    sync_win: Cell<Option<u32>>,
}

impl SourceHarness {
    fn new(image: &[u8], state: u32) -> Self {
        let b = Board::init(image, state);
        for vma in [STOCK_SELECT_SOURCE, STOCK_WIN_OPEN, STOCK_WIN_CLOSE, STOCK_AAP_SHOW] {
            b.d.put(vma, ARM_BX_LR);
        }
        b.d.flush_tb();
        let d = &b.d;
        d.put(STSMNG_CFG_PTR, STSMNG_CFG_BUF);
        d.write(STSMNG_CFG_BUF + 16, &[1, 16, 23, 14, 0, 0xff]);
        d.write(STSMNG_CFG_BUF + 89, &[2]);
        d.write(STSMNG_DISP_SEL, &[0x10]);
        d.write(STSMNG_TEXT_SEL, &[0x10]);
        d.write(STSMNG_DISP, &[2]); // AVH_SYS_RADIO
        d.write(STSMNG_DISP + 393, &AVAIL_ALL);
        d.write(STSMNG_DISP + 0x1c417, &[0]);
        d.write(STSMNG_DISP + 0x1c41f, &[0]);
        d.write(STSMNG_DISP + 0x1f6fc, &[0u8; 32]);
        d.write(STSMNG_COMMON + 0x61b, &[0]);
        d.write(STSMNG_COMMON + 0x8d5, &[0, 0]);
        d.put(USB_CONNECTED_FLAG, 0);
        d.put(USB_DEV_TYPE_RAW, 0);
        d.write(IDL_STATE_BYTE, &[0]);
        d.put(AAP_DISALLOW_FLAG, 0);
        d.put(WM_DEPTH, 1);
        d.put(WM_STACK_BASE, ROOT);
        d.put(REDRAW_INHIBIT, 0);
        d.put(TOP, 43);
        Self {
            b,
            log: RefCell::new(Vec::new()),
            sync_win: Cell::new(None),
        }
    }

    fn verify_context(&self, label: &str) {
        assert_eq!(self.b.s(BUSY), 0, "{label}: dispatched while busy");
        assert_eq!(self.b.d.get(UI_TCB), self.b.ui, "{label}: wrong task");
        let sp = self.b.d.reg(SP);
        assert!(
            !(FLOOR..=STACK_TOP).contains(&sp),
            "{label}: dispatched on Material private stack ({sp:#x})"
        );
    }

    fn run_scoped(&self, body: impl FnOnce(&Self)) {
        let d = &self.b.d;
        d.with_code_hook(
            STOCK_SELECT_SOURCE,
            STOCK_SELECT_SOURCE,
            |_| {
                self.verify_context("stock_select_source");
                self.log
                    .borrow_mut()
                    .push(Handoff::SelectSource(d.reg(R0), d.reg(R0 + 1)));
                if let Some(w) = self.sync_win.get() {
                    d.put(TOP, w);
                }
            },
            || {
                d.with_code_hook(
                    STOCK_WIN_OPEN,
                    STOCK_WIN_OPEN,
                    |_| {
                        self.verify_context("stock_win_open");
                        self.log.borrow_mut().push(Handoff::WinOpen(
                            d.reg(R0),
                            d.reg(R0 + 1),
                            d.reg(R0 + 2),
                            d.reg(R0 + 3),
                        ));
                        if let Some(w) = self.sync_win.get() {
                            d.put(TOP, w);
                        }
                    },
                    || {
                        d.with_code_hook(
                            STOCK_WIN_CLOSE,
                            STOCK_WIN_CLOSE,
                            |_| {
                                self.verify_context("stock_win_close");
                                let r0 = d.reg(R0);
                                self.log
                                    .borrow_mut()
                                    .push(Handoff::WinClose(r0, d.reg(R0 + 1)));
                                if r0 == 43 {
                                    if let Some(w) = self.sync_win.get() {
                                        d.put(TOP, w);
                                    }
                                }
                            },
                            || {
                                d.with_code_hook(
                                    STOCK_AAP_SHOW,
                                    STOCK_AAP_SHOW,
                                    |_| {
                                        self.verify_context("stock_aap_show");
                                        self.log.borrow_mut().push(Handoff::AapShow(d.reg(R0)));
                                        if let Some(w) = self.sync_win.get() {
                                            d.put(TOP, w);
                                        }
                                    },
                                    || body(self),
                                )
                            },
                        )
                    },
                )
            },
        );
    }

    fn take(&self) -> Vec<Handoff> {
        std::mem::take(&mut *self.log.borrow_mut())
    }
}

/// Phase 4: Deferred `PROJECTION` and `PLAYBACK` feedback during active press
/// must never cause Rust to cancel behind C state (no boot-long retirement),
/// must apply once released, and must continue enforcing live eligibility with
/// zero unintended stock dispatches.
fn deferred_projection_and_playback_mid_press(image: &[u8], state: u32) {
    // 4A. PROJECTION change mid-press on Page::Phone(Apple).
    SourceHarness::new(image, state).run_scoped(|h| {
        h.b.start();
        h.b.present(0, true);
        assert!(h.take().is_empty());

        // Enter CarPlay phone page while USB CarPlay is disconnected (0 handoffs).
        h.b.tap(3200, 220, 168);
        assert_eq!(h.b.s(PAGE), 5);
        assert!(h.take().is_empty(), "disconnected CarPlay tap dispatched handoff");
        h.b.present(1, true);

        // Hold finger down on Page::Phone.
        h.b.touch(3500, 0, 464, 200);
        assert_eq!(h.b.s(PRESSED), 1);
        assert_eq!(h.b.s(DISABLED), 0);

        // USB CarPlay connects while finger is STILL DOWN; poll past SOURCE_POLL_MS.
        h.b.d.write(STSMNG_COMMON + 0x8d5, &[1, 0]);
        h.b.tick(3800);
        assert_eq!(h.b.s(DISABLED), 0, "PROJECTION poll retired Material mid-press");
        assert_eq!(h.b.s(PRESSED), 1);
        assert_eq!(h.b.s(DIRTY), 0, "PROJECTION feedback was not deferred during press");
        assert!(h.take().is_empty(), "PROJECTION poll triggered unintended handoff");

        // Held repeat + UP must NOT hit Err(STATE) or retire Material.
        h.b.touch(3925, 0, 464, 200);
        h.b.touch(4000, 1, 464, 200);
        assert_eq!(
            h.b.s(DISABLED),
            0,
            "mid-press PROJECTION update caused boot-long Material retirement on release"
        );
        assert_ne!(h.b.s(FOCUS), 0);
        assert_eq!(h.b.s(VISIBLE), 1);
        assert_eq!(h.b.s(PRESSED), 0);
        assert_eq!(h.b.s(CLAIMED), 0);
        assert!(h.take().is_empty(), "release on Phone page dispatched unintended handoff");

        // Once released, deferred PROJECTION feedback applies on drain and updates UI.
        h.b.tick(4300);
        assert_eq!(h.b.s(DIRTY), 1, "deferred PROJECTION feedback did not repaint after UP");
        h.b.present(0, true);
        assert!(h.take().is_empty());

        // Live eligibility check: disconnect CarPlay again -> tapping "Open USB session"
        // at the center of the right-hand action must fail closed with 0 handoffs.
        h.b.d.write(STSMNG_COMMON + 0x8d5, &[0, 0]);
        h.b.touch(4500, 0, 690, 418);
        h.b.touch(4560, 1, 690, 418);
        assert!(
            h.take().is_empty(),
            "stale Open USB session tap bypassed live CarPlay eligibility"
        );
        if h.b.s(DIRTY) != 0 {
            h.b.present(1, true);
        }

        // Reconnect CarPlay -> refresh UI -> tap "Open USB session" dispatches WinOpen(20).
        h.b.d.write(STSMNG_COMMON + 0x8d5, &[1, 0]);
        h.b.tick(4900);
        assert_eq!(h.b.s(DIRTY), 1);
        h.b.present(0, true);
        h.sync_win.set(Some(20));
        h.b.touch(5100, 0, 690, 418);
        h.b.touch(5160, 1, 690, 418);
        h.sync_win.set(None);
        assert_eq!(
            h.take(),
            vec![Handoff::WinOpen(20, 110, 0, 0)],
            "eligible Open USB session did not dispatch CarPlay WinOpen(20)"
        );
        assert_eq!(h.b.s(DISABLED), 0);
    });

    // 4B. PLAYBACK change mid-press on Page::Player (Radio).
    SourceHarness::new(image, state).run_scoped(|h| {
        // Start with Radio unavailable in avail mask so tapping Radio stays on Page::Player.
        h.b.d.write(STSMNG_DISP + 393, &[0, 0, 0, 0]);
        h.b.start();
        h.b.present(0, true);
        assert!(h.take().is_empty());

        h.b.tap(3200, 220, 348); // Radio tile
        assert_eq!(h.b.s(PAGE), 7, "expected Page::Player for unavailable Radio");
        assert!(h.take().is_empty(), "unavailable Radio dispatched handoff");
        h.b.present(1, true);

        // Hold finger down on Page::Player.
        h.b.touch(3500, 0, 464, 200);
        assert_eq!(h.b.s(PRESSED), 1);

        // While finger is STILL DOWN, Radio becomes available and reports FM1 98.3 MHz playing.
        h.b.d.write(STSMNG_DISP + 393, &AVAIL_ALL);
        h.b.d.write(STSMNG_DISP, &[2]); // AVH_SYS_RADIO
        h.b.d.write(STSMNG_DISP + 0x1f6fc, &[1, 1]); // FM1
        h.b.d.write(STSMNG_DISP + 0x1f702, &[0x0f, 0x0f, 9, 8, 3, 0x0f, 4, 0]);
        h.b.d.write(STSMNG_DISP + 0x1f70a, b"FM98.3  ");
        h.b.tick(3800);
        assert_eq!(h.b.s(DISABLED), 0, "PLAYBACK poll retired Material mid-press");
        assert_eq!(h.b.s(PRESSED), 1);
        assert_eq!(h.b.s(DIRTY), 0, "PLAYBACK feedback was not deferred during press");
        assert!(h.take().is_empty(), "PLAYBACK poll triggered unintended handoff");

        // Held repeat + UP must NOT hit Err(STATE) or retire Material.
        h.b.touch(3925, 0, 464, 200);
        h.b.touch(4000, 1, 464, 200);
        assert_eq!(
            h.b.s(DISABLED),
            0,
            "mid-press PLAYBACK update caused boot-long Material retirement on release"
        );
        assert_ne!(h.b.s(FOCUS), 0);
        assert_eq!(h.b.s(VISIBLE), 1);
        assert_eq!(h.b.s(PRESSED), 0);
        assert_eq!(h.b.s(CLAIMED), 0);
        assert!(h.take().is_empty());

        // After UP, deferred PLAYBACK feedback updates Page::Player cleanly.
        h.b.tick(4300);
        assert_eq!(h.b.s(DIRTY), 1, "deferred PLAYBACK feedback did not repaint after UP");
        h.b.present(0, true);
        assert!(h.take().is_empty());

        // Tap the live tuner Pioneer header to request its stock window.
        h.sync_win.set(Some(81));
        h.b.touch(4500, 0, 543, 42);
        h.b.touch(4560, 1, 543, 42);
        h.sync_win.set(None);
        assert_eq!(
            h.take(),
            vec![Handoff::SelectSource(5, 0)],
            "live Pioneer header tap did not dispatch SelectSource(5, 0)"
        );
        assert_eq!(h.b.s(DISABLED), 0);
    });
}

/// Phase 5: Legitimate taps must succeed during a pending same-layout
/// readback-only brightness `REPORT` repaint, while unseen page transitions and
/// target-changing pending repaints remain blocked until presented.
fn report_pending_allows_tap_but_layout_pending_blocks(image: &[u8], state: u32) {
    let b = Board::init(image, state);
    // Minimal read-only stock dimmer readback state (no writes to dimmer).
    b.d.write(STSMNG_DISP_SEL, &[0x10]);
    b.d.write(LIGHT_CTX, &[0u8; 256]);
    b.d.write(LIGHT_CTX + 0x19, &[1]);
    wr16(&b, LIGHT_CTX + 0xc8, 100);
    b.d.write(PIC_BOOT_DONE, &[1]);
    b.d.write(STSMNG_DISP + 0xd2, &[46]);
    b.d.write(STSMNG_COMMON + 0x219, &[0x00]); // Day

    b.start();
    b.present(0, true);
    b.tap(3200, 44, 330); // Display page
    assert_eq!(b.s(PAGE), 3);
    b.present(1, true);

    // First readback poll reports duty=46 and settles.
    b.tick(3500);
    if b.s(DIRTY) != 0 {
        b.present(0, true);
    }
    assert_eq!(b.s(DIRTY), 0);

    // Duty changes 46 -> 62: triggers readback-only REPORT repaint (DIRTY==1).
    // Do NOT call present() yet!
    b.d.write(STSMNG_DISP + 0xd2, &[62]);
    b.tick(3800);
    assert_eq!(b.s(DIRTY), 1, "brightness REPORT readback did not mark DIRTY");
    assert_eq!(b.s(PAGE), 3);

    // Legitimate tap on High contrast (400, 364) during pending REPORT repaint
    // MUST succeed (not silently dropped).
    let rev_before = b.s(REVISION);
    b.touch(3840, 0, 400, 364);
    b.touch(3900, 1, 400, 364);
    assert_ne!(
        b.s(REVISION),
        rev_before,
        "tap during pending same-layout brightness REPORT repaint was dropped"
    );
    assert_eq!(b.s(DISABLED), 0);
    b.present(1, true);

    // Contrast: unseen page transition pending MUST still block blind taps.
    b.tap(4100, 44, 51); // Home
    assert_eq!(b.s(PAGE), 0);
    b.present(0, true);

    b.tap(4300, 44, 144); // Equalizer (PAGE==1, DIRTY==1; unseen!)
    assert_eq!(b.s(PAGE), 1);
    assert_eq!(b.s(DIRTY), 1);
    let rev_eq = b.s(REVISION);
    b.touch(4360, 0, 44, 237); // blind tap on Subwoofer while EQ frame not yet shown
    b.touch(4420, 1, 44, 237);
    assert_eq!(b.s(PAGE), 1, "unseen page transition failed to block blind tap");
    assert_eq!(b.s(REVISION), rev_eq);
    assert_eq!(b.s(PRESSED), 0);
    assert_eq!(b.s(CLAIMED), 0);
    b.present(1, true);

    // Contrast: changed-target pending repaint on same page (Home -> Edit)
    // MUST still block taps until presented.
    b.tap(4600, 44, 51); // Home
    assert_eq!(b.s(PAGE), 0);
    b.present(0, true);

    b.tap(4800, 758, 42); // Edit button (changes tile hit behavior; DIRTY==1)
    assert_eq!(b.s(DIRTY), 1);
    b.touch(4860, 0, 44, 144); // blind tap while changed-target frame pending
    b.touch(4920, 1, 44, 144);
    assert_eq!(b.s(PAGE), 0, "changed-target pending repaint failed to block tap");
    assert_eq!(b.s(PRESSED), 0);
    assert_eq!(b.s(CLAIMED), 0);
    b.present(1, true);

    // Ownership guard must still hold (camera preemption drops visibility/focus).
    b.d.put(TOP, 17);
    b.tick(5100);
    assert_eq!(b.s(FOCUS), 0);
    assert_eq!(b.s(VISIBLE), 0);
    assert_eq!(b.s(DISABLED), 0);
}

pub(super) fn touch(image: &[u8], state: u32) -> String {
    width_straps_and_stock_producer(image, state);
    anomalous_zero_coord_rejection(image, state);
    sentinel_and_oob_ignored_through_up(image, state);
    deferred_projection_and_playback_mid_press(image, state);
    report_pending_allows_tap_but_layout_pending_blocks(image, state);
    "Both width straps (800/840), 0x362004 release caching + 125ms repeat, zero-coord rejection, sentinel/OOB ignore-through-UP, deferred mid-press PROJECTION/PLAYBACK feedback, and readback-only REPORT pending tap passed."
        .into()
}
