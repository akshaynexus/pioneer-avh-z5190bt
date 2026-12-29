//! Packaged-image ARMv7-A Unicorn verification for Material Home source routing.
//!
//! Exercises actual ARM scheduled controller hooks (`avh_dispatch`, `avh_drain`,
//! `avh_present`) and actual Material Home touch hitboxes against synthetic
//! India 8.11 stock RAM state, intercepting stock switch handoffs at the four
//! verified service boundaries (`stock_select_source`, `stock_win_open`,
//! `stock_win_close`, `stock_aap_show`).
//!
//! Scope: CPU-only software fixture. Synthetic stock RAM and intercepted
//! service boundaries never constitute a real phone, USB, or in-car test.
use super::{
    Board, BACK_SLOT, BUSY, CLAIMED, DESC_BASE, DIRTY, DISABLED, FLOOR, FOCUS, LOST, PAGE,
    PRESSED, REDRAW_INHIBIT, ROOT, STACK_TOP, SURFACE, TOP, UI_TCB, VISIBLE, WINDOW, WM_DEPTH,
    WM_STACK_BASE,
};

// Verified India 8.11 stock switch handoff service boundaries (see docs/SOURCE-ROUTING.md).
const STOCK_WIN_OPEN: u32 = 0x2042_4fbc;
const STOCK_WIN_CLOSE: u32 = 0x2042_5270;
const STOCK_SELECT_SOURCE: u32 = 0x2045_fe90;
const STOCK_AAP_SHOW: u32 = 0x2046_3ba0;

// Unused low guest pages for the zero-hook ARM32 service-boundary interceptor and log.
const STUB_PAGE: u32 = 0x00d8_0000;
const LOG_PAGE: u32 = 0x00d9_0000;
const ARM_LDR_PC_NEXT: u32 = 0xe51f_f004; // ldr pc, [pc, #-4]

// ARM32 interceptor stub mapped at STUB_PAGE:
//   +0x00: tag=1 (stock_select_source)
//   +0x08: tag=2 (stock_win_open)
//   +0x10: tag=3 (stock_win_close)
//   +0x18: tag=4 (stock_aap_show)
//   +0x20: records [tag, r0, r1, r2, r3, state.busy, *UI_TCB, caller_sp] at LOG_PAGE+0x20+idx*32,
//          optionally updates *TOP when LOG_PAGE+4 has bit 31 set (for tag!=3 or r0==43), returns.
const INTERCEPT_STUB: [u32; 42] = [
    0xe3a0_c001, 0xea00_0005, // tramp1: mov r12, #1; b common
    0xe3a0_c002, 0xea00_0003, // tramp2: mov r12, #2; b common
    0xe3a0_c003, 0xea00_0001, // tramp3: mov r12, #3; b common
    0xe3a0_c004, 0xeaff_ffff, // tramp4: mov r12, #4; b common
    0xe92d_40f0, // push {r4, r5, r6, r7, lr}
    0xe300_4000, // movw r4, #0x0000
    0xe340_40d9, // movt r4, #0x00d9 (LOG_PAGE)
    0xe594_5000, // ldr  r5, [r4]
    0xe355_0078, // cmp  r5, #120
    0x2a00_0010, // bhs  check_sync
    0xe285_6001, // add  r6, r5, #1
    0xe584_6000, // str  r6, [r4]
    0xe284_6020, // add  r6, r4, #32
    0xe086_6285, // add  r6, r6, r5, lsl #5
    0xe586_c000, // str  r12, [r6, #0]
    0xe586_0004, // str  r0,  [r6, #4]
    0xe586_1008, // str  r1,  [r6, #8]
    0xe586_200c, // str  r2,  [r6, #12]
    0xe586_3010, // str  r3,  [r6, #16]
    0xe594_7008, // ldr  r7, [r4, #8]   (&state.busy)
    0xe597_7000, // ldr  r7, [r7]
    0xe586_7014, // str  r7, [r6, #20]
    0xe594_700c, // ldr  r7, [r4, #12]  (&UI_TCB)
    0xe597_7000, // ldr  r7, [r7]
    0xe586_7018, // str  r7, [r6, #24]
    0xe28d_7014, // add  r7, sp, #20    (caller SP)
    0xe586_701c, // str  r7, [r6, #28]
    0xe594_5004, // check_sync: ldr r5, [r4, #4]
    0xe315_0102, // tst  r5, #0x80000000
    0x0a00_0006, // beq  done
    0xe35c_0003, // cmp  r12, #3
    0x1a00_0001, // bne  do_sync
    0xe350_002b, // cmp  r0, #43
    0x1a00_0002, // bne  done
    0xe3c5_5102, // do_sync: bic r5, r5, #0x80000000
    0xe594_7010, // ldr  r7, [r4, #16]  (&TOP)
    0xe587_5000, // str  r5, [r7]
    0xe8bd_80f0, // done: pop {r4, r5, r6, r7, pc}
];

// Synthetic India 8.11 stock status-manager RAM addresses (verified in tools/sources-check.rs).
const STSMNG_CFG_PTR: u32 = 0xa040_3758;
const STSMNG_CFG_BUF: u32 = 0xa05a_0000;
const STSMNG_COMMON: u32 = 0xa040_3abc;
const STSMNG_DISP_SEL: u32 = 0xa041_5160;
const STSMNG_DISP: u32 = 0xa041_5164;
const STSMNG_TEXT_SEL: u32 = 0xa045_8a58;
const STSMNG_TEXT: u32 = 0xa045_8a5c;
const USB_CONNECTED_FLAG: u32 = 0xa000_73a8;
const USB_DEV_TYPE_RAW: u32 = 0xa000_73ac;
const IDL_STATE_BYTE: u32 = 0xa008_8695;
const AAP_DISALLOW_FLAG: u32 = 0xa047_0198;

// Default Material Home tile centers in factory_home (840x480 compact viewport).
const TILE_CARPLAY: (u32, u32) = (220, 168);
const TILE_ANDROID_AUTO: (u32, u32) = (456, 168);
const TILE_BLUETOOTH: (u32, u32) = (692, 168);
const TILE_RADIO: (u32, u32) = (220, 348);
const TILE_USB: (u32, u32) = (456, 348);
const TILE_AUX: (u32, u32) = (692, 348);

