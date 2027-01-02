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
    Board, BACK_SLOT, BUSY, CLAIMED, DESC_BASE, DIRTY, DISABLED, FLOOR, FOCUS, LOST, PAGE, PRESSED,
    R0, REDRAW_INHIBIT, ROOT, SP, STACK_TOP, SURFACE, TOP, UI_TCB, VISIBLE, WINDOW, WM_DEPTH,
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

const PLAYER_PIONEER: (u32, u32) = (543, 42);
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

    fn set_bt_phones(&self) {
        let d = &self.b.d;
        d.write(STSMNG_COMMON + 0x486, &[1]);
        d.write(STSMNG_COMMON + 0x175, &[1]);
        d.write(STSMNG_COMMON + 0x4b5, &[2]);
        let list = STSMNG_DISP + 0x1ca1c;
        d.write(list, &[2, 0]);
        for (off, id) in [(0x80, b"020000000002"), (0x100, b"020000000003")] {
            d.write(list + off + 0x0d, id);
            d.write(list + off + 0x2d, b"Phone\0");
            d.write(list + off + 6, &[0xc0]);
        }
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

    fn assert_player(&self, focus: u32) {
        assert_ne!(focus, 0);
        assert_eq!(self.b.s(FOCUS), focus);
        assert_eq!((self.b.s(VISIBLE), self.b.s(PAGE)), (1, 7));
        assert_eq!((self.b.s(DISABLED), self.b.s(LOST)), (0, 0));
        assert_eq!(self.b.d.get(TOP), 43);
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

    // Telemetry may paint first, deferring a due source poll by one drain.
    fn poll_frame(&self, ms: u32, site: &mut usize) -> Vec<u8> {
        self.b.tick(ms);
        let first = self.flush_if_dirty(site);
        self.b.tick(ms + 17);
        self.flush_if_dirty(site)
            .or(first)
            .expect("missing feedback frame")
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

    /// Pioneer opens its own source screen once a switch completes. Material
    /// must come back from it, but never from a screen that has priority.
    fn stock_screen_returns_home(&self, ms: &mut u32, site: &mut usize) {
        let d = &self.b.d;
        let home = [Handoff::WinOpen(43, 110, 0, 0)];
        let tick = |ms: &mut u32, step: u32, answer: Option<u32>| {
            *ms += step;
            self.intercept(answer, || self.b.tick(*ms)).1
        };
        // Resume on the page that was open, without the Pioneer Home pause.
        let resume = |ms: &mut u32, site: &mut usize, page: u32| {
            assert!(tick(ms, 17, None).is_empty());
            assert!(tick(ms, 50, None).is_empty());
            assert_ne!(self.b.s(FOCUS), 0, "Material did not come back");
            let (_, calls) = self.intercept(None, || self.b.present(*site, true));
            assert!(calls.is_empty());
            *site = 1 - *site;
            // The first receiver report confirms the source and its player.
            for _ in 0..3 {
                assert!(tick(ms, 100, None).is_empty());
                self.flush_if_dirty(site);
            }
            assert_eq!((self.b.s(PAGE), self.b.s(DISABLED)), (page, 0));
        };
        // The car: tapping Bluetooth put window 6 over Home a moment later.
        for (tile, req, front, win) in [
            (TILE_BLUETOOTH, 15, 22, 6),
            (TILE_RADIO, 5, 2, 81),
            (TILE_USB, 11, 16, 91),
            (TILE_USB, 11, 16, 92),
            (TILE_AUX, 10, 14, 3),
        ] {
            self.set_stock_av(1, AVAIL_ALL, 2);
            *ms += 400;
            assert_eq!(self.tap_raw(ms, tile, None), [Handoff::SelectSource(req, 0)]);
            self.flush_if_dirty(site);
            self.set_stock_av(front, AVAIL_ALL, 2);
            d.put(TOP, win);
            assert_eq!(tick(ms, 17, Some(43)), home, "window {win}");
            assert_eq!(d.get(TOP), 43);
            resume(ms, site, 7);
            self.return_to_home_rail(ms, site);
        }

        // Nothing was chosen in Material: audio screens still return, video stays.
        for (win, returns) in [(33, true), (6, true), (81, true), (91, true), (92, false), (3, false)] {
            d.put(TOP, win);
            *ms += 11000;
            let calls = tick(ms, 17, returns.then_some(43));
            if returns {
                assert_eq!(calls, home, "window {win}");
                resume(ms, site, 0);
            } else {
                assert!(calls.is_empty(), "took the display from window {win}");
                assert!(tick(ms, 5000, None).is_empty());
                self.reenter_home_after_release(ms, site, 250);
            }
        }

        // A request that stock ignores is repeated a few times, then dropped.
        d.put(TOP, 6);
        assert_eq!(tick(ms, 17, None), home);
        assert!(tick(ms, 499, None).is_empty());
        for _ in 0..3 {
            assert_eq!(tick(ms, 501, None), home);
        }
        for _ in 0..4 {
            assert!(tick(ms, 1000, None).is_empty(), "kept fighting for Home");
        }
        d.put(TOP, 43);
        resume(ms, site, 0);

        // Camera, calls, speech, projection, alerts and held redraws keep the
        // display. Home is requested only after they clear.
        for guard in 0..7 {
            let set = |on: bool| match guard {
                0 => d.write(0xa040_3ade, &[u8::from(on)]),
                1 => self.set_underlay_windows(1, if on { &[17] } else { &[] }),
                2 => self.set_underlay_windows(1, if on { &[72] } else { &[] }),
                3 => d.write(STSMNG_DISP, &[if on { 7 } else { 2 }]),
                4 => self.set_carplay(false, on),
                5 => self.set_ext_mode(if on { 3 } else { 0 }),
                _ => d.put(REDRAW_INHIBIT, u32::from(on)),
            };
            set(true);
            d.put(TOP, 6);
            for _ in 0..3 {
                assert!(tick(ms, 600, None).is_empty(), "guard {guard} lost the display");
            }
            set(false);
            assert_eq!(tick(ms, 17, Some(43)), home, "guard {guard}");
            resume(ms, site, 0);
        }
        for win in [16, 17, 20, 28, 32, 44, 45, 72, 74] {
            d.put(TOP, win);
            assert!(tick(ms, 600, None).is_empty(), "closed window {win}");
            assert!(tick(ms, 600, None).is_empty());
            self.reenter_home_after_release(ms, site, 250);
        }

        // Pioneer mode stays with Pioneer on every screen until long HOME.
        assert!(self.tap_raw(ms, (545, 42), None).is_empty());
        assert_eq!(self.b.s(FOCUS), 0);
        for win in [6, 81, 33, 91, 43] {
            d.put(TOP, win);
            for _ in 0..4 {
                assert!(tick(ms, 1000, None).is_empty(), "left Pioneer mode on window {win}");
                assert_eq!(self.b.s(FOCUS), 0);
            }
        }
        *ms += 17;
        self.b.dispatch_raw_swallowed(*ms, 5, 14, 1000);
        resume(ms, site, 0);
    }

    /// Selecting composite AV stays in Material. Only its own button leaves
    /// for Pioneer's picture, and nothing pulls the display back.
    fn composite_av(&self, ms: &mut u32, site: &mut usize) {
        const AV_CHIP: (u32, u32) = (144, 42);
        const AV_VIDEO: (u32, u32) = (394, 42);
        let d = &self.b.d;
        let av = |front| {
            self.set_stock_av(front, [AVAIL_RADIO, AVAIL_USB | AVAIL_AV_ONLY, AVAIL_BT, 0], 2);
            d.write(STSMNG_CFG_BUF + 16, &[1, 16, 23, 14, 13, 0, 0xff]);
        };
        let settle = |ms: &mut u32, site: &mut usize| {
            for _ in 0..8 {
                *ms += 100;
                let (_, calls) = self.intercept(None, || self.b.tick(*ms));
                assert!(calls.is_empty(), "{calls:?}");
                self.flush_if_dirty(site);
            }
            assert_ne!(self.b.s(FOCUS), 0);
            assert_eq!(self.b.s(PAGE), 0);
        };
        av(1);
        settle(ms, site);
        assert_eq!(self.tap_raw(ms, AV_CHIP, None), [Handoff::SelectSource(9, 0)]);
        self.flush_if_dirty(site);
        // Pioneer completes the switch and covers Home with window 3.
        av(13);
        d.put(TOP, 3);
        *ms += 17;
        let (_, calls) = self.intercept(Some(43), || self.b.tick(*ms));
        assert_eq!(calls, [Handoff::WinOpen(43, 110, 0, 0)]);
        *ms += 17;
        self.b.tick(*ms);
        *ms += 50;
        self.b.tick(*ms);
        assert_ne!(self.b.s(FOCUS), 0, "Material did not come back from AV");
        let (_, calls) = self.intercept(None, || self.b.present(*site, true));
        assert!(calls.is_empty());
        *site = 1 - *site;
        settle(ms, site);
        assert_eq!(self.tap_raw(ms, AV_VIDEO, Some(3)), [Handoff::SelectSource(9, 0)]);
        assert_eq!(self.b.s(FOCUS), 0);
        for _ in 0..4 {
            *ms += 1000;
            let (_, calls) = self.intercept(None, || self.b.tick(*ms));
            assert!(calls.is_empty(), "took the picture away: {calls:?}");
        }
        av(1);
        self.reenter_home_after_release(ms, site, 250);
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

    fn reenter_home_after_release(&self, ms: &mut u32, site: &mut usize, grace: u32) -> Vec<u8> {
        assert_eq!(self.b.s(FOCUS), 0, "expected focus released before Home reentry");
        assert_eq!(self.b.s(VISIBLE), 0);
        assert_eq!(self.b.s(SURFACE), 0);
        self.b.d.put(TOP, 43);
        let t0 = *ms;
        *ms += grace + 400;
        let (frame, calls) = self.intercept(None, || {
            self.b.tick(t0);
            self.b.tick(t0 + grace - 1);
            assert_eq!(self.b.s(FOCUS), 0, "Home reopened before {grace} ms");
            assert_eq!(self.b.s(VISIBLE), 0);
            self.b.tick(t0 + grace);
            assert_ne!(self.b.s(FOCUS), 0, "Home did not re-open after {grace} ms");
            assert_eq!(
                self.b.s(PAGE),
                0,
                "Material Home did not reset to Page::Home on reentry"
            );
            let frame = self.b.present(*site, true);
            // Extra idle tick past SOURCE_POLL_MS must produce zero unsolicited switches.
            self.b.tick(t0 + grace + 300);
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

        // Settle the first telemetry seed before testing projection-only changes.
        f.b.tick(3050);
        let _ = f.flush_if_dirty(&mut site);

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
        let home_cp = f.poll_frame(ms, &mut site);
        assert_eq!(f.b.s(PAGE), 0);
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
        // and blocks both projection taps independently of AV eligibility.
        f.set_carplay(true, false);
        let (_, calls) = f.intercept(None, || f.b.tick(ms));
        assert!(calls.is_empty(), "dual projection poll triggered switch: {calls:?}");
        let home_dual = f
            .flush_if_dirty(&mut site)
            .expect("ambiguous dual projection did not repaint Home back to idle");
        assert!(home_dual == home_idle, "ambiguous dual projection did not fail closed");
        ms += 300;
        for tile in [TILE_CARPLAY, TILE_ANDROID_AUTO] {
            let calls = f.tap_raw(&mut ms, tile, None);
            assert!(calls.is_empty(), "ambiguous dual projection dispatched: {calls:?}");
            f.return_to_home_rail(&mut ms, &mut site);
        }

        // Contradictory ext_mode (ext_mode=3 CarPlay while carplay_active=0) fails closed.
        f.set_carplay(false, false);
        f.set_android_auto(false, true, false);
        f.set_ext_mode(3);
        let calls = f.tap_raw(&mut ms, TILE_CARPLAY, None);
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

        // (5) Stock clears the USB bit while Android Auto owns the port.
        f.set_stock_av(1, [AVAIL_RADIO, AVAIL_AUX, AVAIL_BT, 0], 2);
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
        let radio_live = f.poll_frame(ms, &mut site);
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

pub(super) fn valid_handoffs_and_reentry(image: &[u8], state: u32) -> usize {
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
        f.reenter_home_after_release(&mut ms, &mut site, 250);

        // 2. USB-connected Android Auto -> stock_aap_show(0), synchronous handoff.
        f.set_carplay(false, false);
        f.set_android_auto(true, true, false);
        let calls = f.tap_raw(&mut ms, TILE_ANDROID_AUTO, Some(0));
        assert_eq!(calls, vec![Handoff::AapShow(0)]);
        assert_eq!(f.b.s(FOCUS), 0);
        assert_eq!(f.b.s(VISIBLE), 0);
        f.reenter_home_after_release(&mut ms, &mut site, 250);
        f.set_android_auto(false, true, false);
        let (_, calls) = f.intercept(None, || f.b.tick(ms + 300));
        assert!(calls.is_empty());
        let _ = f.flush_if_dirty(&mut site);
        ms += 400;

        // AV selection submits a stock request while retaining Material ownership.
        // Only the explicit Pioneer header may expose the active stock window.
        for (tile, req, front, win) in [
            (TILE_BLUETOOTH, 15, 22, 6),
            (TILE_RADIO, 5, 2, 81),
            (TILE_USB, 11, 16, 91),
            (TILE_AUX, 10, 14, 3),
        ] {
            f.set_stock_av(1, AVAIL_ALL, 2);
            f.b.d.write(STSMNG_COMMON + 0x8d5, &[3]);
            let focus = f.b.s(FOCUS);
            let calls = f.tap_raw(&mut ms, tile, None);
            assert_eq!(calls, [Handoff::SelectSource(req, 0)]);
            f.assert_player(focus);
            let waiting = f.flush_if_dirty(&mut site).expect("missing Player frame");

            f.set_stock_av(front, AVAIL_ALL, 2);
            f.set_underlay_windows(2, &[win]);
            match front {
                22 => {
                    f.set_bt_phones();
                    f.b.d.write(STSMNG_DISP + 0x1f6fc, &[3]);
                }
                2 => f.set_radio_playing(2, [15, 15, 9, 3, 5, 0], 4, b"RED FM  "),
                16 => {
                    f.b.d.write(STSMNG_DISP + 3, &[3]);
                    f.b.d.write(STSMNG_DISP + 0x1f6fc, &[4]);
                }
                _ => (),
            }
            ms += 300;
            assert!(f.poll_frame(ms, &mut site) != waiting);
            f.assert_player(focus);
            ms += 100;
            f.return_to_home_rail(&mut ms, &mut site);
            assert!(
                f.tap_raw(&mut ms, tile, None).is_empty(),
                "active source reselected"
            );
            f.assert_player(focus);
            f.flush_if_dirty(&mut site).expect("missing active Player");
            if tile == TILE_AUX {
                f.return_to_home_rail(&mut ms, &mut site);
            } else {
                let calls = f.tap_raw(&mut ms, PLAYER_PIONEER, Some(win));
                assert_eq!(calls, [Handoff::WinClose(43, 0)]);
                assert_eq!((f.b.s(FOCUS), f.b.s(VISIBLE), f.b.s(DISABLED)), (0, 0, 0));
                assert_eq!(f.b.d.get(TOP), win);
                f.reenter_home_after_release(&mut ms, &mut site, 250);
            }
            f.set_underlay_windows(2, &[]);
        }

        f.stock_screen_returns_home(&mut ms, &mut site);
        f.composite_av(&mut ms, &mut site);

        // A navigation overlay beneath Home must be left for Pioneer to mediate.
        f.set_stock_av(2, AVAIL_ALL, 2);
        f.set_radio_playing(2, [15, 15, 9, 3, 5, 0], 4, b"RED FM  ");
        f.set_carplay(true, false);
        f.set_ext_mode(3);
        f.set_underlay_windows(2, &[81]);
        f.set_underlay_windows(7, &[20, 5]);
        let focus = f.b.s(FOCUS);
        assert!(f.tap_raw(&mut ms, TILE_RADIO, None).is_empty());
        f.assert_player(focus);
        f.flush_if_dirty(&mut site).expect("missing Radio player");
        let calls = f.tap_raw(&mut ms, PLAYER_PIONEER, None);
        assert_eq!(calls, [Handoff::SelectSource(5, 0)]);
        assert_eq!((f.b.s(VISIBLE), f.b.s(LOST)), (0, 1));
        f.b.present(site, false);
        site = 1 - site;
        f.b.d.put(TOP, 81);
        f.b.tick(ms);
        assert_eq!((f.b.s(FOCUS), f.b.s(LOST)), (0, 0));
        ms += 100;
        f.set_carplay(false, false);
        f.set_ext_mode(0);
        f.set_underlay_windows(2, &[]);
        f.set_underlay_windows(7, &[]);
        f.reenter_home_after_release(&mut ms, &mut site, 250);

        f.b.check_uninitialized_bindings_untouched();
        f.b.check_stack()
    })
}

pub(super) fn lockouts_cancel_and_lease(image: &[u8], state: u32) -> usize {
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
        f.reenter_home_after_release(&mut ms, &mut site, 250);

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
        f.reenter_home_after_release(&mut ms, &mut site, 250);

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
        f.reenter_home_after_release(&mut ms, &mut site, 250);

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
        f.reenter_home_after_release(&mut ms, &mut site, 250);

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
            if f.b.s(DIRTY) != 0 {
                f.b.present(site, true);
                site = 1 - site;
            }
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
        f.reenter_home_after_release(&mut ms, &mut site, 250);

        let (_, calls) = f.intercept(None, || {
            f.b.dispatch_swallowed(ms, 0, TILE_RADIO.0, TILE_RADIO.1);
            f.b.dispatch_swallowed(ms + 40, 1, TILE_RADIO.0, TILE_RADIO.1);
            f.b.set_s(LOST, 1);
            f.b.tick(ms + 50);
        });
        assert!(calls.is_empty(), "explicit LOST state still dispatched source switch: {calls:?}");
        assert_eq!(f.b.s(FOCUS), 0);
        ms += 100;
        f.reenter_home_after_release(&mut ms, &mut site, 250);

        // 7. No dispatch while holding controller busy lease; clean dispatch after release.
        let focus = f.b.s(FOCUS);
        let (_, held_calls) = f.intercept(None, || {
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

        let (_, post_calls) = f.intercept(None, || {
            f.b.set_s(BUSY, 0);
            f.b.tick(ms + 80);
        });
        assert_eq!(post_calls, vec![Handoff::SelectSource(5, 0)]);
        assert_eq!(f.b.s(BUSY), 0);
        f.assert_player(focus);
        f.flush_if_dirty(&mut site)
            .expect("queued Radio tap did not repaint");

        f.b.check_uninitialized_bindings_untouched();
        f.b.check_stack()
    })
}

#[path = "native_radio_settings.rs"]
pub(super) mod radio_settings;

// Unclaimed keys are readback hints. Only the display bank supplies the new item.
pub(super) fn hardware_sources(image: &[u8], state: u32, avh_call: u32) -> String {
    radio_settings::verify(image, state, avh_call);
    SourceFixture::new(image, state).run_scoped(|f| {
        f.reset_stock();
        f.set_stock_av(2, AVAIL_ALL, 2);
        f.set_radio_playing(1, [15, 15, 9, 3, 5, 0], 4, b"RED FM  ");
        let b = &f.b;
        let d = &b.d;
        d.write(STSMNG_DISP + 0x1f71a, &[24]);
        b.start();
        b.present(0, true);
        let focus = b.s(FOCUS);
        let mut site = 1;
        let playback = |ms| b.sample_payload(avh_call, 104, 256, ms);
        let radio = playback(3100);
        assert_eq!(super::read_u32(&radio, 4), 3);
        assert!(radio[64..].starts_with(b"RED FM\0"));
        assert!(radio[160..].starts_with(b"Jazz\0"));
        f.flush_if_dirty(&mut site);
        let mut tap_ms = 3200;
        assert!(f.tap_raw(&mut tap_ms, TILE_RADIO, None).is_empty());
        f.assert_player(focus);
        let tuner = f.flush_if_dirty(&mut site).unwrap();

        let mut ipc = 0;
        d.with_code_hook(0x2036_b270, 0x2036_b270, |_| ipc += 1, || {
            b.forward_key(5, 1, 0);
            b.tick(3270); // No status transition yet.
            assert_eq!(b.s(DIRTY), 0);
            d.write(STSMNG_DISP, &[22]);
            d.write(STSMNG_COMMON + 0x486, &[1]);
            d.write(STSMNG_DISP + 0x1f6fc, &[3]);
            let title = |name: &str| {
                let mut row = [0u8; 68];
                row[..2].copy_from_slice(&[2, 9]);
                row[2..2 + name.len()].copy_from_slice(name.as_bytes());
                d.write(STSMNG_TEXT + 4, &row);
            };
            title("Track A");
            // No additional event. A deferred SRC result must open a fresh
            // session in the same drain, before the 1-second telemetry poll.
            let first = playback(3280);
            let session = super::read_u32(&first, 0);
            assert_ne!(session, super::read_u32(&radio, 0));
            assert_eq!(super::read_u32(&first, 4), 2);
            assert!(first[64..].starts_with(b"Track A\0"));
            f.assert_player(focus);
            let player = f.flush_if_dirty(&mut site).unwrap();
            assert!(player != tuner);
            for (ms, kind, key, name) in [
                (3290, 5, 9, "Track B"),
                (3300, 6, 8, "Track A"),
                (3310, 5, 66, "Track B"),
                (3320, 6, 67, "Track A"),
            ] {
                b.forward_key(kind, key, 125);
                title(name);
                let fb = playback(ms);
                assert_eq!(super::read_u32(&fb, 0), session);
                assert!(fb[64..].starts_with(name.as_bytes()));
                assert_eq!(super::read_u32(&fb, 8) == super::read_u32(&first, 8), name == "Track A");
                f.assert_player(focus);
                f.flush_if_dirty(&mut site).expect("external skip did not repaint");
            }
            // USB and Disc share a Material source but not a transport session.
            d.write(STSMNG_DISP, &[16, 0, 0, 3]);
            d.write(STSMNG_DISP + 0x1f6fc, &[4]);
            let usb = playback(3340);
            f.flush_if_dirty(&mut site);
            d.write(STSMNG_DISP, &[6, 0, 3]);
            d.write(STSMNG_DISP + 0x1f6fc, &[6]);
            let disc = playback(3360);
            assert_eq!(super::read_u32(&usb, 4), 4);
            assert_eq!(super::read_u32(&disc, 4), 4);
            assert_ne!(super::read_u32(&usb, 0), super::read_u32(&disc, 0));
            f.flush_if_dirty(&mut site);
            f.assert_player(focus);
            // Hold Disc Next while stock switches to USB. No skip may
            // reach either command dispatcher when the finger is lifted.
            b.touch(3362, 0, 764, 330);
            assert_eq!(b.s(PRESSED), 1);
            d.write(STSMNG_DISP, &[16, 0, 0, 3]);
            d.write(STSMNG_DISP + 0x1f6fc, &[4]);
            b.touch(3365, 1, 764, 330);
            f.flush_if_dirty(&mut site);
            b.tick(3369);
            f.flush_if_dirty(&mut site);
            f.assert_player(focus);
            d.write(STSMNG_DISP, &[7]); // A TEL interruption is not Source OFF.
            let tel = b.sample_payload(avh_call, 108, super::TELEMETRY_BYTES, 3370);
            assert_eq!((tel[101], tel[124]), (7, 127));
            f.assert_player(focus);
            f.flush_if_dirty(&mut site);
            d.write(STSMNG_DISP, &[1]);
            b.tick(3380);
            assert_eq!((b.s(PAGE), b.s(FOCUS), b.s(DISABLED)), (0, focus, 0));
        });
        assert_eq!(ipc, 0, "readback unexpectedly submitted a stock command");
        b.check_stack();
    });
    // Observe the exact stock entry point for each shared player route.
    for (front, status, command) in [(16, 4, 0x2038_a2cc), (6, 6, 0x203e_3a2c)] {
        SourceFixture::new(image, state).run_scoped(|f| {
            f.reset_stock();
            f.set_stock_av(front, AVAIL_ALL, 2);
            let b = &f.b;
            let d = &b.d;
            d.write(STSMNG_DISP + if front == 16 { 3 } else { 2 }, &[3]);
            d.write(STSMNG_DISP + 0x1f6fc, &[status]);
            d.put(command, 0xe12f_ff1e); // stop at the device boundary
            d.flush_tb();
            b.start();
            b.present(0, true);
            b.tick(3100);
            let mut site = 1;
            f.flush_if_dirty(&mut site);
            let mut ops = Vec::new();
            d.with_code_hook(command, command, |_| {
                assert_eq!(b.s(BUSY), 0);
                ops.push(d.reg(R0));
            }, || {
                b.dispatch_raw_swallowed(3200, 5, 9, 0);
                b.tick(3210);
                b.dispatch_raw_swallowed(3220, 6, 9, 0);
                b.dispatch_raw_swallowed(3300, 5, 8, 0);
                d.write(STSMNG_DISP, &[if front == 16 { 6 } else { 16 }]);
                b.tick(3310);
                b.dispatch_raw_swallowed(3320, 6, 8, 0);
            });
            assert_eq!(ops, [0], "steering crossed a source change on {front}");
        });
    }
    "Tuner settings, external switches, unclaimed key readback, USB and disc steering, cancellation on route change and Source OFF passed.".into()
}

#[path = "../panel/src/artwork/jpeg/tests/fixtures.rs"]
mod art_fixtures;

pub(super) fn usb_art(image: &[u8], state: u32) -> String {
    SourceFixture::new(image, state).run_scoped(|f| {
        f.reset_stock();
        f.set_stock_av(16, AVAIL_ALL, 2);
        let b = &f.b;
        let d = &b.d;
        d.write(STSMNG_COMMON + 0x2ac, &[1, 0, 1, 0]);
        d.write(STSMNG_DISP + 3, &[3]);
        d.write(STSMNG_DISP + 0x1f6fc, &[4]);
        d.write(STSMNG_TEXT + 152, b"\x02\x09\x00Track A\0");
        b.start();
        b.present(0, true);
        let focus = b.s(FOCUS);
        let mut site = 1;
        b.tick(3100);
        f.flush_if_dirty(&mut site);
        let mut ms = 3200;
        assert!(f.tap_raw(&mut ms, TILE_USB, None).is_empty());
        f.assert_player(focus);
        f.flush_if_dirty(&mut site);
        b.tick(3500);
        f.flush_if_dirty(&mut site);
        let raw = || d.bytes(b.s(SURFACE), 840 * 480 * 4);
        let plain = raw();

        // Current slot 0, pending slot 1. Exercise Pioneer's getters and
        // leave its selector and record unchanged. Stop at stock_dispatch.
        const SELECTOR: u32 = 0xa036_d690;
        const SLOT: u32 = 0xa036_d698 + 0x4b010;
        const MESSAGE: u32 = 0xa05a_7000;
        let jpeg = art_fixtures::QUAD_SMALL;
        d.put(SLOT + 8, 1);
        d.put(SLOT + 12, jpeg.len() as u32);
        d.write(SLOT + 16, jpeg);
        let announce = |status| {
            d.write(MESSAGE, &[status]);
            b.write_msg(0x15, 0, 0x10f, MESSAGE);
            b.forward(0x15);
            d.write(MESSAGE, &[0]); // stock owns and frees this byte
        };
        let show = |ms, site: &mut usize| {
            b.tick(ms);
            f.flush_if_dirty(site).expect("missing USB artwork update");
            f.assert_player(focus);
        };
        d.write(SELECTOR, &[0; 6]);
        announce(1);
        show(3540, &mut site);
        assert!(raw() != plain, "cover not visible");
        assert_eq!(d.bytes(SELECTOR, 6), [0; 6]);
        assert_eq!(d.bytes(SLOT + 16, jpeg.len()), jpeg);
        announce(2);
        show(3580, &mut site);
        assert!(raw() == plain, "cover not cleared");

        // A stock screen already flipped slot 1 into view.
        d.write(SELECTOR, &[0x11]);
        announce(1);
        show(3620, &mut site);
        assert!(raw() != plain);
        // A queued event for file 1 must not put its image on a different
        // file, even if every displayed metadata field is unchanged.
        announce(1);
        d.write(STSMNG_COMMON + 0x2ae, &[2]);
        show(3660, &mut site);
        assert!(raw() == plain, "late event reused on a different USB file");
        announce(1);
        show(3700, &mut site);
        assert!(raw() != plain);
        d.write(STSMNG_TEXT + 152, b"\x02\x09\x00Track B\0");
        b.forward_key(5, 9, 125); // repeat without a Material down
        show(3740, &mut site);
        let next = raw();
        announce(2);
        b.tick(3780);
        assert!(raw() == next, "a new track inherited the last cover");
        d.put(SLOT + 12, u32::MAX);
        announce(1);
        b.tick(3820);
        assert!(raw() == next, "invalid slot length accepted");
        assert_eq!(d.bytes(SELECTOR, 6), [0x11, 0, 0, 0, 0, 0]);
        b.check_stack();
    });
    "USB artwork used both 8.11 slot selectors, cleared on track change and rejected a malformed record.".into()
}

pub(super) fn bt_player(image: &[u8], state: u32, avh_call: u32) -> String {
    SourceFixture::new(image, state).run_scoped(|f| {
        f.reset_stock();
        f.set_stock_av(1, AVAIL_ALL, 2);
        let d = &f.b.d;
        d.write(STSMNG_COMMON + 0x8d5, &[3, 0]);
        // Execute stock_btaudio_cmd; intercept only its IPC submission in guest memory.
        const BT_CMD: u32 = 0x203e_14f8;
        const AV_IPC: u32 = 0x2036_b270;
        d.put(AV_IPC, 0xe12f_ff1e); // bx lr
        d.flush_tb();
        f.b.start();
        f.b.present(0, true);
        let focus = f.b.s(FOCUS);
        let mut ms = 3300;
        let mut site = 1;
        assert_eq!(
            f.tap_raw(&mut ms, TILE_BLUETOOTH, None),
            [Handoff::SelectSource(15, 0)]
        );
        f.assert_player(focus);
        let waiting = f.flush_if_dirty(&mut site).unwrap();
        d.write(STSMNG_DISP, &[22]);
        f.set_bt_phones();
        d.write(STSMNG_DISP + 0x1f6fc, &[3]);
        d.put(STSMNG_DISP + 0x1f700, 42);
        d.put(STSMNG_DISP + 0x1f704, 210);
        d.write(STSMNG_DISP + 0x1f709, &[7, 1]);
        for (offset, text) in [(4, "Night Drive"), (72, "Café Artist")] {
            let mut rec = vec![2, 8];
            rec.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
            d.write(STSMNG_TEXT + offset, &rec);
        }
        ms += 300;
        let raw = f.b.sample_payload(avh_call, 104, 256, ms);
        let word = |off| super::read_u32(&raw, off);
        assert_ne!(word(0), 0);
        assert_ne!(word(8), 0);
        assert_eq!((word(4), word(12), word(16), word(20)), (2, 2, 27, 24));
        assert_eq!((word(24), word(28)), (42000, 210000));
        assert!(raw[64..160].starts_with(b"Night Drive\0"));
        assert!(raw[160..].starts_with("Café Artist\0".as_bytes()));
        let playing = f
            .flush_if_dirty(&mut site)
            .expect("BT metadata not painted");
        assert!(playing != waiting);
        f.assert_player(focus);

        for (x, op, next_state) in [(620, 4, 2), (620, 2, 3), (764, 0, 3), (476, 1, 3)] {
            ms += 100;
            let mut commands = Vec::new();
            let mut messages = Vec::new();
            let calls = d.with_code_hook(
                BT_CMD,
                BT_CMD,
                |_| {
                    commands.push((d.reg(R0), f.b.s(BUSY), d.get(UI_TCB), d.reg(SP)));
                },
                || {
                    d.with_code_hook(
                        AV_IPC,
                        AV_IPC,
                        |_| {
                            messages.push(d.bytes(d.reg(R0), 4));
                        },
                        || f.tap_raw(&mut ms, (x, 358), None),
                    )
                },
            );
            assert!(calls.is_empty());
            assert_eq!(commands.len(), 1);
            let (actual, busy, task, sp) = commands[0];
            assert_eq!((actual, busy, task), (op, 0, f.b.ui));
            assert!(!(FLOOR..=STACK_TOP).contains(&sp));
            assert_eq!(messages, [vec![16, 0, 38, op as u8]]);
            f.assert_player(focus);
            let _ = f.flush_if_dirty(&mut site);
            d.write(STSMNG_DISP + 0x1f6fc, &[next_state]);
            ms += 300;
            f.b.tick(ms);
            let _ = f.flush_if_dirty(&mut site);
            ms += 300;
            f.b.tick(ms);
            let _ = f.flush_if_dirty(&mut site);
            f.assert_player(focus);
        }
        // Drop a queued Right on a phone change, a projection or call
        // takeover, or a delayed drain.
        for interrupt in 0..5 {
            ms += 1200;
            f.b.tick(ms);
            f.flush_if_dirty(&mut site);
            f.b.dispatch_raw_swallowed(ms + 10, 5, 9, 0);
            match interrupt {
                0 => f.set_android_auto(true, true, false),
                1 => f.set_carplay(true, false),
                2 => d.write(STSMNG_DISP, &[7]),
                3 => d.write(STSMNG_COMMON + 0x4b5, &[3]),
                _ => {}
            }
            let mut sent = 0;
            d.with_code_hook(BT_CMD, BT_CMD, |_| sent += 1, || {
                f.b.tick(ms + if interrupt == 4 { 600 } else { 20 });
                f.b.dispatch_raw_swallowed(ms + 625, 6, 9, 125);
            });
            assert_eq!(sent, 0, "interrupted steering command {interrupt}");
            f.set_android_auto(false, true, false);
            d.write(STSMNG_COMMON + 0x8d5, &[3, 0]);
            d.write(STSMNG_DISP, &[22]);
            f.set_bt_phones();
            f.flush_if_dirty(&mut site);
        }
        // A new press during a camera takeover goes to the stock dispatcher.
        d.write(0xa040_3ade, &[1]);
        f.b.forward_key(5, 9, 0);
        f.b.forward_key(6, 9, 0);
        d.write(0xa040_3ade, &[0]);
        // A second phone can have the same name and play the same item.
        // Neither a slot change nor a replacement in the original slot
        // may inherit an in-flight Next tap.
        for replace in [false, true] {
            ms += 1200;
            f.b.tick(ms);
            f.flush_if_dirty(&mut site);
            f.b.touch(ms + 20, 0, 764, 358);
            assert_eq!(f.b.s(PRESSED), 1);
            if replace {
                d.write(STSMNG_DISP + 0x1ca1c + 0x100 + 0x0d, b"020000000004");
            } else {
                d.write(STSMNG_COMMON + 0x4b5, &[3]);
            }
            let mut sent = 0;
            d.with_code_hook(BT_CMD, BT_CMD, |_| sent += 1, || {
                f.b.touch(ms + 60, 1, 764, 358);
                f.b.tick(ms + 100);
            });
            assert_eq!(sent, 0, "held Next reached a different phone");
            f.flush_if_dirty(&mut site);
            f.assert_player(focus);
        }
        f.b.check_stack();
    });
    "CarPlay state 3, UTF-16 Bluetooth Now Playing, live capabilities, stock pause/play/next/previous IPC, interrupted steering and held skips across phone changes passed.".into()
}

// Run the complete touch -> Material -> Task 31 -> radio dispatcher path.
// The real source-2 commands stop at the IPC boundary inside Unicorn.
pub(super) fn radio_player(image: &[u8], state: u32) -> usize {
    const AV_IPC: u32 = 0x2036_b270;
    const BSM: (u32, u32) = (650, 248);
    const CONFIRM: (u32, u32) = (567, 362);
    SourceFixture::new(image, state).run_scoped(|f| {
        let b = &f.b;
        let d = &b.d;
        f.reset_stock();
        f.set_stock_av(2, AVAIL_ALL, 2);
        f.set_radio_playing(2, [15, 15, 9, 3, 5, 0], 4, b"RED FM  ");
        // The FM2 page starts at row seven. Only P1 is populated.
        d.put(STSMNG_TEXT + 0xb20, 12);
        d.put(STSMNG_TEXT + 0xb24, 7);
        d.put(STSMNG_TEXT + 0xb28, 7);
        d.write(STSMNG_TEXT + 0xb30, &[2, 0, 0, 1, 2, 3, 4, 5]);
        d.write(STSMNG_TEXT + 0xb88, &[1]);
        d.write(STSMNG_TEXT + 0xb90, &[15, 15, 9, 4, 5, 0]);
        d.write(STSMNG_TEXT + 0xb9c, &[4]);
        d.put(AV_IPC, 0xe12f_ff1e); // bx lr
        d.flush_tb();
        b.start();
        b.present(0, true);
        let focus = b.s(FOCUS);
        let mut site = 1;
        let messages = std::cell::RefCell::new(Vec::new());
        let expect = |action: &str, ops: &[u8]| {
            let actual = messages.take();
            let expected: Vec<_> = ops.iter().map(|op| vec![0, 128, 4, *op, 0]).collect();
            assert_eq!(actual, expected, "{action}");
            assert_eq!((b.s(FOCUS), b.s(DISABLED), b.s(BUSY)), (focus, 0, 0));
        };
        d.with_code_hook(AV_IPC, AV_IPC, |_| {
            assert_eq!((b.s(BUSY), d.get(UI_TCB)), (0, b.ui));
            assert!(!(FLOOR..=STACK_TOP).contains(&d.reg(SP)));
            let packet = d.reg(R0);
            assert_eq!(d.get(packet + 8), 0);
            messages.borrow_mut().push(d.bytes(packet, 5));
        }, || {
            let tap = |mut ms, pos, site: &mut usize| {
                assert!(f.tap_raw(&mut ms, pos, None).is_empty());
                f.flush_if_dirty(site);
            };
            b.tick(3200);
            f.flush_if_dirty(&mut site);
            tap(3400, TILE_RADIO, &mut site);
            f.assert_player(focus);
            for (ms, key, op) in [(3500, 8, 3), (3540, 9, 2)] {
                b.dispatch_raw_swallowed(ms, 5, key, 0);
                b.tick(ms + 10);
                b.dispatch_raw_swallowed(ms + 20, 6, key, 0);
                expect("steering seek", &[op]);
                f.flush_if_dirty(&mut site);
            }
            tap(3600, (592, 337), &mut site);
            expect("empty preset tap", &[]);
            tap(3800, (441, 337), &mut site);
            expect("recall P1", &[12]);
            b.touch(4000, 0, 592, 337);
            b.touch(5100, 0, 592, 337);
            b.touch(6100, 0, 592, 337);
            expect("a held finger cannot write", &[]);
            b.touch(6200, 1, 592, 337);
            expect("store P2 once on release", &[19]);
            f.flush_if_dirty(&mut site);
            // Even a transient source loss during a hold cancels the write.
            b.touch(6500, 0, 441, 337);
            d.write(STSMNG_DISP, &[22]);
            b.tick(7500);
            d.write(STSMNG_DISP, &[2]);
            b.touch(8600, 1, 441, 337);
            expect("source changed and returned during hold", &[]);
            f.flush_if_dirty(&mut site);
            // A station replacement can land after the last player poll.
            b.touch(8900, 0, 441, 337);
            d.write(STSMNG_DISP + 0x1f705, &[7]);
            b.touch(11000, 1, 441, 337);
            expect("retune during hold", &[]);
            f.flush_if_dirty(&mut site);
            tap(11300, (721, 39), &mut site);
            assert_eq!(b.s(PAGE), 4);
            tap(11600, BSM, &mut site);
            expect("review", &[]);
            tap(11900, CONFIRM, &mut site);
            expect("confirmed BSM start", &[5]);
            d.write(STSMNG_COMMON + 0x25f, &[2]);
            f.poll_frame(12200, &mut site);
            tap(12500, BSM, &mut site);
            expect("stop review", &[]);
            tap(12800, CONFIRM, &mut site);
            expect("confirmed BSM stop", &[6]);
            d.write(STSMNG_COMMON + 0x25f, &[0]);
            f.poll_frame(13100, &mut site);
            tap(13400, BSM, &mut site);
            b.touch(13700, 0, CONFIRM.0, CONFIRM.1);
            d.write(STSMNG_DISP, &[22]);
            b.touch(13760, 1, CONFIRM.0, CONFIRM.1);
            expect("lost Radio during scan confirmation", &[]);
        });
        b.check_stack()
    })
}

pub(super) fn sources(image: &[u8], state: u32) -> String {
    let used = unavailable_and_feedback(image, state).max(radio_player(image, state));
    format!("Six Home source tiles, readback, query-only resume, radio recall, hold-to-store, confirmed BSM and stale-target rejection passed. Stack {used} B.")
}
