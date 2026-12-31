//! Integrated ARM32 Task-31 RTC readback and explicit clock edit tests for the packaged
//! CVJ2791-G 8.11 native Home candidate.
//!
//! Submodule of `tools/native-check.rs`. Exercises `panel/port/avh811/clock.h`
//! against the real stock `stock_datetime_get` (AVH `0x285064` / XIP
//! `0x20383664`) and real stock dimmer service (`0x219c3c`) in the actual ARM
//! UI task (Task 31), covering boot-unset `0x0f`, invalid/Gregorian dates,
//! zero dimmer writes before explicit selection, in-place repaint and
//! selectability of `Schedule` when valid time arrives, bounded Pioneer
//! Day/Night dimmer requests on explicit `Schedule` and sunset/sunrise
//! transitions, compact native Home clock at `(394, 42)` appearing on valid
//! time and disappearing on invalid/stale time, contact-held poll suppression,
//! STSMNG double-buffer tear retry, stale >90 s across `u32` wrap without
//! accidental brightness writes, transient invalid without reviving frozen
//! time, pause/re-open sampling, and zero RTC/STSMNG writes throughout.
use super::{
    Board, Cpu, Handle, B, DETAIL, DIRTY, DISABLED, FOCUS, LIGHT_CTX, PAGE, PEAK, PIC_BOOT_DONE,
    PRESSED, R0, REVISION, VISIBLE,
};
use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
};

const UC_HOOK_MEM_WRITE: i32 = 1 << 11;
const UC_HOOK_MEM_READ_AFTER: i32 = 1 << 13;

// Verified stock 8.11 RAM addresses (mapped RW by Board::boot_raw in 0xa000_0000..0xa180_0000).
const MODE_BASE: u32 = 0xa040_3abc;
const STS_SEL: u32 = 0xa041_5160;
const STS_BASE0: u32 = 0xa041_5164;
const STS_STRIDE: u32 = 0x2_1c78;
const TIMER_ID_CTR: u32 = 0xa01c_2ecc;
const TIMER_TBL: u32 = 0xa0c1_e1cc;
const PIC_LAST_STEP: u32 = 0xa0d8_6c16;

// Verified stock 8.11 AVH file offsets (VMA = B + off).
const STOCK_PIC_ADJUST: u32 = 0x219c3c;
const STOCK_CYCLE_DUTY: u32 = 0x219a04;
const STOCK_DIMMER_MODE: u32 = 0x27406c;
const STOCK_BACKLIGHT_DUTY: u32 = 0x284e44;
const STOCK_DATETIME_GET: u32 = 0x285064;
// The six-field RTC service. 0x28bbfc forwards a different seven-byte
// payload to USB and is not the service used by the stock date editor.
const STOCK_CLOCK_SET: u32 = 0x2855a0;

const TIERED_CAPS: [i16; 8] = [100, 90, 80, 70, 60, 50, 40, 30];
const RAMPS: [i16; 8] = [6; 8];

extern "C" fn count_mem_write(
    _uc: Handle,
    _access: i32,
    _addr: u64,
    _size: i32,
    _value: i64,
    user_data: *mut c_void,
) {
    // SAFETY: user_data points to a live stack-pinned u32 for the duration of the hook.
    let count = unsafe { &mut *(user_data as *mut u32) };
    *count += 1;
}

extern "C" fn flip_sts_sel_once(
    uc: Handle,
    _access: i32,
    _addr: u64,
    _size: i32,
    _value: i64,
    user_data: *mut c_void,
) {
    // SAFETY: user_data points to a live stack-pinned bool for the duration of the hook.
    let flipped = unsafe { &mut *(user_data as *mut bool) };
    if !*flipped {
        *flipped = true;
        let next_sel = 0x00u8; // switch slot 0 (0x10) -> slot 1 (0x00) mid-read
        assert_eq!(
            unsafe { super::uc_mem_write(uc, STS_SEL.into(), &next_sel as *const u8, 1) },
            0
        );
    }
}

struct HookGuard {
    uc: Handle,
    handles: Vec<usize>,
}

impl Drop for HookGuard {
    fn drop(&mut self) {
        for &hh in &self.handles {
            // SAFETY: handle was registered on self.uc and not yet deleted.
            unsafe {
                super::uc_hook_del(self.uc, hh);
            }
        }
    }
}