const RAIL_HOME: (u32, u32) = (44, 51);
const HOME_EDIT: (u32, u32) = (758, 42);

const AVAIL_RADIO: u8 = 1 << 6;
const AVAIL_USB: u8 = 1 << 1;
const AVAIL_AUX: u8 = 1 << 3;
const AVAIL_AV_ONLY: u8 = 1 << 5;
const AVAIL_BT: u8 = 1 << 4;
const AVAIL_ALL: [u8; 4] = [AVAIL_RADIO, AVAIL_USB | AVAIL_AUX, AVAIL_BT, 0];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Handoff {
    SelectSource(u32, u32),
    WinOpen(u32, u32, u32, u32),
    WinClose(u32, u32),
    AapShow(u32),
}

struct SourceFixture {
    b: Board,
}

impl SourceFixture {
    fn new(image: &[u8], state: u32) -> Self {
        let b = Board::init(image, state);
        // Map isolated interceptor code + log pages and veneer the 4 side-effectful
        // stock handoff boundaries inside this Unicorn instance only (input image
        // bytes are never modified). Read-only stock getters execute real ARM code.
        b.d.map(STUB_PAGE, 4096, 5);
        b.d.map(LOG_PAGE, 4096, 3);
        for (i, &word) in INTERCEPT_STUB.iter().enumerate() {
            b.d.put(STUB_PAGE + (i as u32) * 4, word);
        }
        b.d.put(LOG_PAGE, 0);
        b.d.put(LOG_PAGE + 4, 0);
        b.d.put(LOG_PAGE + 8, state + 4 * BUSY);
        b.d.put(LOG_PAGE + 12, UI_TCB);
        b.d.put(LOG_PAGE + 16, TOP);
        for (vma, tramp_off) in [
            (STOCK_SELECT_SOURCE, 0x00u32),
            (STOCK_WIN_OPEN, 0x08u32),
            (STOCK_WIN_CLOSE, 0x10u32),
            (STOCK_AAP_SHOW, 0x18u32),
        ] {
            b.d.put(vma, ARM_LDR_PC_NEXT);
            b.d.put(vma + 4, STUB_PAGE + tramp_off);
        }
        b.d.flush_tb();
        Self { b }
    }

    fn run_scoped<R>(&self, body: impl FnOnce(&Self) -> R) -> R {
        let out = body(self);
        assert_eq!(
            self.b.d.get(LOG_PAGE),
            0,
            "unexpected unconsumed stock handoffs at end of scope"
        );
        out
    }

    fn intercept<R>(
        &self,
        sync_handoff_win: Option<u32>,
        body: impl FnOnce() -> R,
    ) -> (R, Vec<Handoff>) {
        let d = &self.b.d;
        assert_eq!(
            d.get(LOG_PAGE),
            0,
            "unexpected stray stock handoffs before step"
        );
        d.put(
            LOG_PAGE + 4,
            sync_handoff_win.map_or(0, |w| w | 0x8000_0000),
        );
        let out = body();
        d.put(LOG_PAGE + 4, 0);
        let count = d.get(LOG_PAGE);
        assert!(count <= 120, "handoff log overflow ({count})");
        d.put(LOG_PAGE, 0);
        let mut calls = Vec::with_capacity(count as usize);
        for i in 0..count {
            let base = LOG_PAGE + 0x20 + i * 32;
            let tag = d.get(base);
            let r0 = d.get(base + 4);
            let r1 = d.get(base + 8);
            let r2 = d.get(base + 12);
            let r3 = d.get(base + 16);
            let busy = d.get(base + 20);
            let tcb = d.get(base + 24);
            let sp = d.get(base + 28);
            let (label, call) = match tag {
                1 => ("stock_select_source", Handoff::SelectSource(r0, r1)),
                2 => ("stock_win_open", Handoff::WinOpen(r0, r1, r2, r3)),
                3 => ("stock_win_close", Handoff::WinClose(r0, r1)),
                4 => ("stock_aap_show", Handoff::AapShow(r0)),
                _ => panic!("unknown handoff tag {tag}"),
            };
            assert_eq!(
                busy, 0,
                "{label}: stock handoff dispatched while holding controller busy lease"
            );
            assert_eq!(
                tcb, self.b.ui,
                "{label}: stock handoff dispatched outside UI task 31"
            );
            assert!(
                !(FLOOR..=STACK_TOP).contains(&sp),
                "{label}: stock handoff dispatched on Material private stack ({sp:#x})"
            );
            calls.push(call);
        }
        (out, calls)
    }

    fn reset_stock(&self) {
        let d = &self.b.d;
        d.put(STSMNG_CFG_PTR, 0);
        d.write(STSMNG_CFG_BUF, &[0u8; 128]);
        d.write(STSMNG_DISP_SEL, &[0]);
        d.write(STSMNG_DISP, &[0u8; 16]);
        d.write(STSMNG_DISP + 393, &[0u8; 8]);
        d.write(STSMNG_DISP + 0x1c417, &[0]);
        d.write(STSMNG_DISP + 0x1c41f, &[0]);
        d.write(STSMNG_DISP + 0x1f6fc, &[0u8; 32]);
        d.write(STSMNG_TEXT_SEL, &[0]);
        d.write(STSMNG_TEXT, &[0u8; 160]);
        d.write(STSMNG_COMMON + 0x486, &[0]);
        d.write(STSMNG_COMMON + 0x61b, &[0]);
        d.write(STSMNG_COMMON + 0x8d5, &[0, 0]);
        d.put(USB_CONNECTED_FLAG, 0);
        d.put(USB_DEV_TYPE_RAW, 0);
        d.write(IDL_STATE_BYTE, &[0]);
        d.put(AAP_DISALLOW_FLAG, 0);
        for cat in [1u32, 2, 7] {
            self.set_underlay_windows(cat, &[]);
        }
        d.put(WM_DEPTH, 1);
        d.put(WM_STACK_BASE, ROOT);
        d.put(WM_STACK_BASE + 4, 0);
        d.put(REDRAW_INHIBIT, 0);
        d.put(TOP, 43);
    }

