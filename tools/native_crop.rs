//! Compact-panel scanout crop (`x = 20..819`) vs. wide-panel (`x = 0..839`)
//! priority handoff regressions for `panel/port/avh811/present.h` on India
//! AVH-Z5190BT 8.11 (`CVJ2791-G`).
//!
//! Submodule of `tools/native-check.rs`. Verifies:
//! 1. Exact stock scanout crop (`0x22c500` -> `0x95d90`) across compact and
//!    wide panel straps and half-open stock presenter rect semantics.
//! 2. Compact strap (`x = 20..819` visible): after Material occupies both
//!    framebuffer slots, full visible camera (`TOP = 17`) and popup
//!    (`WM_DEPTH = 2`) redraws covering `x = 20..819` or `x = 15..824` (with
//!    invisible gutters retaining old Material stripes) accept without livelock
//!    or pixel modification for both `NULL` and `{20, 0, 820, 480}` rects.
//! 3. Compact strap containment: visible `30x30` residual Material patches,
//!    partial overlays, and partial visible column spans (`x = 40..819`) remain
//!    blocked without overwriting new pixels.
//! 4. Masked-gutter exposure: gutters retained under compact crop never pass
//!    through if later exposed via viewport pan/width change or wide strap.
//! 5. Wide strap (`x = 0..839` visible): all 840 visible columns remain
//!    protected against `x = 20..819` partial redraws (`NULL`, `{0,0,840,480}`,
//!    and `{20,0,820,480}` rects) and `30x30` patches while full 840-column
//!    uniform and pattern redraws pass cleanly.
use std::{cell::Cell, collections::BTreeSet};

use super::{
    stock_pattern, Board, B, BACK_SLOT, BUSY, FOCUS, FRAMES, FRONT_SLOT, LR, PAGE, PENDING,
    PIXELS, PRESENT, R0, ROOT, SERVICE_SLOT, SP, STOP, STRAP_REG, SURFACE, TOP, VISIBLE, WM_DEPTH,
    WM_STACK_BASE,
};

const W: usize = 840;
const H: usize = 480;
const COMPACT_FLAG: u32 = 0xa000_96e0;
const VP_X_ADDR: u32 = 0xa031_da30;
const VP_Y_ADDR: u32 = 0xa031_da34;
const VP_W_ADDR: u32 = 0xa031_da38;
const VP_H_ADDR: u32 = 0xa031_da3a;
const RECT_ADDR: u32 = 0xa019_1000;
const PRESENT1_DEFAULT_RECT_OFF: usize = 0x5b53d0; // VMA 0x206b39d0

fn wr16(b: &Board, addr: u32, val: u16) {
    b.d.write(addr, &val.to_le_bytes());
}

fn set_strap(b: &Board, wide: bool) {
    b.d.put(STRAP_REG, if wide { 1 << 20 } else { 0 });
    b.d.run(0x313e2c, 0, &[]);
    assert_eq!(b.d.run(0x313e10, 0, &[]), u32::from(!wide));
    assert_eq!(b.d.get(COMPACT_FLAG), u32::from(!wide));
}

fn put_rect(b: &Board, r: [i32; 4]) -> u32 {
    for (i, v) in r.into_iter().enumerate() {
        b.d.put(RECT_ADDR + 4 * i as u32, v as u32);
    }
    RECT_ADDR
}

fn solid_bgra(bgra: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::with_capacity(PIXELS);
    for _ in 0..(W * H) {
        out.extend_from_slice(&bgra);
    }
    out
}

fn copy_rect(dst: &mut [u8], src: &[u8], x0: usize, y0: usize, x1: usize, y1: usize) {
    for y in y0..y1 {
        let off = (y * W + x0) * 4;
        let len = (x1 - x0) * 4;
        dst[off..off + len].copy_from_slice(&src[off..off + len]);
    }
}

fn patch_bytes(frame: &[u8], x0: usize, y0: usize, w: usize, h: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(w * h * 4);
    for y in y0..y0 + h {
        let off = (y * W + x0) * 4;
        out.extend_from_slice(&frame[off..off + w * 4]);
    }
    out
}