fn watch_writes<R>(cpu: &Cpu, ranges: &[(u32, u32)], body: impl FnOnce() -> R) -> (R, u32) {
    let mut writes = 0u32;
    let mut handles = Vec::with_capacity(ranges.len());
    for &(begin, end) in ranges {
        let mut hh = 0usize;
        // SAFETY: HookGuard unregisters all hooks before `writes` leaves scope.
        assert_eq!(
            unsafe {
                super::uc_hook_add(
                    cpu.0,
                    &mut hh,
                    UC_HOOK_MEM_WRITE,
                    count_mem_write as *mut c_void,
                    (&mut writes as *mut u32).cast::<c_void>(),
                    begin.into(),
                    end.into(),
                )
            },
            0
        );
        handles.push(hh);
    }
    let _guard = HookGuard {
        uc: cpu.0,
        handles,
    };
    let out = body();
    drop(_guard);
    (out, writes)
}

fn rd16s(cpu: &Cpu, addr: u32) -> i16 {
    let b = cpu.bytes(addr, 2);
    i16::from_le_bytes([b[0], b[1]])
}

fn wr16(cpu: &Cpu, addr: u32, val: i16) {
    cpu.write(addr, &val.to_le_bytes());
}

fn write_slot_raw(
    cpu: &Cpu,
    slot: u32,
    yr: [u8; 4],
    mo: [u8; 2],
    dy: [u8; 2],
    hr: [u8; 2],
    mn: [u8; 2],
    wd: u8,
) {
    let base = STS_BASE0 + slot * STS_STRIDE;
    cpu.write(base + 0x2c0, &hr);
    cpu.write(base + 0x2c2, &mn);
    cpu.write(base + 0x2c4, &yr);
    cpu.write(base + 0x2c8, &mo);
    cpu.write(base + 0x2ca, &dy);
    cpu.write(base + 0x2cc, &[wd]);
}

fn write_slot_date(cpu: &Cpu, slot: u32, y: u16, m: u8, d: u8, h: u8, min: u8) {
    let yr = [
        (y / 1000) as u8,
        ((y / 100) % 10) as u8,
        ((y / 10) % 10) as u8,
        (y % 10) as u8,
    ];
    let mo = [m / 10, m % 10];
    let dy = [d / 10, d % 10];
    let hr = [h / 10, h % 10];
    let mn = [min / 10, min % 10];
    write_slot_raw(cpu, slot, yr, mo, dy, hr, mn, 1);
}

/// Initialize the real stock dimmer fixture (matching `tools/native_services.rs`,
/// including executable µITRON kernel RAM for timer arming) and boot-unset
/// `0x0f` STSMNG date/time slots (per `0x29c6e4`).
fn init_stock_clock_and_light_fixture(b: &Board) {
    let d = &b.d;
    d.write(STS_SEL, &[0x10]); // select STSMNG slot 0
    write_slot_raw(d, 0, [15; 4], [15; 2], [15; 2], [15; 2], [15; 2], 0);
    write_slot_raw(d, 1, [15; 4], [15; 2], [15; 2], [15; 2], [15; 2], 0);

    d.write(TIMER_TBL, &[0u8; 30 * 12]);
    wr16(d, TIMER_ID_CTR, 1);
    d.write(LIGHT_CTX, &[0u8; 256]);
    wr16(d, LIGHT_CTX + 0x06, 255); // duty_old sentinel
    wr16(d, LIGHT_CTX + 0x08, 1); // step
    wr16(d, LIGHT_CTX + 0x0a, -1); // 20 ms ramp timer idle
    wr16(d, LIGHT_CTX + 0x0c, 0x4001); // 1000 ms thermal watch armed
    wr16(d, LIGHT_CTX + 0x0e, 46); // stock unclamped user target
    wr16(d, LIGHT_CTX + 0x02, 46); // stock clamped target
    d.write(LIGHT_CTX + 0x18, &[0]); // thermal zone 0 (cap 100%)
    d.write(LIGHT_CTX + 0x19, &[1]); // dimmer boot_done = 1
    for z in 0..8 {
        wr16(d, LIGHT_CTX + 0xc8 + (z as u32) * 4, TIERED_CAPS[z]);
        wr16(d, LIGHT_CTX + 0xca + (z as u32) * 4, RAMPS[z]);
    }
    d.write(PIC_BOOT_DONE, &[1]);
    d.write(PIC_LAST_STEP, &[25]);
    d.write(STS_BASE0 + 0xd2, &[46]);
    d.write(STS_BASE0 + STS_STRIDE + 0xd2, &[46]);
    d.write(STS_BASE0 + 0x1c42c, &[1]);
    d.write(MODE_BASE + 0x219, &[0x00]); // Day (headlights off)

    assert_eq!(d.run(STOCK_DIMMER_MODE, 0, &[]), 1);
    assert_eq!(d.run(STOCK_BACKLIGHT_DUTY, 0, &[]), 46);
}

fn clear_ramp_timer(cpu: &Cpu) {
    cpu.write(TIMER_TBL, &[0u8; 30 * 12]);
    wr16(cpu, LIGHT_CTX + 0x0a, -1);
}