    fn set_stock_av(&self, front_source: u8, avail: [u8; 4], bt_audio_setting: u8) {
        let d = &self.b.d;
        d.put(STSMNG_CFG_PTR, STSMNG_CFG_BUF);
        // Raw stock source IDs: Radio(1), USB(16), BT(23), AUX(14), Off(0).
        d.write(STSMNG_CFG_BUF + 16, &[1, 16, 23, 14, 0, 0xff]);
        d.write(STSMNG_CFG_BUF + 89, &[bt_audio_setting]);
        d.write(STSMNG_DISP_SEL, &[0x10]);
        d.write(STSMNG_TEXT_SEL, &[0x10]);
        d.write(STSMNG_DISP, &[front_source]);
        d.write(STSMNG_DISP + 393, &avail);
    }

    fn set_carplay(&self, active: bool, interrupt: bool) {
        self.b
            .d
            .write(STSMNG_COMMON + 0x8d5, &[u8::from(active), u8::from(interrupt)]);
    }

    fn set_android_auto(&self, connected: bool, allowed: bool, interrupt: bool) {
        let d = &self.b.d;
        d.write(STSMNG_DISP_SEL, &[0x10]);
        d.write(STSMNG_DISP + 0x1c417, &[if connected { 2 } else { 0 }]);
        d.put(AAP_DISALLOW_FLAG, u32::from(!allowed));
        d.write(STSMNG_DISP + 0x1c41f, &[u8::from(interrupt)]);
    }

    fn set_usb_aap_occupied(&self, occupied: bool) {
        self.b.d.put(USB_CONNECTED_FLAG, u32::from(occupied));
        self.b.d.put(USB_DEV_TYPE_RAW, if occupied { 3 } else { 0 });
    }

    fn set_ext_mode(&self, ext_mode: u8) {
        self.b.d.write(STSMNG_COMMON + 0x61b, &[ext_mode]);
    }

    fn set_underlay_windows(&self, cat: u32, wins: &[u32]) {
        assert!(cat < 13 && wins.len() <= 4);
        let d = &self.b.d;
        d.write(WINDOW + cat, &[wins.len() as u8]);
        for i in 0..4u32 {
            let entry = WINDOW + 0x44 + cat * 64 + i * 16;
            d.put(entry, wins.get(i as usize).copied().unwrap_or(0));
            d.write(entry + 4, &[0]);
        }
    }

    fn set_idl_lock(&self, locked: bool) {
        if locked {
            self.set_underlay_windows(1, &[103]);
            self.b.d.write(IDL_STATE_BYTE, &[3]);
        } else {
            self.set_underlay_windows(1, &[]);
            self.b.d.write(IDL_STATE_BYTE, &[0]);
        }
    }

    fn set_radio_playing(&self, subband: u8, digits: [u8; 6], dot: u8, ps: &[u8; 8]) {
        let d = &self.b.d;
        d.write(STSMNG_DISP, &[2]); // AVH_SYS_RADIO
        d.write(STSMNG_DISP + 0x1f6fc, &[1, subband]);
        let mut freq = [0u8; 8];
        freq[0..6].copy_from_slice(&digits);
        freq[6] = dot;
        d.write(STSMNG_DISP + 0x1f702, &freq);
        d.write(STSMNG_DISP + 0x1f70a, ps);
    }

    fn flush_if_dirty(&self, site: &mut usize) -> Option<Vec<u8>> {
        if self.b.s(DIRTY) != 0 {
            let (frame, calls) = self.intercept(None, || self.b.present(*site, true));
            assert!(
                calls.is_empty(),
                "avh_present unexpectedly dispatched stock handoff: {calls:?}"
            );
            *site = 1 - *site;
            Some(frame)
        } else {
            None
        }
    }

    fn tap_raw(
        &self,
        ms: &mut u32,
        pos: (u32, u32),
        sync_handoff_win: Option<u32>,
    ) -> Vec<Handoff> {
        let t = *ms;
        *ms += 120;
        let (_, calls) = self.intercept(sync_handoff_win, || {
            self.b.touch(t, 0, pos.0, pos.1);
            self.b.touch(t + 60, 1, pos.0, pos.1);
        });
        calls
    }

    fn return_to_home_rail(&self, ms: &mut u32, site: &mut usize) {
        let _ = self.flush_if_dirty(site);
        let calls = self.tap_raw(ms, RAIL_HOME, None);
        assert!(calls.is_empty(), "rail Home tap dispatched stock switch: {calls:?}");
        assert_eq!(self.b.s(PAGE), 0, "failed to return to Home page");
        let (frame, pcalls) = self.intercept(None, || self.b.present(*site, true));
        assert!(pcalls.is_empty());
        assert!(!frame.is_empty());
        *site = 1 - *site;
    }

    fn reenter_home_after_release(&self, ms: &mut u32, site: &mut usize) -> Vec<u8> {
        assert_eq!(self.b.s(FOCUS), 0, "expected focus released before Home reentry");
        assert_eq!(self.b.s(VISIBLE), 0);
        assert_eq!(self.b.s(SURFACE), 0);
        self.b.d.put(TOP, 43);
        let t0 = *ms;
        *ms += 2400;
        let (frame, calls) = self.intercept(None, || {
            self.b.tick(t0);
            self.b.tick(t0 + 2000);
            assert_ne!(self.b.s(FOCUS), 0, "Home did not re-open after 2000ms grace");
            assert_eq!(
                self.b.s(PAGE),
                0,
                "Material Home did not reset to Page::Home on reentry"
            );
            let frame = self.b.present(*site, true);
            // Extra idle tick past SOURCE_POLL_MS must produce zero unsolicited switches.
            self.b.tick(t0 + 2300);
            frame
        });
        assert!(
            calls.is_empty(),
            "unsolicited stock switch repeated during Home reentry: {calls:?}"
        );
        *site = 1 - *site;
        let _ = self.flush_if_dirty(site);
        frame
    }
}