/// Locate a 30x30 non-uniform (>= 8 distinct colors) Material patch strictly
/// inside `[min_x, max_x) x [0, H)`.
fn find_nonuniform_30x30(frame: &[u8], min_x: usize, max_x: usize) -> (usize, usize, Vec<u8>) {
    for y0 in (10..H - 35).step_by(11) {
        for x0 in (min_x + 4..max_x - 34).step_by(11) {
            let p = patch_bytes(frame, x0, y0, 30, 30);
            let mut uniq = BTreeSet::new();
            for px in p.chunks_exact(4) {
                uniq.insert([px[0], px[1], px[2], px[3]]);
                if uniq.len() >= 8 {
                    return (x0, y0, p);
                }
            }
        }
    }
    panic!("could not find non-uniform 30x30 Material patch in x=[{min_x},{max_x})");
}

/// Put two distinct Material frames into BOTH hardware slots by presenting
/// the current page into the first slot and toggling between Home and EQ for
/// the second slot, returning `(first_rgba, second_rgba)`.
fn occupy_both_slots(b: &Board, base_ms: &mut u32) -> (Vec<u8>, Vec<u8>) {
    let first = b.present(0, true);
    let slot_a = b.d.get(FRONT_SLOT);
    let (target_page, y) = if b.s(PAGE) == 0 { (1, 144) } else { (0, 51) };
    b.tap(*base_ms, 44, y);
    *base_ms += 200;
    assert_eq!(b.s(PAGE), target_page, "expected page toggle to populate second slot");
    let second = b.present(1, true);
    let slot_b = b.d.get(FRONT_SLOT);
    assert_ne!(slot_a, slot_b, "both framebuffer slots must hold Material");
    assert_eq!(b.d.get(BACK_SLOT), slot_a);
    assert_ne!(first, second, "second Material frame must differ from first");
    (first, second)
}

/// Invoke `avh_present(rect)` at `PRESENT[site]` and verify invariants:
/// - `BUSY == 0`, `VISIBLE == 0`, return value `1`
/// - active `FRONT_SLOT` and `SERVICE_SLOT` untouched
/// - `BACK_SLOT` pixels unmodified (zero overwrite of newly drawn pixels)
/// - returns whether `BACK_SLOT` flipped to `FRONT_SLOT`.
fn present_check(
    b: &Board,
    site: usize,
    rect: Option<[i32; 4]>,
    svc_guard: &[u8],
    label: &str,
) -> bool {
    let slot = b.d.get(BACK_SLOT);
    let front_idx = 1 - slot as usize;
    assert_eq!(b.d.get(FRONT_SLOT), front_idx as u32, "{label}: wrong initial front slot");
    let back_buf = FRAMES[slot as usize];
    let front_buf = FRAMES[front_idx];
    let front_before = b.d.bytes(front_buf, PIXELS);
    let back_before = b.d.bytes(back_buf, PIXELS);

    let arg = rect.map(|r| put_rect(b, r)).unwrap_or(0);
    b.d.put(PENDING, 1);
    let pc = PRESENT[site];
    assert_eq!(b.call(pc, pc + 4, &[arg]), 1, "{label}: avh_present return");
    assert_eq!(b.s(BUSY), 0, "{label}: busy lock leaked");
    assert_eq!(b.s(VISIBLE), 0, "{label}: visible unexpectedly set");
    assert!(
        b.d.bytes(front_buf, PIXELS) == front_before,
        "{label}: modified active front buffer"
    );
    assert!(
        b.d.bytes(SERVICE_SLOT, PIXELS) == svc_guard,
        "{label}: modified service slot 3"
    );
    assert!(
        b.d.bytes(back_buf, PIXELS) == back_before,
        "{label}: modified newly drawn pixels in back slot"
    );
    let flipped = b.d.get(FRONT_SLOT) == slot;
    if flipped {
        assert_eq!(b.d.get(BACK_SLOT), 1 - slot, "{label}: back slot did not rotate");
        assert_eq!(b.d.get(PENDING), 0, "{label}: PENDING did not clear on flip");
    } else {
        assert_eq!(b.d.get(FRONT_SLOT), front_idx as u32, "{label}: front slot changed despite block");
        assert_eq!(b.d.get(BACK_SLOT), slot, "{label}: back slot rotated despite block");
    }
    flipped
}