fn snapshot_calendar(cpu: &Cpu) -> ([u8; 1], [u8; 13], [u8; 13]) {
    let mut sel = [0u8; 1];
    let mut s0 = [0u8; 13];
    let mut s1 = [0u8; 13];
    sel.copy_from_slice(&cpu.bytes(STS_SEL, 1));
    s0.copy_from_slice(&cpu.bytes(STS_BASE0 + 0x2c0, 13));
    s1.copy_from_slice(&cpu.bytes(STS_BASE0 + STS_STRIDE + 0x2c0, 13));
    (sel, s0, s1)
}

/// Tap without asserting `DIRTY == 1`, returning whether the tap caused a repaint.
fn tap_raw(b: &Board, ms: u32, x: u32, y: u32) -> bool {
    b.touch(ms, 0, x, y);
    b.touch(ms + 60, 1, x, y);
    b.s(DIRTY) != 0
}

// Exercise the real date editor and stock BCD encoder. Only the last IPC
// boundary is replaced in this disposable emulator. No RTC feedback is
// synthesized by the hook, and no calendar memory may be written by the UI.
fn edit_clock(image: &[u8], state: u32) -> usize {
    const SEND: u32 = 0x2036_b270;
    const BRAKE: u32 = MODE_BASE + 0x22d;
    let b = Board::init(image, state);
    init_stock_clock_and_light_fixture(&b);
    let d = &b.d;
    d.write(STS_BASE0, &[1]); // source off
    d.write(STS_BASE0 + 0x1c4a5, &[1]); // Auto EQ idle
    d.write(BRAKE, &[1]);
    write_slot_date(d, 0, 2028, 2, 28, 19, 52);
    let before = snapshot_calendar(d);
    d.put(SEND, 0xe3a0_0001); // mov r0, #1
    d.put(SEND + 4, 0xe12f_ff1e); // bx lr
    d.flush_tb();
    let packets = RefCell::new(Vec::new());
    d.with_code_hook(SEND, SEND, |_| {
        let p = d.reg(R0);
        if d.bytes(p, 3) == [0, 128, 41] {
            packets.borrow_mut().push((d.bytes(p + 3, 2), d.bytes(d.get(p + 8), 6), d.bytes(p + 12, 1)));
        }
    }, || {
        b.start();
        b.present(0, true);
        let mut ms = 3450;
        let mut tap = |x, y| {
            b.tap(ms, x, y);
            ms += 175;
            b.present(0, true);
        };
        tap(44, 423);
        tap(284, 424);
        tap(644, 238);
        assert_eq!(b.s(DETAIL), 58);
        tap(460, 246);
        assert_eq!(b.s(DETAIL), 59);
        tap(706, 246); // February 29
        tap(654, 40); // Review
        assert!(packets.borrow().is_empty());
        tap(278, 416); // Keep local
        tap(654, 40);
        assert!(packets.borrow().is_empty());
        tap(638, 416); // Confirm
        assert_eq!(*packets.borrow(), [(vec![0, 6], vec![0x20, 0x28, 2, 0x29, 0x19, 0x52], vec![1])]);
        assert_eq!(snapshot_calendar(d), before);
        tap(300, 384); // minute down
        tap(654, 40);
        tap(638, 416);
        assert_eq!(packets.borrow().len(), 2);
        assert_eq!(packets.borrow()[1], (vec![0, 6], vec![0x20, 0x28, 2, 0x28, 0x19, 0x51], vec![2]));
        assert_eq!(snapshot_calendar(d), before);
        tap(706, 384);
        tap(654, 40);
        // Losing the brake during a held confirmation cancels the edit
        // even if the parked signal has returned before release.
        b.touch(ms, 0, 638, 416);
        d.write(BRAKE, &[0]);
        b.tick(ms + 50);
        d.write(BRAKE, &[1]);
        b.touch(ms + 100, 1, 638, 416);
        b.present(0, true);
        assert_eq!(packets.borrow().len(), 2);
        assert_eq!(snapshot_calendar(d), before);
        for (x, y) in [(706, 384), (654, 40)] {
            ms += 250;
            b.tap(ms, x, y);
            b.present(0, true);
        }
        ms += 250;
        // The status changes after the review opens. A cached permission
        // cannot authorize the packet, even if the touch still resolves.
        d.write(BRAKE, &[0]);
        tap_raw(&b, ms, 638, 416);
        b.tick(ms + 250);
        assert_eq!(packets.borrow().len(), 2);
        assert_eq!(snapshot_calendar(d), before);
    });
    b.check_stack()
}