fn unavailable_and_feedback(image: &[u8], state: u32) -> usize {
    SourceFixture::new(image, state).run_scoped(|f| {
        f.reset_stock();
        let (_boot_home, boot_calls) = f.intercept(None, || {
            f.b.start();
            f.b.present(0, true)
        });
        assert!(boot_calls.is_empty(), "boot/start triggered stock switch: {boot_calls:?}");
        assert_eq!(f.b.s(PAGE), 0);
        let mut site = 1usize;
        let mut ms = 3300u32;

        // 0. Explicit uninitialized/zero stock RAM negative test:
        //    even if carplay_active==1, uninitialized disp_sel/front_source==0 must fail closed
        //    for both projection feedback and taps with 0 stock switch calls.
        f.set_carplay(true, false);
        let (_, calls) = f.intercept(None, || f.b.tick(ms));
        assert!(calls.is_empty(), "uninitialized poll triggered switch: {calls:?}");
        assert_eq!(
            f.b.s(DIRTY),
            0,
            "uninitialized disp_sel/front_source==0 falsely reported CarPlay feedback"
        );
        ms += 300;
        for tile in [TILE_CARPLAY, TILE_RADIO] {
            let calls = f.tap_raw(&mut ms, tile, None);
            assert!(calls.is_empty(), "uninitialized zero stock RAM dispatched: {calls:?}");
            f.return_to_home_rail(&mut ms, &mut site);
        }
        f.set_carplay(false, false);

        // Capture clean disconnected Home baseline after Step 0's active_source selection.
        let (home_idle, calls) = f.intercept(None, || f.b.present(site, true));
        assert!(calls.is_empty());
        site = 1 - site;

        // 1. Read-only projection availability feedback on Home (poll/query only — 0 switches).
        //    Requires initialized status-manager display bank (front_source = 1, Source OFF).
        f.set_stock_av(1, AVAIL_ALL, 2);
        f.set_carplay(true, false);
        ms += 300;
        let (_, calls) = f.intercept(None, || f.b.tick(ms));
        assert!(calls.is_empty(), "CarPlay projection poll triggered switch: {calls:?}");
        assert_eq!(f.b.s(PAGE), 0);
        let home_cp = f
            .flush_if_dirty(&mut site)
            .expect("CarPlay availability feedback did not repaint Home");
        assert!(home_cp != home_idle, "Home pixels unchanged after CarPlay connected feedback");
        ms += 300;

        f.set_carplay(false, false);
        f.set_android_auto(true, false, false); // USB connected but disallowed
        let (_, calls) = f.intercept(None, || f.b.tick(ms));
        assert!(calls.is_empty(), "blocked AA poll triggered switch: {calls:?}");
        let home_aa_blocked = f
            .flush_if_dirty(&mut site)
            .expect("blocked AA availability feedback did not repaint Home");
        assert!(home_aa_blocked != home_idle && home_aa_blocked != home_cp);
        ms += 300;

        // Ambiguous dual CarPlay + Android Auto fails closed to disconnected feedback
        // AND blocks taps on CarPlay / Android Auto / AV sources with 0 switches.
        f.set_carplay(true, false);
        let (_, calls) = f.intercept(None, || f.b.tick(ms));
        assert!(calls.is_empty(), "dual projection poll triggered switch: {calls:?}");
        let home_dual = f
            .flush_if_dirty(&mut site)
            .expect("ambiguous dual projection did not repaint Home back to idle");
        assert!(home_dual == home_idle, "ambiguous dual projection did not fail closed");
        ms += 300;
        for tile in [TILE_CARPLAY, TILE_ANDROID_AUTO, TILE_RADIO] {
            let calls = f.tap_raw(&mut ms, tile, None);
            assert!(calls.is_empty(), "ambiguous dual projection dispatched: {calls:?}");
            f.return_to_home_rail(&mut ms, &mut site);
        }

        // Contradictory ext_mode (ext_mode=3 CarPlay while carplay_active=0) fails closed.
        f.set_carplay(false, false);
        f.set_android_auto(false, true, false);
        f.set_ext_mode(3);
        let calls = f.tap_raw(&mut ms, TILE_RADIO, None);
        assert!(calls.is_empty(), "contradictory ext_mode dispatched: {calls:?}");
        f.return_to_home_rail(&mut ms, &mut site);
        f.set_ext_mode(0);

        // 2. Explicit 6 Home source taps under unavailable / blocked stock states.
        f.reset_stock();
        f.set_stock_av(1, AVAIL_ALL, 2);
        let (_, calls) = f.intercept(None, || f.b.tick(ms));
        assert!(calls.is_empty());
        let _ = f.flush_if_dirty(&mut site);
        ms += 300;

        // (1) CarPlay disconnected
        let calls = f.tap_raw(&mut ms, TILE_CARPLAY, None);
        assert!(calls.is_empty(), "disconnected CarPlay tap dispatched: {calls:?}");
        assert_eq!(f.b.s(DISABLED), 0);
        assert_ne!(f.b.s(FOCUS), 0);
        assert_eq!(f.b.s(PAGE), 5);
        let cp_unavail = f.flush_if_dirty(&mut site).expect("CarPlay unavailable page not painted");
        assert!(cp_unavail != home_idle);
        f.return_to_home_rail(&mut ms, &mut site);

        // (2) Android Auto disconnected
        let calls = f.tap_raw(&mut ms, TILE_ANDROID_AUTO, None);
        assert!(calls.is_empty(), "disconnected AA tap dispatched: {calls:?}");
        assert_eq!(f.b.s(PAGE), 6);
        let aa_unavail = f.flush_if_dirty(&mut site).expect("AA unavailable page not painted");
        assert!(aa_unavail != home_idle);
        f.return_to_home_rail(&mut ms, &mut site);

        // (2b) Android Auto USB-connected but disallowed (distinct availability feedback)
        f.set_android_auto(true, false, false);
        let calls = f.tap_raw(&mut ms, TILE_ANDROID_AUTO, None);
        assert!(calls.is_empty(), "disallowed AA tap dispatched: {calls:?}");
        assert_eq!(f.b.s(PAGE), 6);
        let aa_blocked = f.flush_if_dirty(&mut site).expect("AA blocked page not painted");
        assert!(aa_blocked != home_idle && aa_blocked != aa_unavail);
        f.return_to_home_rail(&mut ms, &mut site);
        f.set_android_auto(false, true, false);
        let (_, calls) = f.intercept(None, || f.b.tick(ms + 300));
        assert!(calls.is_empty());
        let _ = f.flush_if_dirty(&mut site);
        ms += 400;

        // (3) Bluetooth with bt_audio_setting != 2
        f.set_stock_av(1, AVAIL_ALL, 1);
        let calls = f.tap_raw(&mut ms, TILE_BLUETOOTH, None);
        assert!(calls.is_empty(), "disabled BT setting tap dispatched: {calls:?}");
        assert_eq!(f.b.s(PAGE), 7);
        let bt_unavail = f.flush_if_dirty(&mut site).expect("BT unavailable page not painted");
        assert!(bt_unavail != home_idle);
        f.return_to_home_rail(&mut ms, &mut site);

        // (4) Radio with availability bit cleared
        f.set_stock_av(1, [0, AVAIL_USB | AVAIL_AUX, AVAIL_BT, 0], 2);
        let calls = f.tap_raw(&mut ms, TILE_RADIO, None);
        assert!(calls.is_empty(), "unavailable Radio tap dispatched: {calls:?}");
        assert_eq!(f.b.s(PAGE), 7);
        let radio_unavail = f.flush_if_dirty(&mut site).expect("Radio unavailable page not painted");
        assert!(radio_unavail != home_idle);
        f.return_to_home_rail(&mut ms, &mut site);

        // (5) USB occupied by wired Android Auto
        f.set_stock_av(1, AVAIL_ALL, 2);
        f.set_android_auto(true, true, false);
        f.set_usb_aap_occupied(true);
        let calls = f.tap_raw(&mut ms, TILE_USB, None);
        assert!(calls.is_empty(), "USB tap while occupied by AA dispatched: {calls:?}");
        assert_eq!(f.b.s(PAGE), 7);
        let usb_unavail = f.flush_if_dirty(&mut site).expect("USB unavailable page not painted");
        assert!(usb_unavail != home_idle);
        f.return_to_home_rail(&mut ms, &mut site);
        f.set_usb_aap_occupied(false);
        f.set_android_auto(false, true, false);
        let (_, calls) = f.intercept(None, || f.b.tick(ms + 300));
        assert!(calls.is_empty());
        let _ = f.flush_if_dirty(&mut site);
        ms += 400;

        // (6) AUX bit clear while composite AV bit (1<<5) is set (no AUX/AV conflation)
        f.set_stock_av(1, [AVAIL_RADIO, AVAIL_USB | AVAIL_AV_ONLY, AVAIL_BT, 0], 2);
        let calls = f.tap_raw(&mut ms, TILE_AUX, None);
        assert!(calls.is_empty(), "AUX tap with only AV bit set dispatched: {calls:?}");
        assert_eq!(f.b.s(PAGE), 7);
        let aux_unavail = f.flush_if_dirty(&mut site).expect("AUX unavailable page not painted");
        assert!(aux_unavail != home_idle);
        f.return_to_home_rail(&mut ms, &mut site);

        // 3. Ambiguous/uninitialized stock cfg & disp selector fail closed with 0 switches.
        f.b.d.put(STSMNG_CFG_PTR, 0);
        let calls = f.tap_raw(&mut ms, TILE_RADIO, None);
        assert!(calls.is_empty(), "null stsmng_cfg tap dispatched: {calls:?}");
        f.return_to_home_rail(&mut ms, &mut site);

        f.set_stock_av(1, AVAIL_ALL, 2);
        f.b.d.write(STSMNG_DISP_SEL, &[0]); // stock_source_masks returns 0 != 2
        let calls = f.tap_raw(&mut ms, TILE_BLUETOOTH, None);
        assert!(calls.is_empty(), "uninitialized stsmng_disp tap dispatched: {calls:?}");
        f.return_to_home_rail(&mut ms, &mut site);

        // 4. Arrange/Edit mode taps swap tiles without dispatching stock source switches.
        f.set_stock_av(1, AVAIL_ALL, 2);
        f.set_carplay(true, false);
        let (_, calls) = f.intercept(None, || f.b.tick(ms + 300));
        assert!(calls.is_empty());
        let _ = f.flush_if_dirty(&mut site);
        ms += 400;
        for pos in [HOME_EDIT, TILE_CARPLAY, TILE_RADIO, TILE_CARPLAY, TILE_RADIO, HOME_EDIT] {
            let calls = f.tap_raw(&mut ms, pos, None);
            assert!(calls.is_empty(), "Home arrange mode triggered stock switch: {calls:?}");
            let _ = f.flush_if_dirty(&mut site);
        }

        // 5. Query-only playback feedback and resume QUERY produce ZERO stock switches.
        f.set_carplay(false, false);
        f.set_stock_av(1, [0, AVAIL_USB | AVAIL_AUX, AVAIL_BT, 0], 2);
        let calls = f.tap_raw(&mut ms, TILE_RADIO, None);
        assert!(calls.is_empty());
        assert_eq!(f.b.s(PAGE), 7);
        let radio_unavail2 = f.flush_if_dirty(&mut site).expect("missing unavailable radio frame");
        // Now Radio becomes eligible and actively playing FM2 93.50 MHz "RED FM" in stock RAM.
        f.set_stock_av(2, AVAIL_ALL, 2);
        f.set_radio_playing(2, [0x0f, 0x0f, 9, 3, 5, 0], 4, b"RED FM  ");
        ms += 300;
        let (_, calls) = f.intercept(None, || f.b.tick(ms));
        assert!(calls.is_empty(), "read-only playback poll triggered stock switch: {calls:?}");
        let radio_live = f
            .flush_if_dirty(&mut site)
            .expect("live read-only Radio playback feedback did not repaint Player");
        assert!(
            radio_live != radio_unavail2,
            "live Radio playback pixels matched unavailable screen"
        );

        // Suspend and resume with active_source == Radio (triggers MATERIAL_QUERY on resume only).
        let (_, calls) = f.intercept(None, || {
            f.b.d.put(TOP, 17);
            f.b.tick(ms + 50);
            assert_eq!(f.b.s(FOCUS), 0);
            f.b.d.put(TOP, 43);
            f.b.tick(ms + 100);
            f.b.tick(ms + 2100);
            assert_ne!(f.b.s(FOCUS), 0);
            f.b.present(site, true);
            f.b.tick(ms + 2400);
        });
        assert!(calls.is_empty(), "QUERY-only resume dispatched stock switch: {calls:?}");

        f.b.check_uninitialized_bindings_untouched();
        f.b.check_stack()
    })
}