/// Phase 1: Confirm exact hardware scanout crop (`0x22c500` -> `0x95d90`) and
/// stock half-open rect semantics (`0x206b39d0` = `{0, 0, 840, 480}`).
fn verify_scanout_and_rect_semantics(image: &[u8], state: u32) {
    let rect_words: [i32; 4] = [
        i32::from_le_bytes(image[PRESENT1_DEFAULT_RECT_OFF..PRESENT1_DEFAULT_RECT_OFF + 4].try_into().unwrap()),
        i32::from_le_bytes(image[PRESENT1_DEFAULT_RECT_OFF + 4..PRESENT1_DEFAULT_RECT_OFF + 8].try_into().unwrap()),
        i32::from_le_bytes(image[PRESENT1_DEFAULT_RECT_OFF + 8..PRESENT1_DEFAULT_RECT_OFF + 12].try_into().unwrap()),
        i32::from_le_bytes(image[PRESENT1_DEFAULT_RECT_OFF + 12..PRESENT1_DEFAULT_RECT_OFF + 16].try_into().unwrap()),
    ];
    assert_eq!(
        rect_words,
        [0, 0, W as i32, H as i32],
        "stock PRESENT[1] default rect at 0x206b39d0 must be half-open [0, 0, 840, 480]"
    );

    let b = Board::init(image, state);
    for wide in [false, true] {
        set_strap(&b, wide);
        wr16(&b, VP_W_ADDR, W as u16);
        wr16(&b, VP_H_ADDR, H as u16);
        b.d.put(VP_X_ADDR, 0);
        b.d.put(VP_Y_ADDR, 0);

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
            "stock 0x22c500 scanout crop mismatch for wide={wide}"
        );
    }
}

/// Stock writes after the flip must survive on screen without contaminating
/// the cached uniform colors used to reconstruct the Rust canvas.
fn uniform_tile_readback(image: &[u8], state: u32) {
    let b = Board::init(image, state);
    b.start();
    let mut rgba = [0x12, 0x34, 0x56, 0xff].repeat(W * H);
    // Only the last pixel's alpha makes the adjacent tile x=34..47 mixed.
    let last = 14 * W + 47;
    rgba[4 * last + 3] = 0x80;
    b.d.write(b.s(SURFACE), &rgba);

    let slot = b.d.get(BACK_SLOT);
    let frame = FRAMES[slot as usize];
    let offsets = [0, 20, 420, 819, 820, W * H - 1].map(|i| 4 * i as u32);
    let stock = 0xffab_cdef;
    // Third owner check is after stock_present and before canvas restoration.
    let rc = b.present_at_window_hit(0, 3, &vec![0x55; PIXELS], |board, buf| {
        for offset in offsets {
            board.d.put(buf + offset, stock);
        }
    });
    assert_eq!(rc, 1);
    assert_eq!(b.d.get(FRONT_SLOT), slot);
    assert_eq!(b.s(VISIBLE), 1);
    assert_eq!(b.s(BUSY), 0);
    for offset in offsets {
        assert_eq!(b.d.get(frame + offset), stock, "stock pixel changed at byte {offset}");
    }
    assert_eq!(b.d.get(frame + 4 * last as u32), 0x8012_3456);
    assert!(b.d.bytes(b.s(SURFACE), PIXELS) == rgba, "uniform or mixed tile restored incorrectly");
}