pub(super) fn clock(image: &[u8], state: u32) -> String {
    let b = Board::init(image, state);
    init_stock_clock_and_light_fixture(&b);

    let dt_calls = Cell::new(0u32);
    let set_calls = Cell::new(0u32);
    let pic_calls = RefCell::new(Vec::<(u32, i32, u32)>::new());
    let take_pic_calls = || pic_calls.borrow_mut().drain(..).collect::<Vec<_>>();
    let next_site = Cell::new(0usize);
    let present_now = |board: &Board| {
        let s = next_site.get();
        next_site.set(s ^ 1);
        board.present(s, true);
    };

    // Guard STSMNG selector + both calendar/clock slots via targeted CPU write
    // hooks on clock-sampling paths (catching even same-value writes) plus
    // byte-exact snapshots across all UI renders (avoiding TCG hook slowdown).
    let sts_watch = [
        (STS_SEL, STS_SEL),
        (STS_BASE0 + 0x2c0, STS_BASE0 + 0x2cc),
        (
            STS_BASE0 + STS_STRIDE + 0x2c0,
            STS_BASE0 + STS_STRIDE + 0x2cc,
        ),
    ];

    b.d.with_code_hook(
        B + STOCK_DATETIME_GET,
        B + STOCK_DATETIME_GET,
        |_| dt_calls.set(dt_calls.get() + 1),
        || {
            b.d.with_code_hook(
                B + STOCK_PIC_ADJUST,
                B + STOCK_PIC_ADJUST,
                |_| {
                    pic_calls.borrow_mut().push((
                        b.d.reg(R0),
                        b.d.reg(R0 + 1) as i32,
                        b.d.reg(R0 + 2),
                    ));
                },
                || {
                    b.d.with_code_hook(
                        B + STOCK_CLOCK_SET,
                        B + STOCK_CLOCK_SET,
                        |_| set_calls.set(set_calls.get() + 1),
                        || {
                            // -------------------------------------------------
                            // 1. Boot-unset (0x0f) & invalid dates:
                            //    ZERO dimmer writes before explicit choice,
                            //    Schedule disabled in View::Choices("trigger").
                            // -------------------------------------------------
                            let ctx_before = b.d.bytes(LIGHT_CTX, 256);
                            let tmr_before = b.d.bytes(TIMER_TBL, 30 * 12);
                            let cal_snap = snapshot_calendar(&b.d);
                            let (_, w_start) = watch_writes(&b.d, &sts_watch, || b.start());
                            assert_eq!(w_start, 0, "start wrote to STSMNG calendar RAM");
                            present_now(&b);
                            assert_eq!(snapshot_calendar(&b.d), cal_snap);
                            assert!(
                                dt_calls.get() >= 1,
                                "clock must be sampled before initial material_native_start"
                            );
                            assert!(
                                take_pic_calls().is_empty(),
                                "initial start must not write stock brightness"
                            );
                            assert_eq!(b.d.bytes(LIGHT_CTX, 256), ctx_before);
                            assert_eq!(b.d.bytes(TIMER_TBL, 30 * 12), tmr_before);

                            // Home -> Settings -> Display & touch -> Brightness & dimmer -> Dimmer trigger.
                            let mut ms = 3400u32;
                            b.tap(ms, 44, 423); // Settings
                            ms += 200;
                            present_now(&b);
                            assert_eq!(b.s(PAGE), 4);
                            b.tap(ms, 644, 193); // Display & touch (group 3)
                            ms += 200;
                            present_now(&b);
                            b.tap(ms, 284, 126); // Brightness & dimmer (section 0)
                            ms += 200;
                            present_now(&b);
                            let brightness_detail = b.s(DETAIL);
                            assert_ne!(brightness_detail, 0, "expected Brightness & dimmer leaf");
                            b.tap(ms, 460, 180); // Dimmer trigger (row 1)
                            ms += 200;
                            present_now(&b);
                            assert_eq!(b.s(DETAIL), 0, "expected View::Choices(\"trigger\")");
                            assert_eq!(snapshot_calendar(&b.d), cal_snap);

                            // Schedule choice (644, 124) MUST stay blocked while RTC is unset (0x0f).
                            let rev_unset = b.s(REVISION);
                            assert!(
                                !tap_raw(&b, ms, 644, 124),
                                "Schedule choice must be disabled when RTC is unset (0x0f)"
                            );
                            ms += 200;
                            assert_eq!(b.s(REVISION), rev_unset);
                            assert!(
                                take_pic_calls().is_empty(),
                                "blocked Schedule tap must not write stock brightness"
                            );

                            // Feed 9 bad/invalid/partial-0x0f/out-of-range dates across 1000 ms polls.
                            let bad_dates: [([u8; 4], [u8; 2], [u8; 2], [u8; 2], [u8; 2]); 9] = [
                                ([2, 0, 15, 15], [0, 1], [0, 1], [1, 2], [0, 0]), // partial 0x0f
                                ([2, 0, 2, 6], [0, 1], [0, 1], [10, 0], [0, 0]),  // non-BCD 0x0a
                                ([1, 9, 6, 9], [1, 2], [3, 1], [2, 3], [5, 9]),   // pre-1970
                                ([1, 9, 7, 0], [0, 1], [0, 1], [0, 0], [0, 0]),   // minute 0 sentinel
                                ([2, 1, 0, 0], [0, 1], [0, 1], [0, 0], [0, 0]),   // post-2099
                                ([2, 0, 2, 3], [0, 2], [2, 9], [1, 2], [0, 0]),   // non-leap Feb 29
                                ([2, 0, 2, 4], [0, 4], [3, 1], [1, 2], [0, 0]),   // Apr 31
                                ([2, 0, 2, 6], [0, 1], [0, 1], [2, 4], [0, 0]),   // hour 24
                                ([2, 0, 2, 6], [0, 1], [0, 1], [2, 3], [6, 0]),   // min 60
                            ];
                            for (yr, mo, dy, hr, mn) in bad_dates {
                                write_slot_raw(&b.d, 0, yr, mo, dy, hr, mn, 1);
                                let bad_snap = snapshot_calendar(&b.d);
                                ms += 1100;
                                let (_, w_bad) = watch_writes(&b.d, &sts_watch, || b.tick(ms));
                                assert_eq!(w_bad, 0, "bad-date poll wrote to STSMNG calendar RAM");
                                assert_eq!(snapshot_calendar(&b.d), bad_snap);
                                assert_eq!(b.s(DIRTY), 0, "bad date must not trigger repaint");
                                assert_eq!(b.s(REVISION), rev_unset);
                            }
                            assert!(
                                !tap_raw(&b, ms, 644, 124),
                                "Schedule choice must stay blocked after invalid RTC samples"
                            );
                            ms += 200;
                            assert!(
                                take_pic_calls().is_empty(),
                                "no dimmer writes allowed while RTC is unset/invalid"
                            );
                            assert_eq!(b.d.bytes(LIGHT_CTX, 256), ctx_before);
                            assert_eq!(b.d.bytes(TIMER_TBL, 30 * 12), tmr_before);

                            // -------------------------------------------------
                            // 2. Valid leap-day RTC arrives inside
                            //    View::Choices("trigger") -> immediate
                            //    in-place repaint, still 0 dimmer writes,
                            //    then explicit Schedule tap + sunset/sunrise
                            //    issue bounded Pioneer Day/Night requests.
                            // -------------------------------------------------
                            write_slot_date(&b.d, 0, 2024, 2, 29, 14, 0); // leap day 14:00 (Day)
                            let cal_day = snapshot_calendar(&b.d);
                            ms += 1100;
                            let calls_before = dt_calls.get();
                            let (_, w_valid) = watch_writes(&b.d, &sts_watch, || b.tick(ms));
                            assert_eq!(w_valid, 0, "valid-date poll wrote to STSMNG calendar RAM");
                            assert_eq!(snapshot_calendar(&b.d), cal_day);
                            assert!(
                                dt_calls.get() > calls_before,
                                "1000 ms poll did not call stock_datetime_get"
                            );
                            assert_eq!(
                                b.s(DIRTY),
                                1,
                                "open View::Choices(\"trigger\") must repaint immediately when valid time arrives"
                            );
                            assert!(
                                take_pic_calls().is_empty(),
                                "valid clock arrival alone must not issue dimmer writes before explicit selection"
                            );
                            // Consume pending frame before tapping Schedule in place.
                            present_now(&b);

                            // Select Schedule IN PLACE without leaving the trigger chooser.
                            b.tap(ms, 644, 124);
                            ms += 200;
                            assert_ne!(
                                b.s(REVISION),
                                rev_unset,
                                "selecting Schedule in place must update revision"
                            );
                            assert_eq!(
                                b.s(DETAIL),
                                brightness_detail,
                                "selecting Schedule in place must pop back to Brightness & dimmer"
                            );
                            assert_eq!(
                                take_pic_calls(),
                                vec![(4, 48, 2)],
                                "explicit Schedule choice in daytime must send bounded Day request (4, 48, 2)"
                            );
                            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x0e), 100);
                            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x02), 100);
                            assert!(rd16s(&b.d, LIGHT_CTX + 0x0a) >= 0);
                            assert_eq!(b.d.get(TIMER_TBL + 4), B + STOCK_CYCLE_DUTY);
                            present_now(&b);
                            assert_eq!(snapshot_calendar(&b.d), cal_day);

                            // Advance past default sunset (18:00): 2024-02-29 18:05 -> bounded Night request.
                            let rev_day = b.s(REVISION);
                            clear_ramp_timer(&b.d);
                            write_slot_date(&b.d, 0, 2024, 2, 29, 18, 5);
                            let cal_night = snapshot_calendar(&b.d);
                            ms += 1100;
                            b.tick(ms);
                            assert_eq!(snapshot_calendar(&b.d), cal_night);
                            assert_ne!(
                                b.s(REVISION),
                                rev_day,
                                "Schedule sunset transition must update revision"
                            );
                            assert_eq!(b.s(DIRTY), 1, "Schedule sunset transition must repaint");
                            assert_eq!(
                                take_pic_calls(),
                                vec![(4, 14, 2)],
                                "Schedule sunset must send bounded Night request (4, 14, 2)"
                            );
                            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x0e), 24);
                            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x02), 24);
                            assert!(rd16s(&b.d, LIGHT_CTX + 0x0a) >= 0);
                            present_now(&b);

                            // Advance across leap-day rollover past sunrise (07:00) under thermal
                            // zone 3 (cap 70%): 2024-03-01 07:05 -> bounded Day request, thermally clamped.
                            let rev_night = b.s(REVISION);
                            clear_ramp_timer(&b.d);
                            b.d.write(LIGHT_CTX + 0x18, &[3]); // zone 3 -> 70% cap
                            b.d.write(STS_BASE0 + 0x1c42c, &[4]);
                            write_slot_date(&b.d, 0, 2024, 3, 1, 7, 5);
                            let cal_sun = snapshot_calendar(&b.d);
                            ms += 1100;
                            let before_sunrise = dt_calls.get();
                            b.tick(ms);
                            // A thermal telemetry change can invalidate the frame before
                            // the clock poll. The next drain must service the due clock.
                            if dt_calls.get() == before_sunrise {
                                assert_eq!(b.s(DIRTY), 1);
                                present_now(&b);
                                ms += 17;
                                b.tick(ms);
                            }
                            assert!(dt_calls.get() > before_sunrise);
                            assert_eq!(snapshot_calendar(&b.d), cal_sun);
                            assert_ne!(
                                b.s(REVISION),
                                rev_night,
                                "Schedule sunrise transition must update revision"
                            );
                            assert_eq!(b.s(DIRTY), 1, "Schedule sunrise transition must repaint");
                            assert_eq!(
                                take_pic_calls(),
                                vec![(4, 48, 2)],
                                "Schedule sunrise must send bounded Day request (4, 48, 2)"
                            );
                            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x0e), 100);
                            assert_eq!(
                                rd16s(&b.d, LIGHT_CTX + 0x02),
                                70,
                                "scheduled Day request must respect stock thermal cap (70%)"
                            );
                            present_now(&b);

                            // -------------------------------------------------
                            // 3. Date & time UI + enable Home clock +
                            //    contact-held suppression + STSMNG selector
                            //    tear retry + compact Home clock at (394,42).
                            // -------------------------------------------------
                            b.tap(ms, 44, 51); // Home (no source taps)
                            ms += 200;
                            present_now(&b);
                            assert_eq!(b.s(PAGE), 0);
                            b.tap(ms, 44, 423); // Settings root
                            ms += 200;
                            present_now(&b);
                            assert_eq!(b.s(PAGE), 4);
                            b.tap(ms, 284, 424); // System (group 8)
                            ms += 200;
                            present_now(&b);
                            b.tap(ms, 644, 238); // Date & time (section 5)
                            ms += 200;
                            present_now(&b);
                            let date_time_detail = b.s(DETAIL);
                            assert_eq!(date_time_detail, 58, "expected Date & time leaf");

                            // Enable compact Home clock (row 0 "clock" -> choice 1 "12 hour").
                            b.tap(ms, 460, 112); // Home clock row
                            ms += 200;
                            present_now(&b);
                            b.tap(ms, 644, 124); // 12 hour
                            ms += 200;
                            present_now(&b);
                            assert_eq!(b.s(DETAIL), date_time_detail);
                            assert!(
                                take_pic_calls().is_empty(),
                                "enabling Home clock must not write stock brightness"
                            );
                            assert_eq!(snapshot_calendar(&b.d), cal_sun);

                            // Hold a contact down: 1000 ms clock polling must stay suppressed.
                            b.touch(ms, 0, 400, 440);
                            assert_eq!(b.s(PRESSED), 1);
                            let calls_held = dt_calls.get();
                            write_slot_date(&b.d, 0, 2024, 3, 1, 7, 6);
                            let cal_0706 = snapshot_calendar(&b.d);
                            ms += 1500;
                            b.tick(ms);
                            assert_eq!(
                                dt_calls.get(),
                                calls_held,
                                "clock must not poll stock_datetime_get while a contact is held"
                            );
                            b.touch(ms + 50, 1, 400, 440);
                            assert_eq!(b.s(PRESSED), 0);
                            ms += 1100;
                            b.tick(ms);
                            assert_eq!(snapshot_calendar(&b.d), cal_0706);
                            assert_eq!(b.s(DIRTY), 1, "Date & time must repaint on 07:05 -> 07:06");
                            assert!(take_pic_calls().is_empty());
                            present_now(&b);

                            // Flip STS_SEL mid-read during stock_datetime_get: slot 0 (07:06) -> slot 1 (07:07).
                            write_slot_date(&b.d, 1, 2024, 3, 1, 7, 7);
                            let mut flipped = false;
                            let mut hh_flip = 0usize;
                            assert_eq!(
                                unsafe {
                                    super::uc_hook_add(
                                        b.d.0,
                                        &mut hh_flip,
                                        UC_HOOK_MEM_READ_AFTER,
                                        flip_sts_sel_once as *mut c_void,
                                        (&mut flipped as *mut bool).cast::<c_void>(),
                                        (STS_BASE0 + 0x2c4).into(),
                                        (STS_BASE0 + 0x2c4).into(),
                                    )
                                },
                                0
                            );
                            let tear_guard = HookGuard {
                                uc: b.d.0,
                                handles: vec![hh_flip],
                            };
                            let calls_pre_tear = dt_calls.get();
                            ms += 1100;
                            let (_, w_tear) = watch_writes(&b.d, &sts_watch, || b.tick(ms));
                            drop(tear_guard);
                            assert_eq!(w_tear, 0, "selector tear retry wrote to STSMNG calendar RAM");
                            assert!(flipped, "mid-read selector flip hook did not fire");
                            assert!(
                                dt_calls.get() >= calls_pre_tear + 2,
                                "selector tear must trigger a retry read"
                            );
                            assert_eq!(
                                b.s(DIRTY),
                                1,
                                "Date & time must repaint cleanly to slot 1 (07:07)"
                            );
                            assert!(take_pic_calls().is_empty());
                            present_now(&b);

                            // Return to Home (no source taps) and confirm compact native Home clock at (394, 42).
                            b.tap(ms, 44, 51); // Home
                            ms += 200;
                            present_now(&b);
                            assert_eq!(b.s(PAGE), 0);
                            b.tap(ms, 394, 42); // Compact native Home clock opens Date & time
                            ms += 200;
                            assert_eq!(b.s(PAGE), 4);
                            assert_eq!(
                                b.s(DETAIL),
                                date_time_detail,
                                "compact Home clock at (394,42) must open Date & time on valid RTC"
                            );
                            present_now(&b);
                            b.tap(ms, 44, 51); // Back to Home (no source taps)
                            present_now(&b);
                            assert_eq!(b.s(PAGE), 0);
                            assert!(take_pic_calls().is_empty());

                            // -------------------------------------------------
                            // 4. Stale >90 s across u32 wrap on Home:
                            //    compact Home clock disappears, ZERO
                            //    accidental brightness changes while
                            //    invalid/frozen, transient invalid never
                            //    revives frozen time, real change recovers
                            //    (394, 42), and pause/re-open samples fresh
                            //    RTC immediately without implicit light write.
                            // -------------------------------------------------
                            write_slot_date(&b.d, 1, 2024, 3, 1, 7, 8);
                            let cal_0708 = snapshot_calendar(&b.d);
                            let wrap_t0 = 0xffff_c000u32; // 16384 ms before wrap
                            b.tick(wrap_t0);
                            assert_eq!(b.s(DIRTY), 1, "Home clock must repaint for 07:08");
                            assert!(take_pic_calls().is_empty());
                            present_now(&b);

                            // Across wrap: elapsed = 81920 ms (<= 90000 ms) -> still valid.
                            b.tick(0x0001_0000u32);
                            assert_eq!(b.s(DIRTY), 0, "81.9 s unchanged must still be valid");
                            assert!(take_pic_calls().is_empty());

                            // Past 90 s: elapsed = 94208 ms (> 90000 ms) -> latches stale (0).
                            let (_, w_stale) =
                                watch_writes(&b.d, &sts_watch, || b.tick(0x0001_3000u32));
                            assert_eq!(w_stale, 0, "stale transition wrote to STSMNG calendar RAM");
                            assert_eq!(snapshot_calendar(&b.d), cal_0708);
                            assert_eq!(
                                b.s(DIRTY),
                                1,
                                "stale >90 s must repaint Home and hide compact clock"
                            );
                            assert!(
                                take_pic_calls().is_empty(),
                                "stale/invalid clock must never trigger accidental brightness changes"
                            );
                            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x0e), 100);
                            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x02), 70);
                            present_now(&b);

                            // Confirm compact Home clock at (394, 42) disappeared while stale.
                            assert!(
                                !tap_raw(&b, 0x0001_3200u32, 394, 42),
                                "compact Home clock at (394,42) must disappear when RTC is stale/invalid"
                            );
                            assert_eq!(b.s(PAGE), 0);
                            assert_eq!(b.s(DETAIL), 0);
                            assert!(take_pic_calls().is_empty());

                            // Another wrap back near wrap_t0 while STILL frozen at 07:08: must stay stale.
                            b.tick(0xffff_d000u32);
                            assert_eq!(b.s(DIRTY), 0, "latched stale must survive u32 wrap");
                            assert!(take_pic_calls().is_empty());

                            // Transient invalid (0x0f), then same frozen 07:08: must NOT revive frozen time.
                            write_slot_raw(&b.d, 1, [15; 4], [15; 2], [15; 2], [15; 2], [15; 2], 0);
                            b.tick(0xffff_e000u32);
                            assert_eq!(b.s(DIRTY), 0);
                            write_slot_date(&b.d, 1, 2024, 3, 1, 7, 8);
                            b.tick(0xffff_f000u32);
                            assert_eq!(
                                b.s(DIRTY),
                                0,
                                "transient invalid sample must not revive frozen timestamp"
                            );
                            assert!(
                                !tap_raw(&b, 0xffff_f200u32, 394, 42),
                                "compact Home clock must remain hidden while timestamp stays frozen"
                            );
                            assert_eq!(b.s(PAGE), 0);
                            assert!(
                                take_pic_calls().is_empty(),
                                "transient invalid / frozen timestamp must not change brightness"
                            );

                            // Real minute change 07:08 -> 07:09 recovers cleanly and restores (394, 42).
                            write_slot_date(&b.d, 1, 2024, 3, 1, 7, 9);
                            let cal_0709 = snapshot_calendar(&b.d);
                            b.tick(0x0000_0500u32);
                            assert_eq!(snapshot_calendar(&b.d), cal_0709);
                            assert_eq!(b.s(DIRTY), 1, "real minute change must clear stale state");
                            assert!(take_pic_calls().is_empty());
                            present_now(&b);
                            b.tap(0x0000_0700u32, 394, 42);
                            assert_eq!(b.s(PAGE), 4);
                            assert_eq!(
                                b.s(DETAIL),
                                date_time_detail,
                                "compact Home clock at (394,42) must reappear after recovery"
                            );
                            present_now(&b);

                            // Pause (release) and re-open after pause with Night time 19:30:
                            // must sample RTC immediately on re-open and apply Schedule -> Night
                            // in UI without issuing an automatic brightness write on entry.
                            let rev_before_pause = b.s(REVISION);
                            b.release(0x0000_1000u32);
                            assert!(
                                take_pic_calls().is_empty(),
                                "camera preemption pause must not write stock brightness"
                            );
                            write_slot_date(&b.d, 1, 2024, 3, 1, 19, 30);
                            let cal_reopen = snapshot_calendar(&b.d);
                            let calls_before_reopen = dt_calls.get();
                            b.tick(0x0000_2000u32); // begin grace tracking
                            let (_, w_reopen) =
                                watch_writes(&b.d, &sts_watch, || b.tick(0x0000_4000u32)); // >= 2000 ms grace -> re-open!
                            assert_eq!(w_reopen, 0, "re-open wrote to STSMNG calendar RAM");
                            assert_eq!(snapshot_calendar(&b.d), cal_reopen);
                            assert!(
                                dt_calls.get() > calls_before_reopen,
                                "re-open after pause must sample stock_datetime_get immediately"
                            );
                            assert_ne!(b.s(FOCUS), 0);
                            assert_ne!(
                                b.s(REVISION),
                                rev_before_pause,
                                "re-open with 19:30 RTC must immediately apply Schedule Night transition"
                            );
                            assert!(
                                take_pic_calls().is_empty(),
                                "re-open after pause must not push stock brightness without explicit user action"
                            );
                            present_now(&b);
                            assert_eq!(b.s(VISIBLE), 1);
                            assert_eq!(b.s(DISABLED), 0);
                            assert_eq!(
                                set_calls.get(),
                                0,
                                "read-only clock adapter must never call stock_clock_set"
                            );
                        },
                    );
                },
            );
        },
    );

    let used = b.check_stack().max(edit_clock(image, state));
    format!(
        "RTC Task-31 bridge passed ({} reads, 0 automatic writes, reviewed leap day and minute changes encoded by stock, brake loss blocked, unset/bad/Schedule/Day-Night/Home clock/tear/stale+wrap/pause verified; stack {} B, arena peak {} B).",
        dt_calls.get(),
        used,
        b.s(PEAK)
    )
}