fn valid_handoffs_and_reentry(image: &[u8], state: u32) -> usize {
    SourceFixture::new(image, state).run_scoped(|f| {
        f.reset_stock();
        let (_, boot_calls) = f.intercept(None, || {
            f.b.start();
            f.b.present(0, true)
        });
        assert!(boot_calls.is_empty());
        let mut site = 1usize;
        let mut ms = 3300u32;

        // 1. USB-connected CarPlay -> stock_win_open(20, 110, 0, 0), synchronous handoff.
        f.set_stock_av(1, AVAIL_ALL, 2);
        f.set_carplay(true, false);
        let calls = f.tap_raw(&mut ms, TILE_CARPLAY, Some(20));
        assert_eq!(calls, vec![Handoff::WinOpen(20, 110, 0, 0)]);
        assert_eq!(f.b.s(FOCUS), 0, "synchronous CarPlay handoff did not release focus");
        assert_eq!(f.b.s(VISIBLE), 0);
        assert_eq!(f.b.s(DISABLED), 0);
        let (_, idle_calls) = f.intercept(None, || {
            f.b.present(site, false);
            f.b.tick(ms);
        });
        assert!(idle_calls.is_empty());
        site = 1 - site;
        ms += 100;
        f.reenter_home_after_release(&mut ms, &mut site);

        // 2. USB-connected Android Auto -> stock_aap_show(0), synchronous handoff.
        f.set_carplay(false, false);
        f.set_android_auto(true, true, false);
        let calls = f.tap_raw(&mut ms, TILE_ANDROID_AUTO, Some(0));
        assert_eq!(calls, vec![Handoff::AapShow(0)]);
        assert_eq!(f.b.s(FOCUS), 0);
        assert_eq!(f.b.s(VISIBLE), 0);
        f.reenter_home_after_release(&mut ms, &mut site);
        f.set_android_auto(false, true, false);
        let (_, calls) = f.intercept(None, || f.b.tick(ms + 300));
        assert!(calls.is_empty());
        let _ = f.flush_if_dirty(&mut site);
        ms += 400;

        // 3. Bluetooth -> stock_select_source(15, 0), synchronous handoff.
        f.set_stock_av(1, AVAIL_ALL, 2);
        let calls = f.tap_raw(&mut ms, TILE_BLUETOOTH, Some(6));
        assert_eq!(calls, vec![Handoff::SelectSource(15, 0)]);
        assert_eq!(f.b.s(FOCUS), 0);
        f.reenter_home_after_release(&mut ms, &mut site);

        // 4. Radio with active CarPlay + Navi overlays -> delegates ONLY to
        //    stock_select_source(5, 0) with ZERO unsolicited overlay closes, exercising
        //    asynchronous handoff (TOP stays 43 until next drain).
        f.set_stock_av(1, AVAIL_ALL, 2);
        f.set_carplay(true, false);
        f.set_ext_mode(3); // AVH_EXT_CARPLAY (consistent with carplay_active == 1)
        f.set_underlay_windows(7, &[20, 5]);
        let calls = f.tap_raw(&mut ms, TILE_RADIO, None);
        assert_eq!(calls, vec![Handoff::SelectSource(5, 0)]);
        assert_eq!(f.b.s(VISIBLE), 0, "async handoff left Material visible");
        assert_eq!(f.b.s(LOST), 1, "async handoff did not mark LOST for release");
        let (_, pcalls) = f.intercept(None, || f.b.present(site, false));
        assert!(pcalls.is_empty());
        site = 1 - site;
        f.b.d.put(TOP, 81);
        let (_, rcalls) = f.intercept(None, || f.b.tick(ms));
        assert!(rcalls.is_empty(), "deferred release after async handoff re-dispatched");
        assert_eq!(f.b.s(FOCUS), 0);
        assert_eq!(f.b.s(LOST), 0);
        ms += 100;
        f.set_carplay(false, false);
        f.set_ext_mode(0);
        f.set_underlay_windows(7, &[]);
        f.reenter_home_after_release(&mut ms, &mut site);

        // 4b. Retap Radio while Radio is already front source with window 81 open underneath
        //     Home and NO projection/navigation overlay -> dismiss Home directly (43), no select_source.
        f.set_stock_av(2, AVAIL_ALL, 2);
        f.set_underlay_windows(2, &[81]);
        let calls = f.tap_raw(&mut ms, TILE_RADIO, Some(81));
        assert_eq!(calls, vec![Handoff::WinClose(43, 0)]);
        assert_eq!(f.b.s(FOCUS), 0);
        f.reenter_home_after_release(&mut ms, &mut site);

        // 4c. Retap Radio while already front source with window 81 open AND a CarPlay overlay
        //     present -> delegates to stock_select_source(5, 0) with zero overlay closes.
        f.set_underlay_windows(7, &[20]);
        let calls = f.tap_raw(&mut ms, TILE_RADIO, Some(81));
        assert_eq!(calls, vec![Handoff::SelectSource(5, 0)]);
        assert_eq!(f.b.s(FOCUS), 0);
        f.set_underlay_windows(2, &[]);
        f.set_underlay_windows(7, &[]);
        f.reenter_home_after_release(&mut ms, &mut site);

        // 5. USB -> stock_select_source(11, 0), synchronous handoff.
        f.set_stock_av(1, AVAIL_ALL, 2);
        f.set_usb_aap_occupied(false);
        let calls = f.tap_raw(&mut ms, TILE_USB, Some(91));
        assert_eq!(calls, vec![Handoff::SelectSource(11, 0)]);
        assert_eq!(f.b.s(FOCUS), 0);
        f.reenter_home_after_release(&mut ms, &mut site);

        // 6. AUX -> stock_select_source(10, 0), synchronous handoff, then retap same source after reentry.
        f.set_stock_av(1, AVAIL_ALL, 2);
        let calls = f.tap_raw(&mut ms, TILE_AUX, Some(3));
        assert_eq!(calls, vec![Handoff::SelectSource(10, 0)]);
        assert_eq!(f.b.s(FOCUS), 0);
        f.reenter_home_after_release(&mut ms, &mut site);

        let retap_calls = f.tap_raw(&mut ms, TILE_AUX, Some(3));
        assert_eq!(retap_calls, vec![Handoff::SelectSource(10, 0)]);
        assert_eq!(f.b.s(FOCUS), 0);
        f.reenter_home_after_release(&mut ms, &mut site);

        f.b.check_uninitialized_bindings_untouched();
        f.b.check_stack()
    })
}