/// Phase 2 & 3: Compact strap (`x = 20..819` visible):
/// - Full visible redraws (`x = 20..819` and `x = 15..824`) for both camera
///   (`TOP = 17`) and popup (`WM_DEPTH = 2`), uniform and pattern, `NULL` and
///   `{20, 0, 820, 480}` rects, accept immediately without livelock or pixel
///   modification while invisible gutters retain old Material stripes.
/// - Actual visible residual `30x30` Material patch, partial overlays, and
///   partial visible column spans (`x = 40..819`) stay blocked.
fn compact_camera_and_popup_handoff(image: &[u8], state: u32) {
    let b = Board::init(image, state);
    set_strap(&b, false);
    let svc_guard = vec![0x77u8; PIXELS];
    b.d.write(SERVICE_SLOT, &svc_guard);
    b.start();

    let mut ms = 3200u32;
    let (expected_home, expected_eq) = occupy_both_slots(&b, &mut ms);

    // --- 2A: Home/EQ in both slots -> TOP=17 (reverse camera) -> x=20..819 redraws ---
    b.d.put(TOP, 17);
    ms += 50;
    b.tick(ms);
    assert_eq!(b.s(FOCUS), 0);

    // Slot A: uniform solid black across visible x=20..819, gutters untouched, rect=NULL.
    {
        let slot_a = b.d.get(BACK_SLOT);
        let mat_a = b.d.bytes(FRAMES[slot_a as usize], PIXELS);
        let mut cam_unif = mat_a.clone();
        copy_rect(&mut cam_unif, &solid_bgra([0, 0, 0, 255]), 20, 0, 820, H);
        // Confirm invisible gutters still hold old Material stripes.
        assert_eq!(patch_bytes(&cam_unif, 0, 0, 20, H), patch_bytes(&mat_a, 0, 0, 20, H));
        assert_eq!(patch_bytes(&cam_unif, 820, 0, 20, H), patch_bytes(&mat_a, 820, 0, 20, H));
        b.d.write(FRAMES[slot_a as usize], &cam_unif);
        assert!(
            present_check(&b, 0, None, &svc_guard, "compact camera x=20..819 uniform rect=NULL"),
            "REGRESSION — compact uniform x=20..819 camera redraw rejected due to invisible gutters"
        );
    }

    // Slot B: non-uniform pattern across visible x=20..819, gutters untouched, rect={20,0,820,480}.
    {
        let slot_b = b.d.get(BACK_SLOT);
        let mat_b = b.d.bytes(FRAMES[slot_b as usize], PIXELS);
        let mut cam_pat = mat_b.clone();
        copy_rect(&mut cam_pat, &stock_pattern(0xc101_0001), 20, 0, 820, H);
        assert_eq!(patch_bytes(&cam_pat, 0, 0, 20, H), patch_bytes(&mat_b, 0, 0, 20, H));
        assert_eq!(patch_bytes(&cam_pat, 820, 0, 20, H), patch_bytes(&mat_b, 820, 0, 20, H));
        b.d.write(FRAMES[slot_b as usize], &cam_pat);
        assert!(
            present_check(
                &b,
                1,
                Some([20, 0, 820, H as i32]),
                &svc_guard,
                "compact camera x=20..819 pattern rect={20,0,820,480}",
            ),
            "REGRESSION — compact pattern x=20..819 camera redraw rejected with valid compact rect"
        );
    }

    // Return to Home and re-occupy both slots.
    b.d.put(TOP, 43);
    ms += 50;
    b.tick(ms);
    ms += 2000;
    b.tick(ms);
    let (resumed_eq, home_again) = occupy_both_slots(&b, &mut ms);
    assert!(resumed_eq == expected_eq, "resumed EQ frame differs after camera handoff");
    assert!(home_again == expected_home, "recovered Home frame differs after camera handoff");

    // --- 2B: Popup (WM_DEPTH=2) -> aligned-edge x=15..824 full visible redraw ---
    // Covers all 800 visible columns plus 5px margin, leaving ONLY outer 15 columns
    // x=0..14 and x=825..839 as old Material stripes (triggers exact 15x15 livelock
    // when tile columns are not aligned to the x=20/820 crop boundary).
    b.d.put(WM_DEPTH, 2);
    b.d.put(WM_STACK_BASE + 4, ROOT + 0x100);
    ms += 50;
    b.tick(ms);
    assert_eq!(b.s(FOCUS), 0);

    {
        let slot_a = b.d.get(BACK_SLOT);
        let mut pop_unif = b.d.bytes(FRAMES[slot_a as usize], PIXELS);
        copy_rect(&mut pop_unif, &solid_bgra([0x30, 0x20, 0x10, 0xff]), 15, 0, 825, H);
        b.d.write(FRAMES[slot_a as usize], &pop_unif);
        assert!(
            present_check(&b, 0, None, &svc_guard, "compact popup x=15..824 uniform rect=NULL"),
            "REGRESSION — compact popup x=15..824 uniform redraw livelocked on outer 15-col gutter"
        );
    }
    {
        let slot_b = b.d.get(BACK_SLOT);
        let mut pop_pat = b.d.bytes(FRAMES[slot_b as usize], PIXELS);
        copy_rect(&mut pop_pat, &stock_pattern(0xc202_0002), 15, 0, 825, H);
        b.d.write(FRAMES[slot_b as usize], &pop_pat);
        assert!(
            present_check(
                &b,
                1,
                Some([20, 0, 820, H as i32]),
                &svc_guard,
                "compact popup x=15..824 pattern rect={20,0,820,480}",
            ),
            "REGRESSION — compact popup x=15..824 pattern redraw livelocked on outer 15-col gutter"
        );
    }

    // Dismiss popup, re-occupy both slots, then test compact containment blocks.
    b.d.put(WM_DEPTH, 1);
    b.d.put(WM_STACK_BASE + 4, 0);
    ms += 50;
    b.tick(ms);
    ms += 2000;
    b.tick(ms);
    let _ = occupy_both_slots(&b, &mut ms);

    b.d.put(TOP, 17);
    ms += 50;
    b.tick(ms);
    assert_eq!(b.s(FOCUS), 0);

    // --- 3A: Residual visible 30x30 non-uniform Material patch inside x=20..819 MUST BLOCK ---
    let slot = b.d.get(BACK_SLOT);
    let mat_bytes = b.d.bytes(FRAMES[slot as usize], PIXELS);
    let (px0, py0, _patch) = find_nonuniform_30x30(&mat_bytes, 20, 820);
    {
        let mut with_30x30 = mat_bytes.clone();
        copy_rect(&mut with_30x30, &stock_pattern(0xc303_cafe), 20, 0, 820, H);
        copy_rect(&mut with_30x30, &mat_bytes, px0, py0, px0 + 30, py0 + 30);
        b.d.write(FRAMES[slot as usize], &with_30x30);
        assert!(
            !present_check(&b, 0, None, &svc_guard, "compact 30x30 visible patch rect=NULL"),
            "REGRESSION — residual visible 30x30 Material patch leaked on compact strap (NULL rect)"
        );
        assert!(
            !present_check(
                &b,
                1,
                Some([20, 0, 820, H as i32]),
                &svc_guard,
                "compact 30x30 visible patch rect={20,0,820,480}",
            ),
            "REGRESSION — residual visible 30x30 Material patch leaked on compact strap (full rect)"
        );
    }

    // --- 3B: Partial visible overlay inside x=20..819 MUST BLOCK ---
    {
        let mut partial_overlay = mat_bytes.clone();
        copy_rect(&mut partial_overlay, &stock_pattern(0xc304_beef), 120, 80, 700, 400);
        b.d.write(FRAMES[slot as usize], &partial_overlay);
        assert!(
            !present_check(&b, 0, None, &svc_guard, "compact partial overlay rect=NULL"),
            "REGRESSION — partial visible overlay leaked Material on compact strap (NULL rect)"
        );
        assert!(
            !present_check(
                &b,
                1,
                Some([120, 80, 700, 400]),
                &svc_guard,
                "compact partial overlay rect={120,80,700,400}",
            ),
            "REGRESSION — partial visible overlay leaked Material on compact strap (partial rect)"
        );
    }

    // --- 3C: Partial visible column span x=40..819 (visible x=20..39 untouched) MUST BLOCK ---
    {
        let mut partial_cols = mat_bytes.clone();
        copy_rect(&mut partial_cols, &solid_bgra([0, 0, 0, 255]), 40, 0, 820, H);
        b.d.write(FRAMES[slot as usize], &partial_cols);
        assert!(
            !present_check(&b, 0, None, &svc_guard, "compact partial x=40..819 rect=NULL"),
            "REGRESSION — partial visible columns x=40..819 leaked visible left Material edge"
        );
        assert!(
            !present_check(
                &b,
                1,
                Some([40, 0, 820, H as i32]),
                &svc_guard,
                "compact partial x=40..819 rect={40,0,820,480}",
            ),
            "REGRESSION — partial visible columns x=40..819 leaked with partial rect"
        );
    }

    // Clean full visible redraw unblocks immediately without modifying new pixels.
    {
        let mut clean_cam = mat_bytes;
        copy_rect(&mut clean_cam, &stock_pattern(0xc305_feed), 20, 0, 820, H);
        b.d.write(FRAMES[slot as usize], &clean_cam);
        assert!(
            present_check(&b, 0, Some([20, 0, 820, H as i32]), &svc_guard, "compact recovery full visible"),
            "clean full visible compact redraw failed to unblock after partial rejections"
        );
    }
}