fn lockouts_cancel_and_lease(image: &[u8], state: u32) -> usize {
    SourceFixture::new(image, state).run_scoped(|f| {
        f.reset_stock();
        f.set_stock_av(1, AVAIL_ALL, 2);
        f.set_carplay(true, false);
        let (_, boot_calls) = f.intercept(None, || {
            f.b.start();
            f.b.present(0, true)
        });
        assert!(boot_calls.is_empty());
        let mut site = 1usize;
        let mut ms = 3300u32;

        // 1. TEL call interrupt (front_source == 7) blocks CarPlay, Android Auto, and AV sources.
        f.set_stock_av(7, AVAIL_ALL, 2);
        for tile in [TILE_CARPLAY, TILE_RADIO] {
            let calls = f.tap_raw(&mut ms, tile, None);
            assert!(
                calls.is_empty(),
                "TEL call interrupt failed to block source switch: {calls:?}"
            );
            f.return_to_home_rail(&mut ms, &mut site);
        }
        f.set_carplay(false, false);
        f.set_android_auto(true, true, false);
        let calls = f.tap_raw(&mut ms, TILE_ANDROID_AUTO, None);
        assert!(calls.is_empty(), "TEL call interrupt failed to block Android Auto: {calls:?}");
        f.return_to_home_rail(&mut ms, &mut site);
        f.set_android_auto(false, true, false);
        f.set_stock_av(1, AVAIL_ALL, 2);

        // 2. CarPlay speech/call interrupt blocks CarPlay and AV switches.
        f.set_carplay(true, true);
        for tile in [TILE_CARPLAY, TILE_RADIO, TILE_BLUETOOTH] {
            let calls = f.tap_raw(&mut ms, tile, None);
            assert!(calls.is_empty(), "CarPlay interrupt failed to block switch: {calls:?}");
            f.return_to_home_rail(&mut ms, &mut site);
        }
        f.set_carplay(true, false);

        // 3. Android Auto voice/call interrupt blocks AV switches.
        f.set_android_auto(false, true, true);
        for tile in [TILE_USB, TILE_AUX] {
            let calls = f.tap_raw(&mut ms, tile, None);
            assert!(calls.is_empty(), "AA interrupt failed to block AV switch: {calls:?}");
            f.return_to_home_rail(&mut ms, &mut site);
        }
        f.set_android_auto(false, true, false);

        // 4. iDataLink transition lock (window 103 + state 3) and priority window
        //    (AVH_WIN_PROHIBITION = 74) block CarPlay and AV switches.
        f.set_idl_lock(true);
        for tile in [TILE_CARPLAY, TILE_RADIO] {
            let calls = f.tap_raw(&mut ms, tile, None);
            assert!(calls.is_empty(), "iDataLink lock failed to block switch: {calls:?}");
            f.return_to_home_rail(&mut ms, &mut site);
        }
        f.set_idl_lock(false);

        f.set_underlay_windows(1, &[74]); // AVH_WIN_PROHIBITION
        for tile in [TILE_CARPLAY, TILE_RADIO] {
            let calls = f.tap_raw(&mut ms, tile, None);
            assert!(calls.is_empty(), "priority prohibition window failed to block switch: {calls:?}");
            f.return_to_home_rail(&mut ms, &mut site);
        }
        f.set_underlay_windows(1, &[]);

        // 5. Camera / popup / redraw-inhibit / mid-tap preemption produce 0 switches and clean release.
        let (_, calls) = f.intercept(None, || {
            f.b.dispatch_swallowed(ms, 0, TILE_RADIO.0, TILE_RADIO.1);
            f.b.dispatch_swallowed(ms + 40, 1, TILE_RADIO.0, TILE_RADIO.1);
            f.b.d.put(TOP, 17); // camera arrives before drain
            f.b.tick(ms + 50);
        });
        assert!(calls.is_empty(), "queued Radio tap dispatched after camera takeover: {calls:?}");
        assert_eq!(f.b.s(FOCUS), 0);
        ms += 100;
        f.reenter_home_after_release(&mut ms, &mut site);

        let (_, calls) = f.intercept(None, || {
            f.b.dispatch_swallowed(ms, 0, TILE_CARPLAY.0, TILE_CARPLAY.1);
            f.b.dispatch_swallowed(ms + 40, 1, TILE_CARPLAY.0, TILE_CARPLAY.1);
            f.b.d.put(WM_DEPTH, 2);
            f.b.d.put(WM_STACK_BASE + 4, ROOT + 0x100); // popup stacked above Home
            f.b.tick(ms + 50);
        });
        assert!(calls.is_empty(), "queued CarPlay tap dispatched under popup stack: {calls:?}");
        assert_eq!(f.b.s(FOCUS), 0);
        f.b.d.put(WM_DEPTH, 1);
        f.b.d.put(WM_STACK_BASE + 4, 0);
        ms += 100;
        f.reenter_home_after_release(&mut ms, &mut site);

        let (_, calls) = f.intercept(None, || {
            f.b.dispatch_swallowed(ms, 0, TILE_USB.0, TILE_USB.1);
            f.b.dispatch_swallowed(ms + 40, 1, TILE_USB.0, TILE_USB.1);
            f.b.d.put(REDRAW_INHIBIT, 1);
            f.b.tick(ms + 50);
        });
        assert!(calls.is_empty(), "queued USB tap dispatched under redraw inhibit: {calls:?}");
        assert_eq!(f.b.s(FOCUS), 0);
        f.b.d.put(REDRAW_INHIBIT, 0);
        ms += 100;
        f.reenter_home_after_release(&mut ms, &mut site);

        // Popup arriving between DOWN and UP suppresses continuation UP with 0 switches.
        let (_, calls) = f.intercept(None, || {
            f.b.touch(ms, 0, TILE_RADIO.0, TILE_RADIO.1);
            assert_eq!(f.b.s(CLAIMED), 1);
            f.b.d.put(TOP, 50);
            f.b.tick(ms + 30);
            assert_eq!(f.b.s(FOCUS), 0);
            f.b.dispatch_swallowed(ms + 60, 1, TILE_RADIO.0, TILE_RADIO.1);
            assert_eq!(f.b.s(CLAIMED), 0);
            f.b.tick(ms + 70);
        });
        assert!(calls.is_empty(), "interrupted tap UP dispatched source switch: {calls:?}");
        ms += 100;
        f.reenter_home_after_release(&mut ms, &mut site);

        // 6. Gesture cancel (out-of-bounds MOVE, stale >3000ms press), wrong format, and explicit LOST.
        let (_, calls) = f.intercept(None, || {
            f.b.touch(ms, 0, TILE_RADIO.0, TILE_RADIO.1);
            assert_eq!(f.b.s(PRESSED), 1);
            f.b.dispatch_raw_swallowed(ms + 20, 2, 840, TILE_RADIO.1);
            f.b.tick(ms + 20);
            assert_eq!(f.b.s(PRESSED), 0);
            f.b.touch(ms + 50, 1, TILE_RADIO.0, TILE_RADIO.1);
        });
        assert!(calls.is_empty(), "OOB-cancelled tap dispatched source switch: {calls:?}");
        ms += 100;
        let _ = f.flush_if_dirty(&mut site);

        let (_, calls) = f.intercept(None, || {
            f.b.touch(ms, 0, TILE_AUX.0, TILE_AUX.1);
            assert_eq!(f.b.s(PRESSED), 1);
            f.b.tick(ms + 3001);
            assert_eq!(f.b.s(PRESSED), 0);
            f.b.touch(ms + 3040, 1, TILE_AUX.0, TILE_AUX.1);
        });
        assert!(calls.is_empty(), "timed-out tap dispatched source switch: {calls:?}");
        ms += 3100;
        let _ = f.flush_if_dirty(&mut site);

        let slot = f.b.d.get(BACK_SLOT);
        let desc = DESC_BASE + slot * 8;
        let orig_fmt = f.b.d.get(desc + 4);
        let (_, calls) = f.intercept(None, || {
            f.b.dispatch_swallowed(ms, 0, TILE_RADIO.0, TILE_RADIO.1);
            f.b.dispatch_swallowed(ms + 40, 1, TILE_RADIO.0, TILE_RADIO.1);
            f.b.d.put(desc + 4, (7 << 16) | 840); // RGB565 service format
            f.b.tick(ms + 50);
        });
        assert!(calls.is_empty(), "format-7 loss still dispatched source switch: {calls:?}");
        assert_eq!(f.b.s(FOCUS), 0);
        f.b.d.put(desc + 4, orig_fmt);
        ms += 100;
        f.reenter_home_after_release(&mut ms, &mut site);

        let (_, calls) = f.intercept(None, || {
            f.b.dispatch_swallowed(ms, 0, TILE_RADIO.0, TILE_RADIO.1);
            f.b.dispatch_swallowed(ms + 40, 1, TILE_RADIO.0, TILE_RADIO.1);
            f.b.set_s(LOST, 1);
            f.b.tick(ms + 50);
        });
        assert!(calls.is_empty(), "explicit LOST state still dispatched source switch: {calls:?}");
        assert_eq!(f.b.s(FOCUS), 0);
        ms += 100;
        f.reenter_home_after_release(&mut ms, &mut site);

        // 7. No dispatch while holding controller busy lease; clean dispatch after release.
        let (_, held_calls) = f.intercept(Some(81), || {
            f.b.set_s(BUSY, 1);
            f.b.dispatch_swallowed(ms, 0, TILE_RADIO.0, TILE_RADIO.1);
            f.b.dispatch_swallowed(ms + 40, 1, TILE_RADIO.0, TILE_RADIO.1);
            f.b.tick(ms + 50);
        });
        assert!(
            held_calls.is_empty(),
            "stock handoff ran while state.busy lease was held: {held_calls:?}"
        );
        assert_eq!(f.b.s(BUSY), 1);

        let (_, post_calls) = f.intercept(Some(81), || {
            f.b.set_s(BUSY, 0);
            f.b.tick(ms + 80);
        });
        assert_eq!(post_calls, vec![Handoff::SelectSource(5, 0)]);
        assert_eq!(f.b.s(BUSY), 0);
        assert_eq!(f.b.s(FOCUS), 0);
        ms += 120;
        f.reenter_home_after_release(&mut ms, &mut site);

        f.b.check_uninitialized_bindings_untouched();
        f.b.check_stack()
    })
}

pub(super) fn sources(image: &[u8], state: u32) -> String {
    let s1 = unavailable_and_feedback(image, state);
    let s2 = valid_handoffs_and_reentry(image, state);
    let s3 = lockouts_cancel_and_lease(image, state);
    let _max_stack = s1.max(s2).max(s3);
    "6 Home source taps (CarPlay, Android Auto, Bluetooth, Radio, USB, AUX) valid/unavailable handoffs, availability feedback, query-only/lockout/cancel/lease guards, and reentry/retap passed (synthetic CPU-only fixture; not a physical phone or in-car test).".into()
}