/// Phase 4: Masked compact gutters retained during compact handoff MUST NOT
/// pass through if later becoming visible (via viewport pan/width or wide strap).
fn masked_gutters_exposed_later(image: &[u8], state: u32) {
    let b = Board::init(image, state);
    set_strap(&b, false);
    let svc_guard = vec![0x77u8; PIXELS];
    b.d.write(SERVICE_SLOT, &svc_guard);
    b.start();

    let mut ms = 3200u32;
    let _ = occupy_both_slots(&b, &mut ms);

    b.d.put(TOP, 17);
    ms += 50;
    b.tick(ms);
    assert_eq!(b.s(FOCUS), 0);

    // Accept compact x=20..819 redraw on slot_a while gutters x=0..19, 820..839 keep Material.
    let slot_a = b.d.get(BACK_SLOT);
    let mat_a = b.d.bytes(FRAMES[slot_a as usize], PIXELS);
    let mut compact_a = mat_a.clone();
    copy_rect(&mut compact_a, &solid_bgra([0x10, 0x10, 0x10, 0xff]), 20, 0, 820, H);
    b.d.write(FRAMES[slot_a as usize], &compact_a);
    assert!(present_check(
        &b,
        0,
        Some([20, 0, 820, H as i32]),
        &svc_guard,
        "compact accept slot_a leaving Material gutters",
    ));

    // Flip full frame on slot_b so BACK_SLOT rotates back to slot_a.
    let slot_b = b.d.get(BACK_SLOT);
    assert_ne!(slot_b, slot_a);
    b.d.write(FRAMES[slot_b as usize], &stock_pattern(0xd101_0001));
    assert!(present_check(&b, 1, None, &svc_guard, "rotate back to slot_a"));
    assert_eq!(b.d.get(BACK_SLOT), slot_a);

    // Refresh only x=20..819 on slot_a; gutters x=0..19 and x=820..839 still hold Material!
    let mut still_mat_gutters = b.d.bytes(FRAMES[slot_a as usize], PIXELS);
    copy_rect(&mut still_mat_gutters, &stock_pattern(0xd102_0002), 20, 0, 820, H);
    assert_eq!(
        patch_bytes(&still_mat_gutters, 0, 0, 20, H),
        patch_bytes(&mat_a, 0, 0, 20, H)
    );
    assert_eq!(
        patch_bytes(&still_mat_gutters, 820, 0, 20, H),
        patch_bytes(&mat_a, 820, 0, 20, H)
    );
    b.d.write(FRAMES[slot_a as usize], &still_mat_gutters);

    // 4A: Expose gutters via nonzero viewport pan (vp_x = 4) -> MUST BLOCK.
    b.d.put(VP_X_ADDR, 4);
    assert!(
        !present_check(&b, 0, None, &svc_guard, "exposed gutter via vp_x=4"),
        "REGRESSION — masked Material gutter passed through when viewport pan exposed edges"
    );
    b.d.put(VP_X_ADDR, 0);

    // 4B: Expose gutters via uncropped viewport width (vp_w = 800 != 840) -> MUST BLOCK.
    wr16(&b, VP_W_ADDR, 800);
    assert!(
        !present_check(&b, 1, None, &svc_guard, "exposed gutter via vp_w=800"),
        "REGRESSION — masked Material gutter passed through when viewport width disabled crop"
    );
    wr16(&b, VP_W_ADDR, W as u16);

    // 4C: Expose gutters by switching from compact to wide strap -> MUST BLOCK.
    set_strap(&b, true);
    assert!(
        !present_check(&b, 0, None, &svc_guard, "exposed gutter via compact->wide strap"),
        "REGRESSION — masked Material gutter passed through after switching to wide strap"
    );

    // 4D: Full 840-column overwrite clears the now-visible gutters and accepts cleanly.
    b.d.write(FRAMES[slot_a as usize], &stock_pattern(0xd103_0003));
    assert!(
        present_check(&b, 1, Some([0, 0, W as i32, H as i32]), &svc_guard, "wide full overwrite clears gutters"),
        "full 840-column redraw failed to clear previously masked gutters on wide strap"
    );
}

/// Phase 5: Wide strap (`x = 0..839` visible) MUST protect all 840 visible
/// columns against `x = 20..819` partial redraws and `30x30` patches while
/// accepting full 840-column uniform and pattern redraws without modification.
fn wide_strap_protects_all_columns(image: &[u8], state: u32) {
    let b = Board::init(image, state);
    set_strap(&b, true);
    let svc_guard = vec![0x77u8; PIXELS];
    b.d.write(SERVICE_SLOT, &svc_guard);
    b.start();

    let mut ms = 3200u32;
    let _ = occupy_both_slots(&b, &mut ms);

    b.d.put(TOP, 17);
    ms += 50;
    b.tick(ms);
    assert_eq!(b.s(FOCUS), 0);

    let slot_a = b.d.get(BACK_SLOT);
    let mat_a = b.d.bytes(FRAMES[slot_a as usize], PIXELS);

    // 5A: 800-column x=20..819 redraw leaves 20 visible Material columns on each edge -> MUST BLOCK.
    {
        let mut wide_partial_unif = mat_a.clone();
        copy_rect(&mut wide_partial_unif, &solid_bgra([0, 0, 0, 255]), 20, 0, 820, H);
        b.d.write(FRAMES[slot_a as usize], &wide_partial_unif);
        assert!(
            !present_check(&b, 0, None, &svc_guard, "wide partial x=20..819 uniform rect=NULL"),
            "REGRESSION — wide strap leaked visible x=0..19/820..839 Material edges (uniform, NULL rect)"
        );
        assert!(
            !present_check(
                &b,
                1,
                Some([0, 0, W as i32, H as i32]),
                &svc_guard,
                "wide partial x=20..819 uniform rect={0,0,840,480}",
            ),
            "REGRESSION — wide strap leaked visible Material edges (uniform, full rect)"
        );
        assert!(
            !present_check(
                &b,
                0,
                Some([20, 0, 820, H as i32]),
                &svc_guard,
                "wide partial x=20..819 uniform rect={20,0,820,480}",
            ),
            "REGRESSION — wide strap leaked visible Material edges (uniform, compact rect)"
        );

        let mut wide_partial_pat = mat_a.clone();
        copy_rect(&mut wide_partial_pat, &stock_pattern(0xe101_0001), 20, 0, 820, H);
        b.d.write(FRAMES[slot_a as usize], &wide_partial_pat);
        assert!(
            !present_check(&b, 1, None, &svc_guard, "wide partial x=20..819 pattern rect=NULL"),
            "REGRESSION — wide strap leaked visible Material edges (pattern, NULL rect)"
        );
    }

    // 5B: Residual 30x30 non-uniform Material patch on wide strap -> MUST BLOCK.
    {
        let (px0, py0, _) = find_nonuniform_30x30(&mat_a, 0, W);
        let mut with_30x30 = stock_pattern(0xe102_cafe);
        copy_rect(&mut with_30x30, &mat_a, px0, py0, px0 + 30, py0 + 30);
        b.d.write(FRAMES[slot_a as usize], &with_30x30);
        assert!(
            !present_check(&b, 0, None, &svc_guard, "wide 30x30 visible patch rect=NULL"),
            "REGRESSION — wide strap leaked residual 30x30 Material patch"
        );
    }

    // 5C: Full 840-column redraws on BOTH slots (uniform + pattern) accept cleanly.
    b.d.write(FRAMES[slot_a as usize], &solid_bgra([0x20, 0x30, 0x40, 0xff]));
    assert!(
        present_check(&b, 0, None, &svc_guard, "wide full x=0..839 uniform rect=NULL"),
        "wide strap rejected legitimate full 840-column uniform camera frame"
    );

    let slot_b = b.d.get(BACK_SLOT);
    assert_ne!(slot_b, slot_a);
    b.d.write(FRAMES[slot_b as usize], &stock_pattern(0xe103_beef));
    assert!(
        present_check(
            &b,
            1,
            Some([0, 0, W as i32, H as i32]),
            &svc_guard,
            "wide full x=0..839 pattern rect={0,0,840,480}",
        ),
        "wide strap rejected legitimate full 840-column pattern camera frame"
    );
}

pub(super) fn crop(image: &[u8], state: u32) -> String {
    verify_scanout_and_rect_semantics(image, state);
    uniform_tile_readback(image, state);
    compact_camera_and_popup_handoff(image, state);
    masked_gutters_exposed_later(image, state);
    wide_strap_protects_all_columns(image, state);
    "Compact crop (x=20..819 / x=15..824 camera+popup uniform+pattern, NULL+valid rects, 30x30/partial containment), masked-gutter exposure guard, and wide 840-col edge protection passed.".into()
}
