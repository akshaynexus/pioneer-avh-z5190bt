//! Execute the packaged ARM32 native Home application directly inside the local
//! candidate AVH image, including the original patched call sites and stock
//! routines. Hardware registers, scheduler state, clock ticks, touch messages
//! and window ownership are software fixtures; no physical receiver, display
//! panel, flash, USB updater or peripheral I/O is exercised.
use std::{
    collections::BTreeSet,
    env, fs,
    io::Write,
    panic::{self, AssertUnwindSafe},
    path::{Path, PathBuf},
    process,
    sync::{Mutex, RwLock},
    thread,
    time::{Duration, Instant},
};

include!("arm_cpu.rs");
#[cfg(controller_vm)]
mod controller_vm;
mod native_clock;
mod native_crop;
mod native_display;
mod native_services;
mod native_sources;
mod native_touch;

const B: u32 = 0x200fe600;
const XIP_START: u32 = 0x20e0_0000;
const XIP_END: u32 = 0x2100_0000;
const SLOT_START: usize = 0x00d0_1a00;
const SLOT_END: usize = 0x00f0_1a00;
const LOCAL_BASE: u32 = 0xa11b_0f00;
const STACK_TOP: u32 = 0xa11c_0f00;
const ARENA_BYTES: u32 = 0x1c_0000;
const RESERVED_END: u32 = STACK_TOP + ARENA_BYTES; // 0xa138_0f00 (single early stock_morecore claim)
const FLOOR: u32 = STACK_TOP - 49152;
const GUARD: u32 = 0xabc7_5192;
const COOKIE_VAL: u32 = 0x484f_4d45;
const HEAP_LIMIT: u32 = 0xa15e_ffff;
const HEADROOM_KEEP: u32 = 0x10_0000;
const HEADROOM_MAX_BRK: u32 = HEAP_LIMIT - HEADROOM_KEEP; // 0xa14e_ffff
const HEAP_BRK: u32 = 0xa064_81c8;
const STOCK_MORECORE: u32 = 0x05eb74;
const STOCK_FREE: u32 = 0x55521c;
const STOCK_MALLOC: u32 = 0x555230;
const TELEMETRY_BYTES: usize = 512;
const MSG: u32 = OUT + 0x100;
const PIXELS: usize = 840 * 480 * 4;
const FRAMES: [u32; 2] = [0xa9a2_52e0, 0xa9ba_eee0];
const SERVICE_SLOT: u32 = 0xa9d3_8ae0;
const DESC_BASE: u32 = 0xa064_1da8;
const FRONT_SLOT: u32 = 0xa031_de10;
const BACK_SLOT: u32 = 0xa031_de14;
const PRESENTER_FMT: u32 = 0xa031_da70;
const RGB565_BYTES: usize = 840 * 480 * 2; // 0xc4e00
const WINDOW: u32 = 0xa051_5910;
const TOP: u32 = WINDOW + 13 * 64 + 0x44;
const ROOT: u32 = 0xa019_0000;
const WM_DEPTH: u32 = 0xa018_b2ac;
const WM_STACK_BASE: u32 = 0xa018_b22c;
const HOME_ROOT_PTR: u32 = 0xa053_0834;
const REDRAW_INHIBIT: u32 = 0xa018_b194;
const UI_TCB: u32 = 0xa0d9_1140;
const TICK_MS: u32 = 0xa0d9_1150;
const CTOR_SLOT: usize = 0x00c1_5080;
const PRESENT: [u32; 2] = [0x22e814, 0x231080];
const STOCK_GFX_WRAP_TICK: u32 = 0x2331ac; // 0x203317ac -> 0x20333154 -> 0x203327f8 -> 0x2032cc00 -> 0x2032ce14
const STOCK_GFX_DISPATCH: u32 = 0x234b54; // 0x20333154: synchronous blx [r0] in caller context
const STOCK_GFX_SEM: u32 = 0xa031_d690;
const DISPATCH: u32 = 0x31a414;
const DRAIN: u32 = 0x31a5a4;
const PAIRING: [u32; 2] = [0x3079e8, 0x3079d4]; // prompt, result
const ORIGINAL_DISPATCH: u32 = 0x1d1ca4;
const STOCK_PRESENT: u32 = 0x22c784;
const STOCK_WINDOW: u32 = 0x325dc8;
const IDLE: u32 = 0x9c10_0008;
const DMA: u32 = 0x9c11_0008;
const PENDING: u32 = 0xa000_96e4;
// Read-only stock addresses checked by guarded dimmer and EQ/subwoofer bindings.
// The base fixture deliberately leaves these uninitialized/unavailable rather than
// fabricating hardware state; dedicated light-check and sound-check suites test those paths.
const LIGHT_CTX: u32 = 0xa01c_3950;
const PIC_BOOT_DONE: u32 = 0xa051_9654;
const SOUND_RING_IDX: u32 = 0xa046_9430;
const SOUND_RING_BASE: u32 = 0xa0cb_f3e8;
const STOCK_SPEAKER_MODE: u32 = 0x285740;
const STOCK_EQ_PRESET: u32 = 0x285bec;
const STOCK_SUB_ENABLED: u32 = 0x285c04;
// Panel-width strap and double-buffered STSMNG selector/tables (mapped in
// 0x9c05_6000 and 0xa000_0000..0xa180_0000; zeroed/uninitialized by default).
const STRAP_REG: u32 = 0x9c05_6050;
#[allow(dead_code)]
const STSMNG_CFG_PTR: u32 = 0xa040_3758;
#[allow(dead_code)]
const STSMNG_COMMON: u32 = 0xa040_3abc;
#[allow(dead_code)]
const STSMNG_DISP_SEL: u32 = 0xa041_5160;
#[allow(dead_code)]
const STSMNG_DISP_BASE0: u32 = 0xa041_5164;
#[allow(dead_code)]
const STSMNG_DISP_STRIDE: u32 = 0x2_1c78;
#[allow(dead_code)]
const STSMNG_TEXT_SEL: u32 = 0xa045_8a58;
#[allow(dead_code)]
const STSMNG_TEXT_BASE0: u32 = 0xa045_8a5c;

// First 24 words of the linked port's private state (ABI-stable across controller edits).
const COOKIE: u32 = 0;
const BUSY: u32 = 1;
const DISABLED: u32 = 2;
const VISIBLE: u32 = 3;
const LOST: u32 = 4;
const REPAINT: u32 = 5;
const TRACKING: u32 = 7;
const PRESSED: u32 = 8;
const ORIGIN: u32 = 9;
const FOCUS: u32 = 10;
const FRAME: u32 = 11;
const DIRTY: u32 = 13;
const ARENA: u32 = 15;
const SURFACE: u32 = 16;
const CLAIMED: u32 = 17;
const LAST: u32 = 18;
const PEAK: u32 = 19;
const PAGE: u32 = 20;
const REVISION: u32 = 21;
const DETAIL: u32 = 22;
const SOUND: u32 = 23;

// This standalone rustc tool has no libc crate. Use the 64-bit Linux timespec
// ABI on the build host and keep the wall-clock diagnostic on other hosts.
#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
fn thread_cpu_time() -> Option<Duration> {
    #[repr(C)]
    struct Timespec {
        sec: i64,
        nsec: i64,
    }
    extern "C" {
        fn clock_gettime(clock: i32, time: *mut Timespec) -> i32;
    }
    const CLOCK_THREAD_CPUTIME_ID: i32 = 3;
    let mut time = Timespec { sec: 0, nsec: 0 };
    // SAFETY: time is a writable Linux timespec for the duration of the call.
    (unsafe { clock_gettime(CLOCK_THREAD_CPUTIME_ID, &mut time) } == 0)
        .then(|| Duration::new(time.sec as u64, time.nsec as u32))
}

#[cfg(not(all(target_os = "linux", target_pointer_width = "64")))]
fn thread_cpu_time() -> Option<Duration> {
    None
}

// Unicorn 2.1.4 reselects a process-wide clock in machine_initialize.
// A running timer can otherwise mix CLOCK_MONOTONIC with gettimeofday
// and report an immediate timeout. Only initialization needs exclusive access.
static UNICORN_CLOCK: RwLock<()> = RwLock::new(());

impl Cpu {
    fn new_fixture() -> Self {
        let _init = UNICORN_CLOCK.write().unwrap();
        // Cpu::new includes the first uc_mem_map, which forces lazy engine init.
        Self::new(false)
    }

    fn put(&self, addr: u32, val: u32) {
        self.write(addr, &val.to_le_bytes());
    }
    fn bytes(&self, addr: u32, n: usize) -> Vec<u8> {
        let mut v = vec![0; n];
        // SAFETY: the buffer holds n writable bytes for the duration of the call.
        assert_eq!(unsafe { uc_mem_read(self.0, addr.into(), v.as_mut_ptr(), n) }, 0);
        v
    }
    fn emu(&self, start: u32, until: u32, count: usize) -> i32 {
        self.timed_emu(start, until, count).0
    }

    fn timed_emu(&self, start: u32, until: u32, count: usize) -> (i32, Instant, Option<Duration>) {
        // Runs may overlap. uc_emu_start joins its timer before returning.
        // Start diagnostic clocks after admission so queue time is excluded.
        let _run = UNICORN_CLOCK.read().unwrap();
        let cpu_start = thread_cpu_time();
        let started = Instant::now();
        // SAFETY: handle and mappings are owned and live. Execution is bounded
        // by wall time and instruction count.
        let rc = unsafe { uc_emu_start(self.0, start.into(), until.into(), 30_000_000, count) };
        (rc, started, cpu_start)
    }
    // Both the wall deadline and instruction limit can stop Unicorn with rc=0.
    // Called lazily from go's assertion, never for intentional hook stops or traps.
    fn exit_diagnostics(&self, started: Instant, cpu_start: Option<Duration>) -> String {
        extern "C" {
            fn uc_query(uc: Handle, query: i32, result: *mut usize) -> i32;
        }
        const UC_QUERY_TIMEOUT: i32 = 4;
        let wall = started.elapsed();
        let cpu = cpu_start
            .and_then(|start| thread_cpu_time()?.checked_sub(start))
            .map(|elapsed| format!("{elapsed:.3?}"))
            .unwrap_or_else(|| "unavailable".into());
        let mut timeout = 0;
        // SAFETY: the engine is live and result points to writable size_t storage.
        let rc = unsafe { uc_query(self.0, UC_QUERY_TIMEOUT, &mut timeout) };
        let status = if rc == 0 {
            timeout.to_string()
        } else {
            format!("unavailable (uc_query rc={rc})")
        };
        format!("UC_QUERY_TIMEOUT={status}, wall={wall:.3?}, thread_cpu={cpu}")
    }
    fn go(&self, start: u32, until: u32) -> u32 {
        let (rc, started, cpu_start) = self.timed_emu(start, until, 450_000_000);
        assert_eq!(
            (rc, self.reg(PC)),
            (0, until),
            "ARM from {start:#x}, stopped at {:#x}, LR {:#x}, expected {until:#x}, rc={rc}, {}",
            self.reg(PC),
            self.reg(LR),
            self.exit_diagnostics(started, cpu_start)
        );
        self.reg(R0)
    }
    fn run(&self, off: u32, end: u32, args: &[u32]) -> u32 {
        self.set(SP, 0xa069_cdd0);
        self.set(LR, STOP);
        for (i, v) in args.iter().enumerate() {
            self.set(R0 + i as i32, *v);
        }
        self.go(B + off, if end == 0 { STOP } else { B + end })
    }
}

#[derive(Clone, Copy)]
struct PackagedMeta {
    ctor: u32,
    avh_call: u32,
    fault: u32,
    blx_site: u32,
    udf_site: u32,
}

fn read_u32(image: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(image[off..off + 4].try_into().unwrap())
}

fn decode_arm_bl(site_vma: u32, word: u32) -> u32 {
    assert_eq!(
        word & 0xff00_0000,
        0xeb00_0000,
        "expected ARM bl at {site_vma:#x}, found {word:#010x}"
    );
    let imm24 = (word & 0x00ff_ffff) as i32;
    let signed = (imm24 << 8) >> 6; // sign-extend 24-bit word offset and << 2
    site_vma.wrapping_add(8).wrapping_add(signed as u32)
}

// The C object precedes task.S in the XIP link. Its ARM B/BL instructions
// include tail calls as well as ordinary calls to the stock entry points.
fn verify_stock_bindings(image: &[u8], avh_call: u32) {
    let mut bindings = std::collections::BTreeMap::new();
    let mut expected = BTreeSet::new();
    for line in include_str!("../panel/port/avh811/controller.ld").lines() {
        let Some(binding) = line.trim().strip_prefix("stock_") else {
            continue;
        };
        let (name, hex) = binding.trim_end_matches(';').split_once(" = 0x").unwrap();
        let vma = u32::from_str_radix(hex, 16).unwrap();
        assert!(
            bindings.insert(name, vma).is_none(),
            "duplicate stock_{name}"
        );
        assert!(expected.insert(vma), "duplicate stock VMA {vma:#x}");
        assert!((0x2010_0000..0x2066_c400).contains(&vma) && vma % 4 == 0);
        assert_ne!(
            read_u32(image, (vma - B) as usize),
            u32::MAX,
            "erased stock_{name}"
        );
    }
    assert_eq!(expected.len(), 278, "stock ABI changed");
    // These adjacent getters can be accidentally swapped without changing
    // the set of branch destinations.
    for (name, vma) in [
        ("media_begin", 0x203e_5a0c),
        ("media_scroll", 0x203e_59e8),
        ("media_enter", 0x203e_5968),
        ("media_up", 0x203e_5990),
        ("media_text", 0x2039_9f98),
        ("disc_track_no", 0x203e_33a8),
        ("disc_folder_no", 0x203e_3484),
        ("usb_pick", 0x2038_b724),
        ("art_pending", 0x2037_1f88),
        ("art_current", 0x2037_1fc4),
        ("art_spare", 0x2037_2060),
        ("disc_pick", 0x203e_3c64),
        ("cd_pick", 0x203e_3c10),
        ("guidance_volume", 0x2038_45c8),
        ("guidance_mute", 0x2038_451c),
        ("app_mix_kind", 0x203e_04fc),
        ("mix_channel", 0x2052_8ff4),
        ("bt_title", 0x203e_1458),
        ("bt_artist", 0x203e_1448),
        ("bt_album", 0x203e_1438),
        ("datetime_get", 0x2038_3664),
        ("datetime_set", 0x2038_3ba0),
        ("listen_pos", 0x2038_439c),
        ("ta_mode", 0x2038_43b4),
        ("hp_front", 0x2038_3f80),
        ("hp_rear", 0x2038_3d28),
        ("ta_fl", 0x2038_4384),
        ("ta_fr", 0x2038_436c),
        ("ta_rl", 0x2038_4354),
        ("ta_rr", 0x2038_433c),
        ("ta_sub", 0x2038_4324),
        ("bt_answer", 0x2036_c600),
        ("bt_hangup", 0x2036_c4ec),
        ("bt_pin_set", 0x2036_bf68),
        ("bt_dial", 0x2036_cbec),
        ("bt_pair_digits", 0x2036_bd88),
        ("bt_pair_accept", 0x2036_e3ac),
        ("pair_prompt", 0x2046_eb98),
        ("pair_result", 0x2046_ee9c),
        ("av_setting", 0x2038_3174),
        ("av_options", 0x204d_8afc),
        ("beep_setting", 0x2038_b964),
        ("bt_ring", 0x2036_d100),
        ("bt_ring_toggle", 0x2036_c004),
        ("av_signal", 0x2042_6024),
        ("av_signal_saved", 0x2038_ba54),
        ("av_signal_set", 0x2042_6660),
        ("aux_signal", 0x2042_6044),
        ("aux_signal_saved", 0x2038_ba34),
        ("aux_signal_set", 0x2042_6630),
        ("app_radio_sound", 0x2038_3114),
        ("app_radio_sound_set", 0x2038_37a8),
        ("app_radio_link", 0x203e_051c),
        ("radio_setting", 0x2038_c084),
        ("radio_pty", 0x2038_2914),
        ("radio_pty_group", 0x2038_28fc),
        ("wheel_stage", 0x2044_a0d8),
        ("wheel_connection_set", 0x2038_bebc),
        ("wheel_family_set", 0x2038_bed0),
        ("wheel_table", 0x2046_05c8),
        ("wheel_assign", 0x2046_17f4),
        ("auto_mix", 0x2042_5f14),
        ("auto_mix_saved", 0x2038_3a24),
        ("auto_mix_set", 0x2038_3ab0),
        ("auto_mix_cache_set", 0x2042_5f04),
        ("demo_setting", 0x2038_b924),
        ("demo_set", 0x2038_bd2c),
        ("demo_event", 0x2036_b23c),
        ("driver_side", 0x2037_2ad4),
        ("driver_side_set", 0x2037_2b30),
        ("aa_launch", 0x2037_2ab4),
        ("aa_launch_set", 0x2037_41d4),
        ("mute_level", 0x2038_3034),
        ("keyboard_lang", 0x2042_5fb4),
        ("keyboard_lang_saved", 0x2038_ba14),
        ("keyboard_lang_set", 0x2042_6728),
        ("mix_time", 0x2038_9970),
        ("mix_profile", 0x202e_5294),
        ("mix_duration_set", 0x2038_9fdc),
        ("mix_display", 0x2042_6064),
        ("mix_display_set", 0x2042_65fc),
        ("mix_display_saved", 0x2038_b89c),
        ("mix_settings_set", 0x2038_99d4),
        ("mix_flag", 0x2038_98cc),
        ("mix_flag_set", 0x2038_b5b8),
        ("mix_transition_set", 0x2038_9cac),
        ("mix_profile_set", 0x202e_5340),
        ("mix_style", 0x2038_99c0),
        ("mix_style_set", 0x2038_a484),
        ("mix_custom", 0x2038_9ab8),
        ("mix_flash", 0x2038_3054),
        ("system_value", 0x2038_3268),
        ("key_mode", 0x2038_36f0),
        ("key_tone", 0x2038_3544),
        ("key_level", 0x2038_352c),
        ("dvd_aspect", 0x2038_358c),
        ("video_blocked", 0x2042_3acc),
        ("aux_video_state", 0x203e_13c8),
        ("fit_route", 0x2046_2a18),
        ("fit_get", 0x2046_2fb8),
        ("fit_set", 0x2046_2ff4),
        ("dvd_angle", 0x2038_3574),
        ("dvd_auto", 0x2038_355c),
        ("photo_interval", 0x2038_35a4),
        ("dvd_subtitle", 0x2038_35ec),
        ("dvd_audio", 0x2038_3604),
        ("dvd_menu", 0x2038_35d4),
        ("key_notify", 0x2039_2200),
        ("mix_status", 0x2039_9fb4),
        ("cam_setting", 0x2038_3790),
        ("cam_polarity", 0x2038_379c),
        ("cam_signal", 0x2042_6054),
        ("cam_signal_set", 0x2042_6618),
        ("cam_signal_saved", 0x2038_ba24),
        ("cam_cmd", 0x2038_3838),
        ("cam_guides_set", 0x2037_2a54),
        ("cam_start", 0x2042_6a7c),
        ("cam_manual", 0x2040_8270),
        ("settings_depth_set", 0x204d_9154),
        ("settings_page_set", 0x2044_c5f0),
        ("settings_push", 0x204d_add0),
        ("autoeq_enabled", 0x2038_43cc),
        ("autoeq_mic", 0x2038_43e4),
        ("autoeq_measured", 0x2038_43fc),
        ("autoeq_status", 0x2038_4414),
        ("gfx_flush", 0x2032_7b7c),
    ] {
        assert_eq!(bindings[name], vma, "incorrect stock_{name} binding");
    }
    let mut linked = BTreeSet::new();
    for site in (XIP_START..avh_call).step_by(4) {
        let word = read_u32(image, (site - B) as usize);
        if word >> 28 != 15 && word & 0x0e00_0000 == 0x0a00_0000 {
            let displacement = ((word << 8) as i32 >> 6) as u32;
            let target = (site + 8).wrapping_add(displacement);
            if (0x2010_0000..XIP_START).contains(&target) {
                linked.insert(target);
            }
        }
    }
    assert_eq!(
        linked, expected,
        "packaged stock branches differ from controller.ld"
    );
    println!(
        "Verified all {} stock entry points in packaged ARM code.",
        linked.len()
    );
}

fn verify_packaged_sites(image: &[u8]) -> PackagedMeta {
    assert_eq!(image.len(), 0x35cb_c00, "unexpected AVH image length");
    let ctor = read_u32(image, CTOR_SLOT);
    assert!(
        (XIP_START..XIP_END).contains(&ctor) && ctor % 4 == 0,
        "constructor target {ctor:#x} outside XIP slot"
    );

    let dispatch_dst = decode_arm_bl(B + DISPATCH, read_u32(image, DISPATCH as usize));
    let drain_dst = decode_arm_bl(B + DRAIN, read_u32(image, DRAIN as usize));
    let present0_dst = decode_arm_bl(B + PRESENT[0], read_u32(image, PRESENT[0] as usize));
    let present1_dst = decode_arm_bl(B + PRESENT[1], read_u32(image, PRESENT[1] as usize));
    for (name, dst) in [
        ("avh_dispatch", dispatch_dst),
        ("avh_wheel_stage", decode_arm_bl(B + 0x362160, read_u32(image, 0x362160))),
        ("avh_drain", drain_dst),
        ("avh_present[0]", present0_dst),
        ("avh_present[1]", present1_dst),
        ("avh_pair_prompt", decode_arm_bl(B + PAIRING[0], read_u32(image, PAIRING[0] as usize))),
        ("avh_pair_result", decode_arm_bl(B + PAIRING[1], read_u32(image, PAIRING[1] as usize))),
    ] {
        assert!(
            (XIP_START..XIP_END).contains(&dst) && dst % 4 == 0,
            "{name} target {dst:#x} outside XIP slot"
        );
    }
    assert_eq!(present0_dst, present1_dst, "both present sites must target avh_present");
    assert_ne!(dispatch_dst, drain_dst);
    assert_ne!(dispatch_dst, present0_dst);
    assert_ne!(drain_dst, present0_dst);

    // Locate task.S avh_call + material_board_fault uniquely inside XIP by its fixed ARM machine code.
    let mut found = None;
    for off in (SLOT_START..SLOT_END.saturating_sub(0x60)).step_by(4) {
        if read_u32(image, off) == 0xe92d_5ff0
            && read_u32(image, off + 0x08) == 0xe582_d000
            && read_u32(image, off + 0x0c) == 0xe1a0_3000
            && read_u32(image, off + 0x10) == 0xe1a0_0001
            && read_u32(image, off + 0x18) == 0xe12f_ff33
            && read_u32(image, off + 0x2c) == 0xe8bd_9ff0
            && read_u32(image, off + 0x4c) == 0xe3e0_007e
            && read_u32(image, off + 0x50) == 0xe8bd_9ff0
            && read_u32(image, off + 0x54) == 0xe7f0_00f0
            && read_u32(image, off + 0x5c) == STACK_TOP
        {
            let vma = B + off as u32;
            assert!(found.is_none(), "duplicate task.S trampoline match in XIP");
            found = Some(PackagedMeta {
                ctor,
                avh_call: vma,
                fault: vma + 0x30,
                blx_site: vma + 0x18,
                udf_site: vma + 0x54,
            });
        }
    }
    let meta = found.expect("missing task.S avh_call/material_board_fault in XIP");
    println!(
        "Packaged sites verified: ctor={ctor:#x}, dispatch={dispatch_dst:#x}, drain={drain_dst:#x}, present={present0_dst:#x}, avh_call={:#x}, fault={:#x}.",
        meta.avh_call, meta.fault
    );
    meta
}

fn stock_pattern(seed: u32) -> Vec<u8> {
    let mut out = vec![0u8; PIXELS];
    let mut x = seed | 1;
    for chunk in out.chunks_exact_mut(4) {
        x = x.wrapping_mul(1664525).wrapping_add(1013904223);
        chunk.copy_from_slice(&x.to_le_bytes());
    }
    out
}

/// Backing store for the framebuffer's stock and write-combining windows.
#[repr(align(4096))]
struct Dram([u8; FB_BYTES]);
const FB_BYTES: usize = 0x60_0000;
const FB_WINDOW: u32 = 0xa9a0_0000;
/// VA of the write-combining window and its offset from the stock one.
const WC_WINDOW: u32 = 0xb1a0_0000;
const WC_OFFSET: u32 = WC_WINDOW - FB_WINDOW;

thread_local! {
    /// Leave the MMU off in the constructor, so it keeps Pioneer's window.
    static STOCK_WINDOW_ONLY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Run a display scenario again with the write-combining window unavailable.
fn on_stock_window(run: impl FnOnce() -> String) -> String {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            STOCK_WINDOW_ONLY.set(false);
        }
    }
    STOCK_WINDOW_ONLY.set(true);
    let _reset = Reset;
    run()
}

struct Board {
    /// Dropped before `_dram`, which it maps.
    d: Cpu,
    state: u32,
    ui: u32,
    _dram: Box<Dram>,
}

impl Board {
    fn boot_raw(image: &[u8], run_constructor: bool) -> Cpu {
        assert_eq!(image.len(), 0x35cb_c00);
        let d = Cpu::new_fixture();
        d.load(B + 0x1a00, &image[0x1a00..0x1f01a00]);
        d.map(0xa000_0000, 0x180_0000, 3);
        d.write(FLOOR + 4, &[0xa5; 49152 - 4]);
        // Canary-fill the early-reserved arena so we verify avh_construct, early
        // bypass, low-memory rejection, and guard retirement leave it pristine.
        d.write(STACK_TOP, &vec![0x5a; ARENA_BYTES as usize]);
        // Run the table builder + early copy, skip CP15/cache operations.
        d.go(B + 0x1bf0, B + 0x1d60);
        for (idx, value) in [
            (0x20e, 0x20e0_000a),
            (0xa11, 0xa111_100e),
            (0xa9a, 0xa1a1_2002),
            (0xa9d, 0xa1d1_2002),
            // Attributes 0 from 0xb0000000 up: a fault entry, but not zero.
            (0xb1a, 0xb1a0_0000),
            (0xb1d, 0xb1d0_0000),
        ] {
            assert_eq!(d.get(0xa000_0000 + 4 * idx), value);
        }
        assert_eq!(&d.bytes(0xa15f_0000, 0x156d8), &image[0xc15084..0xc2a75c]);
        if run_constructor {
            // Original startup clears RAM, copies initialized data, then calls
            // the sole initializer. Do not emulate the secondary processor.
            d.go(B + 0x1a30, B + 0x1a54);
            let map = !STOCK_WINDOW_ONLY.get();
            if map {
                // The table this firmware just built, walked by the CPU model.
                native_display::mmu(&d, true);
            }
            d.go(B + 0x1a54, B + 0x1a84);
            native_display::mmu(&d, false);
            for i in 0..4 {
                assert_eq!(
                    d.get(0xa000_0000 + 4 * (0xb1a + i)),
                    if map { 0xa1a0_1c12 } else { 0xb1a0_0000 } + (i << 20),
                    "write-combining section {i}"
                );
            }
        } else {
            // Run RAM zero + initialized data copy up to constructor loop.
            d.go(B + 0x1a30, B + 0x1a54);
        }
        d
    }

    fn finish_board_init(d: Cpu, state: u32) -> Self {
        // Periodic telemetry reads the stock paired-device list on every page.
        // Its task query and bulk copies execute RTOS RAM code and NEON.
        native_services::enable_rtos_ram_exec(&d);
        native_services::enable_neon(&d);
        for f in [
            0x53b83c, 0x539c68, 0x535590, 0x534be0, 0x535500, 0x535470, 0x5353e0,
        ] {
            d.run(f, 0, &[]);
        }
        let ui = d.get(0xa0d9_1248) + 30 * 112;
        assert_eq!(d.get(0xa069_cde0), 60);
        for (task, size, entry) in [(ui, 0x6004, 0x361ff4), (ui - 112, 0x1000, 0x234b7c)] {
            assert_eq!(d.get(task + 76), B + entry);
            assert_eq!(d.get(task + 84), size);
        }
        // Fixture scheduler, compact-panel strap, idle accelerators and inactive
        // scan interrupts. The display routines run in full against mapped RAM.
        d.put(UI_TCB, ui);
        // Covers FRAMES[0], FRAMES[1] and SERVICE_SLOT. Scenarios run without
        // the MMU, so give the second window the same memory explicitly.
        // SAFETY: an all-zero byte array is valid.
        let mut dram: Box<Dram> = unsafe { Box::new_zeroed().assume_init() };
        d.map_host(FB_WINDOW, &mut dram.0, 3);
        if !STOCK_WINDOW_ONLY.get() {
            d.map_host(WC_WINDOW, &mut dram.0[..0x40_0000], 3);
        }
        d.map(0x9c05_6000, 0x1000, 1);
        d.map(0x9c10_0000, 0x20000, 1);
        d.map(0x9c20_0000, 0x4000, 3);
        d.put(IDLE, 0x505);
        d.put(DMA, 0x8080);
        d.run(0x313e2c, 0, &[]);
        assert_eq!(d.get(0xa000_96e0), 1);
        d.run(0x22ef94, 0x22f0bc, &[]);
        d.put(OUT + 0x310, 1);
        d.put(OUT + 0x308, 840 | (480 << 16));
        assert_eq!(d.run(0x22c844, 0, &[OUT + 0x300]), 1);
        assert_eq!(d.get(0xa031_de2c), 0xa031_da5c);
        for (i, buf) in FRAMES.iter().enumerate() {
            assert_eq!(d.get(DESC_BASE + i as u32 * 8), *buf);
        }
        assert_eq!(d.run(0x1d1c68, 0, &[]), 0xa018_b218);
        // Fixture window manager state with a single Home root (logical ID 43).
        d.put(WM_DEPTH, 1);
        d.put(WM_STACK_BASE, ROOT);
        d.put(HOME_ROOT_PTR, ROOT);
        d.write(WINDOW + 13, &[1]);
        d.put(TOP, 43);
        assert_eq!(d.run(STOCK_WINDOW, 0, &[]), 43);
        // Deliberately verify optional dimmer and EQ/subwoofer service bindings remain
        // uninitialized/unavailable in the base fixture (never invent hardware state).
        assert_eq!(d.bytes(PIC_BOOT_DONE, 1)[0], 0);
        assert_eq!(d.bytes(LIGHT_CTX + 0x19, 1)[0], 0);
        assert_eq!(d.get(LIGHT_CTX + 0xc8) & 0xffff, 0);
        assert_eq!(d.bytes(SOUND_RING_IDX, 1)[0], 0);
        assert_eq!(d.bytes(SOUND_RING_BASE, 1)[0], 0);
        assert_eq!(d.run(STOCK_SPEAKER_MODE, 0, &[]), 0);
        assert_eq!(d.run(STOCK_EQ_PRESET, 0, &[]), 0);
        assert_eq!(d.run(STOCK_SUB_ENABLED, 0, &[]), 0);
        Self { d, state, ui, _dram: dram }
    }

    fn init(image: &[u8], state: u32) -> Self {
        let d = Self::boot_raw(image, true);
        assert_eq!(
            d.get(HEAP_BRK),
            RESERVED_END,
            "avh_construct must make one exact early stock_morecore reservation to RESERVED_END ({RESERVED_END:#x})"
        );
        assert_eq!(d.get(state), COOKIE_VAL);
        assert_eq!(d.get(FLOOR), GUARD);
        assert_eq!(d.get(state + 4 * ARENA), 0, "state.arena must stay NULL until OPEN");
        assert!(
            d.bytes(STACK_TOP, ARENA_BYTES as usize)
                .iter()
                .all(|&v| v == 0x5a),
            "avh_construct touched reserved arena before OPEN"
        );
        Self::finish_board_init(d, state)
    }

    fn assert_arena_pristine(&self, context: &str) {
        assert!(
            self.d
                .bytes(STACK_TOP, ARENA_BYTES as usize)
                .iter()
                .all(|&v| v == 0x5a),
            "{context}: reserved arena was modified while Material did not open"
        );
    }

    fn s(&self, index: u32) -> u32 {
        assert!(index < 24, "only first 24 state words are part of the stable layout");
        self.d.get(self.state + 4 * index)
    }

    fn set_s(&self, index: u32, value: u32) {
        assert!(index < 24, "only first 24 state words are part of the stable layout");
        self.d.put(self.state + 4 * index, value);
    }

    fn task_sp_for(&self, task: u32) -> u32 {
        let size = self.d.get(task + 84);
        if task == self.ui {
            assert_eq!(size, 0x6004, "unexpected Task 31 stack size");
        } else {
            assert_eq!(task, self.ui - 112, "unexpected task TCB {task:#x}");
            assert_eq!(size, 0x1000, "unexpected Task 30 stack size");
        }
        (self.d.get(task + 88) + size - 256) & !7
    }

    /// Standard calls default to synchronous UI Task 31 (0x6004 stack), matching
    /// the stock 0x20333154 synchronous wrapper dispatch path.
    fn ui_task_sp(&self) -> (u32, u32) {
        (self.ui, self.task_sp_for(self.ui))
    }

    fn call_on_task(&self, task: u32, off: u32, until: u32, args: &[u32]) -> u32 {
        let d = &self.d;
        let sp = self.task_sp_for(task);
        let stack_base = d.get(task + 88);
        let bottom_sentinel = if task == self.ui - 112 {
            let v = d.get(stack_base);
            d.put(stack_base, 0x5a5a_a5a5);
            Some(v)
        } else {
            None
        };
        d.put(UI_TCB, task);
        assert_eq!(d.get(UI_TCB), task, "active task identity mismatch at entry");
        d.set(SP, sp);
        for (i, v) in args.iter().enumerate() {
            d.set(R0 + i as i32, *v);
        }
        let result = d.go(B + off, B + until);
        if until == off + 4 {
            assert_eq!(d.reg(SP), sp, "SP not restored for task {task:#x} at {off:#x}");
            assert_eq!(d.get(UI_TCB), task, "active task identity drifted during call");
        }
        if let Some(orig) = bottom_sentinel {
            assert_eq!(
                d.get(stack_base),
                0x5a5a_a5a5,
                "synthetic Task 30 4 KiB stack overflowed at {off:#x}"
            );
            d.put(stack_base, orig);
        }
        d.put(UI_TCB, self.ui);
        result
    }

    fn call(&self, off: u32, until: u32, args: &[u32]) -> u32 {
        self.call_on_task(self.ui, off, until, args)
    }

    fn tick(&self, ms: u32) {
        self.d.put(TICK_MS, ms);
        self.call(DRAIN, DRAIN + 4, &[]);
    }

    // avh_call(application, &request) receives the live Task 31 payload
    // before switching stacks. Capture it while the caller still owns it.
    fn sample_payload(&self, avh_call: u32, op: u32, len: usize, ms: u32) -> Vec<u8> {
        let mut samples = Vec::new();
        self.d.with_code_hook(
            avh_call,
            avh_call,
            |_| {
                let request = self.d.reg(R0 + 1);
                if self.d.get(request) == op {
                    samples.push(self.d.bytes(self.d.get(request + 16), len));
                }
            },
            || self.tick(ms),
        );
        assert_eq!(
            samples.len(),
            1,
            "expected one controller request {op} at {ms}"
        );
        samples.pop().unwrap()
    }

    fn start(&self) {
        let brk_before = self.d.get(HEAP_BRK);
        self.tick(1000);
        self.tick(2999);
        assert_eq!(self.s(FOCUS), 0);
        assert_eq!(self.s(ARENA), 0);
        self.assert_arena_pristine("before grace expiry");
        let mut alloc_calls = 0u32;
        let mut morecore_calls = 0u32;
        let d = &self.d;
        d.with_code_hook(
            B + STOCK_MALLOC,
            B + STOCK_MALLOC,
            |_| alloc_calls += 1,
            || {
                d.with_code_hook(
                    B + STOCK_MORECORE,
                    B + STOCK_MORECORE,
                    |_| morecore_calls += 1,
                    || self.tick(3000),
                );
            },
        );
        assert_eq!(alloc_calls, 0, "Material called stock_malloc at OPEN");
        assert_eq!(morecore_calls, 0, "Material called stock_morecore at OPEN");
        assert_eq!(
            self.d.get(HEAP_BRK),
            brk_before,
            "Material moved stock brk during OPEN instead of using early reservation"
        );
        assert_ne!(self.s(FOCUS), 0);
        assert_ne!(self.s(FRAME), 0);
        assert_eq!(self.s(VISIBLE), 0);
        assert_eq!(self.s(DIRTY), 1);
        assert_eq!(self.d.get(0xa018_b18c), 1);
        assert_eq!(self.s(ARENA), STACK_TOP);
        assert_eq!(self.s(SURFACE), STACK_TOP);
    }

    // Execute the stock touch producer (0x325af0 -> 0x319f4c) up to queue
    // submission and supply the resulting 16-byte message at dequeue.
    // Valid calibrated ranges per docs/NATIVE-TOUCH.md:
    //   compact (strap bit 20 clear): x in 21..=819 (raw 1..=799 + 20), y in 1..=479
    //   wide    (strap bit 20 set):   x in  0..=839 (raw 0..=839),      y in 1..=479
    // Use write_msg() / dispatch_raw_swallowed() for malformed or out-of-bounds inputs.
    fn produce(&self, kind: u32, x: u32, y: u32) {
        let d = &self.d;
        let compact = (d.get(STRAP_REG) & (1 << 20)) == 0;
        let raw_x = if compact {
            assert!(
                kind <= 1 && (21..=819).contains(&x) && (1..=479).contains(&y),
                "compact produce expects kind<=1, x in 21..=819, y in 1..=479; got ({kind}, {x}, {y})"
            );
            x - 20
        } else {
            assert!(
                kind <= 1 && (0..=839).contains(&x) && (1..=479).contains(&y),
                "wide produce expects kind<=1, x in 0..=839, y in 1..=479; got ({kind}, {x}, {y})"
            );
            x
        };
        d.put(OUT, raw_x << 16);
        d.put(OUT + 4, y);
        let p = d.run(0x325af0, 0x319f4c, &[1 - kind, 0, OUT]);
        for (i, value) in [kind, 0, x, y].into_iter().enumerate() {
            assert_eq!(d.get(p + 4 * i as u32), value);
        }
        d.write(MSG, &d.bytes(p, 16));
    }

    #[allow(dead_code)]
    fn stsmng_disp_base(&self) -> u32 {
        if (self.d.bytes(STSMNG_DISP_SEL, 1)[0] & 0xf0) != 0 {
            STSMNG_DISP_BASE0
        } else {
            STSMNG_DISP_BASE0 + STSMNG_DISP_STRIDE
        }
    }

    fn write_msg(&self, kind: u32, target: u32, x: u32, y: u32) {
        for (i, value) in [kind, target, x, y].into_iter().enumerate() {
            self.d.put(MSG + 4 * i as u32, value);
        }
    }

    fn dispatch_swallowed(&self, ms: u32, kind: u32, x: u32, y: u32) {
        self.produce(kind, x, y);
        self.d.put(TICK_MS, ms);
        assert_eq!(self.call(DISPATCH, DISPATCH + 4, &[0, MSG]), 0);
    }

    fn dispatch_raw_swallowed(&self, ms: u32, kind: u32, x: u32, y: u32) {
        self.write_msg(kind, 0, x, y);
        self.d.put(TICK_MS, ms);
        assert_eq!(self.call(DISPATCH, DISPATCH + 4, &[0, MSG]), 0);
    }

    fn touch(&self, ms: u32, kind: u32, x: u32, y: u32) {
        self.dispatch_swallowed(ms, kind, x, y);
        self.tick(ms);
    }

    fn forward_ctx(&self, ctx: u32, kind: u32) {
        self.d.put(MSG, kind);
        self.call(DISPATCH, ORIGINAL_DISPATCH, &[ctx, MSG]);
        assert_eq!(self.d.reg(R0), ctx);
        assert_eq!(self.d.reg(R0 + 1), MSG);
        assert_eq!(self.d.reg(LR), B + DISPATCH + 4);
    }

    fn forward(&self, kind: u32) {
        self.forward_ctx(0, kind);
    }

    // Run the actual key producer up to its queue call, then deliver the
    // message at the patched Task 31 dispatcher. Stop before stock processes
    // it, so each test can supply an independent (possibly delayed) result.
    fn forward_key(&self, kind: u32, key: u32, held_ms: u32) {
        assert!(matches!(kind, 5 | 6));
        let p = self.d.run(0x3259d8, 0x319f4c, &[u32::from(kind == 5), held_ms, key, 0]);
        let msg = self.d.bytes(p, 16);
        self.d.write(MSG, &msg);
        self.forward(kind);
        assert_eq!(self.d.bytes(MSG, 16), msg);
        for (i, v) in [kind, 0, key, held_ms].into_iter().enumerate() {
            assert_eq!(read_u32(&msg, i * 4), v);
        }
    }

    fn stock_key(&self, key: u32, held_ms: u32) {
        self.forward_key(5, key, held_ms);
    }

    fn tap(&self, ms: u32, x: u32, y: u32) {
        self.touch(ms, 0, x, y);
        self.touch(ms + 60, 1, x, y);
        assert_eq!(self.s(DIRTY), 1, "tap ({x},{y}) on page {}", self.s(PAGE));
    }

    fn present_on_task(&self, task: u32, site: usize, material: bool) -> Vec<u8> {
        let d = &self.d;
        let slot = d.get(BACK_SLOT);
        let old = FRAMES[1 - slot as usize];
        let buffer = FRAMES[slot as usize];
        let front = d.bytes(old, PIXELS);
        d.write(buffer, &vec![0x55; PIXELS]);
        d.put(PENDING, 1);
        let pc = PRESENT[site];
        // The ordinary 17 ms tick reaches site 0 through the real dispatcher.
        // Site 1 (rectangle submission) and synthetic stack stress enter at the BL.
        let result = if task == self.ui && site == 0 {
            self.present_via_stock_wrapper()
        } else {
            self.call_on_task(task, pc, pc + 4, &[0])
        };
        assert_eq!(result, 1);
        assert_eq!(d.get(FRONT_SLOT), slot);
        assert_eq!(d.get(BACK_SLOT), 1 - slot);
        assert_eq!(d.get(0xa031_da5c + 28), 1 - slot);
        assert_eq!(d.get(PENDING), 0);
        assert_eq!(self.s(VISIBLE), u32::from(material));
        assert!(d.bytes(old, PIXELS) == front, "wrote into the active buffer");
        let mut screen = d.bytes(buffer, PIXELS);
        if material {
            assert_eq!(self.s(DIRTY), 0);
            for p in screen.chunks_exact_mut(4) {
                p.swap(0, 2);
                assert_eq!(p[3], 255);
            }
            assert!(
                screen == d.bytes(self.s(SURFACE), PIXELS),
                "converted scanout differs from Rust pixels"
            );
        } else {
            assert!(screen.iter().all(|&v| v == 0x55), "touched stock screen");
        }
        screen
    }

    /// Standard presentation on synchronous UI Task 31 stack (0x6004 B).
    fn present_pioneer_home(&self, site: usize) -> Vec<u8> {
        const PILL_X: usize = 462;
        const PILL_Y: usize = 368;
        const PILL_W: usize = 114;
        const PILL_H: usize = 88;
        let d = &self.d;
        let slot = d.get(BACK_SLOT);
        let old = FRAMES[1 - slot as usize];
        let buffer = FRAMES[slot as usize];
        let front = d.bytes(old, PIXELS);
        d.write(buffer, &vec![0x55; PIXELS]);
        d.put(PENDING, 1);
        let pc = PRESENT[site];
        let result = if site == 0 {
            self.present_via_stock_wrapper()
        } else {
            self.call_on_task(self.ui, pc, pc + 4, &[0])
        };
        assert_eq!(result, 1);
        assert_eq!(d.get(FRONT_SLOT), slot);
        assert_eq!(d.get(BACK_SLOT), 1 - slot);
        assert_eq!(d.get(0xa031_da5c + 28), 1 - slot);
        assert_eq!(d.get(PENDING), 0);
        assert_eq!(self.s(VISIBLE), 0);
        assert!(d.bytes(old, PIXELS) == front, "wrote into the active buffer");
        let screen = d.bytes(buffer, PIXELS);
        let mut pill_drawn = 0usize;
        for y in 0..480usize {
            for x in 0..840usize {
                let off = (y * 840 + x) * 4;
                let px = &screen[off..off + 4];
                let in_pill = x >= PILL_X && x < PILL_X + PILL_W && y >= PILL_Y && y < PILL_Y + PILL_H;
                if in_pill {
                    if px != [0x55; 4] {
                        pill_drawn += 1;
                    }
                } else {
                    assert_eq!(
                        px,
                        &[0x55; 4],
                        "Pioneer return pill wrote outside its bounds at ({x},{y})"
                    );
                }
            }
        }
        assert!(
            pill_drawn > PILL_W * PILL_H * 3 / 4,
            "Pioneer return pill did not render inside expected rect ({pill_drawn} px)"
        );
        screen
    }

    fn present(&self, site: usize, material: bool) -> Vec<u8> {
        self.present_on_task(self.ui, site, material)
    }

    /// Synthetic Task 30 (0x234b7c, 4 KiB stack) stock-stack stress presentation.
    fn present_task30(&self, site: usize, material: bool) -> Vec<u8> {
        self.present_on_task(self.ui - 112, site, material)
    }

    /// True synchronous Task 31 dispatch through stock 17 ms tick wrapper:
    /// 0x203317ac -> 0x20333154 (blx [r0]) -> 0x203327f8 -> 0x2032cc00 -> 0x2032ce14.
    /// Uses intact stock text and static µITRON semaphore 1 without modifying ROM or protections.
    fn present_via_stock_wrapper(&self) -> u32 {
        let d = &self.d;
        let orig_sem = d.get(STOCK_GFX_SEM);
        d.put(STOCK_GFX_SEM, 1);
        let sp = self.task_sp_for(self.ui);
        d.put(UI_TCB, self.ui);
        assert_eq!(d.get(UI_TCB), self.ui);
        d.set(SP, sp);
        d.set(LR, STOP);
        d.set(R0, 0);

        // Stop at each boundary so failures propagate through the scenario
        // runner, and check the present return value before stock replaces it.
        d.go(B + STOCK_GFX_WRAP_TICK, B + STOCK_GFX_DISPATCH);
        assert_eq!(d.get(UI_TCB), self.ui, "0x20333154 ran outside Task 31");
        assert_eq!(d.get(d.reg(R0)), 0x2033_27f8, "unexpected graphics tick handler");
        let mut hit_present0 = 0;
        let mut task_at_present = 0;
        let pc = B + PRESENT[0];
        let (present_rc, rc) = d.with_code_hook(
            pc,
            pc,
            |_| {
                task_at_present = d.get(UI_TCB);
                hit_present0 += 1;
            },
            || {
                let result = d.go(B + STOCK_GFX_DISPATCH, pc + 4);
                (result, d.go(pc + 4, STOP))
            },
        );
        d.put(STOCK_GFX_SEM, orig_sem);
        assert_eq!(rc, 0, "stock wrapper 0x203317ac returned non-zero {rc:#x}");
        assert_eq!(d.reg(SP), sp, "Task 31 SP not restored across 0x203317ac wrapper");
        assert_eq!(d.get(UI_TCB), self.ui);
        assert_eq!(hit_present0, 1, "did not reach PRESENT[0] via 0x203317ac -> 0x20333154");
        assert_eq!(task_at_present, self.ui, "PRESENT[0] ran outside Task 31");
        present_rc
    }

    /// Execute `avh_present` at `PRESENT[site]` and invoke `on_hit` right before
    /// the `hit_index`-th (1-based) call to `stock_window` (`0x325dc8`).
    fn present_at_window_hit<F>(&self, site: usize, hit_index: usize, stock_back: &[u8], on_hit: F) -> u32
    where
        F: FnOnce(&Self, u32),
    {
        assert!(hit_index >= 1);
        assert_eq!(stock_back.len(), PIXELS);
        let d = &self.d;
        let slot = d.get(BACK_SLOT);
        let buffer = FRAMES[slot as usize];
        d.write(buffer, stock_back);
        d.put(PENDING, 1);

        let pc = PRESENT[site];
        let (task, sp) = self.ui_task_sp();
        d.put(UI_TCB, task);
        assert_eq!(d.get(UI_TCB), task);
        d.set(SP, sp);
        d.set(R0, 0);

        let sw = B + STOCK_WINDOW;
        let mut hits = 0usize;
        let mut callback = Some(on_hit);
        let result = d.with_code_hook(
            sw,
            sw,
            |addr| {
                assert_eq!(addr, sw);
                hits += 1;
                if hits == hit_index {
                    callback.take().unwrap()(self, buffer);
                }
            },
            || d.go(B + pc, B + pc + 4),
        );
        assert!(
            callback.is_none(),
            "stock_window ({sw:#x}) hit {hits} time(s), expected at least {hit_index}"
        );
        assert_eq!(d.reg(SP), sp, "Task 31 SP drifted during mid-frame test");
        assert_eq!(d.get(UI_TCB), task);
        d.put(UI_TCB, self.ui);
        result
    }

    fn release(&self, ms: u32) {
        self.d.put(TOP, 17);
        self.tick(ms);
        assert_eq!(self.s(FOCUS), 0);
        assert_eq!(self.s(PRESSED), 0);
        assert_eq!(self.s(SURFACE), 0);
        self.d.put(TOP, 43);
    }

    fn check_uninitialized_bindings_untouched(&self) {
        assert_eq!(
            self.d.bytes(PIC_BOOT_DONE, 1)[0],
            0,
            "base fixture dimmer PIC_BOOT_DONE unexpectedly mutated"
        );
        assert_eq!(
            self.d.bytes(LIGHT_CTX + 0x19, 1)[0],
            0,
            "base fixture dimmer context unexpectedly mutated"
        );
        assert_eq!(
            self.d.bytes(SOUND_RING_BASE, 1)[0],
            0,
            "audio command enqueued despite uninitialized stock audio state"
        );
    }

    fn check_stack(&self) -> usize {
        assert_eq!(self.d.get(FLOOR), GUARD);
        let n = 49152 - 4;
        let bytes = self.d.bytes(FLOOR + 4, n);
        let used = n - bytes.iter().take_while(|&&x| x == 0xa5).count();
        assert!(used > 1024 && used < 40960, "unexpected stack usage {used}");
        assert!(
            self.s(PEAK) > PIXELS as u32 && self.s(PEAK) <= ARENA_BYTES,
            "unexpected arena peak {} (arena limit {ARENA_BYTES})",
            self.s(PEAK)
        );
        used
    }
}

fn interactions(image: &[u8], state: u32, dir: &Path) -> String {
    let b = Board::init(image, state);
    b.start();
    let home = b.present(0, true);
    assert_eq!(&home[3356..3360], &[17, 19, 24, 255]);
    assert_eq!(b.s(PAGE), 0);
    // Validate true synchronous Task 31 dispatch through stock wrapper 0x203317ac -> 0x20333154
    // and retain distinct synthetic Task 30 4 KiB stock-stack stress across both present sites.
    assert!(b.present(0, true) == home);
    assert!(b.present_task30(0, true) == home);
    assert!(b.present_task30(1, true) == home);
    fs::write(dir.join("home.rgba"), &home).unwrap();

    // Timers, hardware keys, non-zero context and explicitly addressed events go back to stock.
    for kind in [20, 5, 6, 21] {
        b.forward(kind);
    }
    b.forward_ctx(1, 0);
    b.d.put(MSG + 4, 0x111);
    b.forward(0);
    b.d.put(MSG + 4, 0);

    b.tap(3200, 44, 144);
    let eq = b.present(1, true);
    assert_eq!(b.s(PAGE), 1);
    assert!(home != eq);
    let rev = b.s(REVISION);
    let sound = b.s(SOUND);
    b.touch(3400, 0, 128, 141);
    b.touch(3450, 0, 128, 110); // repeated contact from the stock producer
    assert_eq!(b.s(REVISION), rev);
    b.touch(3490, 1, 128, 110);
    assert_ne!(b.s(REVISION), rev);
    assert_ne!(b.s(SOUND), sound);
    let changed = b.present(0, true);
    assert!(changed != eq);
    fs::write(dir.join("equalizer.rgba"), changed).unwrap();

    let rev = b.s(REVISION);
    b.touch(3600, 0, 128, 141);
    b.touch(3640, 0, 128, 210);
    b.release(3650);
    b.d.put(TOP, 17);
    b.present(1, false);
    b.touch(3700, 1, 128, 210); // old UP cannot activate another window
    b.forward(0);
    b.d.put(TOP, 43);
    b.tick(3800);
    b.tick(5800);
    b.present(0, true);
    assert_eq!(b.s(REVISION), rev);

    b.tap(6100, 44, 51);
    b.present(1, true);
    assert_eq!(b.s(PAGE), 0);

    // Pioneer mode persists across idle drains and ordinary hardware keys,
    // stays clean on collapsed Factory Home, renders the Material UI return
    // button only inside the expanded AV menu, hides it on Camera, and supports
    // both touchscreen AV-menu button and long-press physical HOME return.
    const AV_MENU_OPEN: u32 = 0xa058_5d5c;
    const AV_MENU_ALPHA: u32 = 0xa053_26e0;
    let old_focus = b.s(FOCUS);
    b.touch(6300, 0, 545, 42);
    b.touch(6380, 1, 545, 42);
    assert_eq!(
        (b.s(DISABLED), b.s(FOCUS), b.s(VISIBLE), b.s(SURFACE)),
        (0, 0, 0, 0)
    );
    // Collapsed Factory Home: no pill drawn, and AV-menu coordinates pass through.
    b.d.put(AV_MENU_OPEN, 0);
    b.d.put(AV_MENU_ALPHA, 0);
    b.present(0, false);
    b.write_msg(0, 0, 519, 412);
    b.forward(0);
    assert_eq!(b.s(FOCUS), 0);
    // Expanded Factory AV menu: Material UI button renders inside the AV grid.
    b.d.put(AV_MENU_OPEN, 1);
    b.d.put(AV_MENU_ALPHA, 0xff);
    b.present_pioneer_home(0);
    b.tick(20000);
    b.present_pioneer_home(1);
    // Factory Home is often still drawing when it presents. The button must
    // wait for the accelerator instead of silently skipping the frame.
    b.d.put(IDLE, 0);
    let mut polls = 0;
    b.d.with_code_hook(
        0x2033_4d18,
        0x2033_4d18,
        |_| {
            polls += 1;
            if polls == 3 {
                b.d.put(IDLE, 0x505);
            }
        },
        || {
            b.present_pioneer_home(0);
        },
    );
    assert!(polls >= 3, "the button did not wait for a busy accelerator");
    b.write_msg(5, 0, 13, 0);
    b.forward(5);
    b.forward(0);
    b.tick(20020);
    assert_eq!(b.s(FOCUS), 0);
    // Camera owns the screen: no pill drawn, and HOME / pill coordinates pass to stock.
    b.d.put(TOP, 17);
    b.present(0, false);
    b.write_msg(5, 0, 14, 0);
    b.forward(5);
    b.write_msg(0, 0, 519, 412);
    b.forward(0);
    b.tick(20040);
    assert_eq!(b.s(FOCUS), 0);
    b.d.put(TOP, 43);
    b.tick(20060);
    assert_eq!(b.s(FOCUS), 0);
    // A logical Home may still be behind an active call or a lockout.
    b.d.write(STSMNG_DISP_SEL, &[0x10]);
    for (address, blocked) in [
        (STSMNG_DISP_BASE0, 7),
        (STSMNG_DISP_BASE0 + 0x1c9d2, 2),
        (STSMNG_COMMON + 0x8d6, 1),
        (STSMNG_DISP_BASE0 + 0x1c41f, 1),
    ] {
        b.d.write(address, &[blocked]);
        b.forward_key(5, 14, 0);
        b.write_msg(0, 0, 519, 412);
        b.forward(0);
        b.tick(20061);
        assert_eq!(b.s(FOCUS), 0);
        b.d.write(address, &[0]);
    }
    // A transient overlay between a pill DOWN and UP cancels the gesture.
    b.dispatch_swallowed(20062, 0, 519, 412);
    b.d.put(TOP, 17);
    b.tick(20063);
    b.d.put(TOP, 43);
    b.dispatch_swallowed(20064, 1, 519, 412);
    b.tick(20064);
    assert_eq!(b.s(FOCUS), 0);
    b.d.write(STSMNG_DISP_SEL, &[0]);
    // Tapping the touchscreen Material UI button inside the expanded AV menu returns immediately.
    b.dispatch_swallowed(20070, 0, 519, 412);
    b.dispatch_swallowed(20075, 1, 519, 412);
    b.tick(20075);
    assert_ne!(b.s(FOCUS), 0);
    assert_ne!(b.s(FOCUS), old_focus);
    assert_eq!((b.s(DISABLED), b.s(PAGE)), (0, 0));
    b.present(1, true);
    // Enter Pioneer mode a second time: short HOME passes through to Pioneer
    // so navigating Pioneer Home/AV does not bounce back; long-press HOME (>=1s)
    // returns cleanly to Material even with the AV menu collapsed.
    let mid_focus = b.s(FOCUS);
    b.touch(20076, 0, 545, 42);
    b.touch(20078, 1, 545, 42);
    assert_eq!(b.s(FOCUS), 0);
    b.d.put(AV_MENU_OPEN, 0);
    b.d.put(AV_MENU_ALPHA, 0);
    b.present(0, false);
    b.forward_key(5, 14, 0);
    b.tick(20079);
    assert_eq!(b.s(FOCUS), 0);
    b.dispatch_raw_swallowed(20080, 5, 14, 1000);
    b.tick(20080);
    assert_ne!(b.s(FOCUS), 0);
    assert_ne!(b.s(FOCUS), mid_focus);
    assert_eq!((b.s(DISABLED), b.s(PAGE)), (0, 0));
    b.present(1, true);
    b.write_msg(5, 0, 14, 0);
    b.forward(5);
    b.check_uninitialized_bindings_untouched();
    format!(
        "Home, synchronous Task 31 (0x20333154), both display calls and synthetic Task 30 (4 KiB), physical-coordinate EQ edit, interrupted drag, camera ID, reversible Pioneer mode with touchscreen Material UI pill and hardware HOME return. Stack high water {} bytes, arena peak {} bytes.",
        b.check_stack(),
        b.s(PEAK)
    )
}

fn settings(image: &[u8], state: u32, dir: &Path) -> String {
    let b = Board::init(image, state);
    b.start();
    let home = b.present(0, true);
    let mut seen = BTreeSet::new();
    seen.insert(home);
    let mut ms = 3300;
    for (page, name, x, y) in [
        (2, "subwoofer", 44, 237),
        (3, "display", 44, 330),
        (4, "settings", 44, 423),
        (4, "spatial", 644, 116),
        (4, "atmos", 284, 126),
    ] {
        b.tap(ms, x, y);
        ms += 200;
        assert_eq!(b.s(PAGE), page, "{name}");
        let capture = b.present(1, true);
        assert!(seen.insert(capture.clone()), "duplicate capture for {name}");
        fs::write(dir.join(format!("{name}.rgba")), capture).unwrap();
    }
    assert_eq!(b.s(DETAIL), 8);
    b.tap(ms, 132, 39); // Back to Spatial
    b.present(0, true);
    b.tap(ms + 200, 644, 126); // JOC render
    assert_eq!((b.s(PAGE), b.s(DETAIL)), (4, 9));
    assert!(seen.insert(b.present(1, true)));
    b.check_uninitialized_bindings_untouched();
    format!(
        "Subwoofer, display, settings, spatial, Atmos and JOC render pages through compact link. Stack high water {} bytes, arena peak {} bytes.",
        b.check_stack(),
        b.s(PEAK)
    )
}

fn hardware_volume(image: &[u8], state: u32, avh_call: u32) -> String {
    let b = Board::init(image, state);
    let d = &b.d;
    d.write(STSMNG_DISP_SEL, &[0x10]);
    d.write(STSMNG_DISP_BASE0, &[1]);
    let level = STSMNG_DISP_BASE0 + 0x28;
    let mute = STSMNG_DISP_BASE0 + 0x1c492;
    d.write(level, &[18]);
    d.write(mute, &[1]);
    b.start();
    b.present(0, true);
    let focus = b.s(FOCUS);
    let mut writes = 0;
    let mut reports = Vec::new();
    d.with_code_hook(0x2038_4660, 0x2038_4660, |_| writes += 1, || {
        d.with_code_hook(avh_call, avh_call, |_| {
            let r = d.reg(R0 + 1);
            if d.get(r) == 107 { // VOLUME
                reports.push(d.get(r + 8) & 0xff_ffff);
            }
        }, || {
            b.tick(3100);
            let home = b.present(1, true);
            b.forward_key(5, 4, 0);
            b.tick(3105); // Key alone cannot confirm any level change.
            assert_eq!(b.s(DIRTY), 0);
            for (i, (kind, key, held, vol, mode)) in [
                (5, 4, 125, 19, 1),
                (6, 4, 250, 20, 1),
                (5, 62, 0, 20, 2),
                (6, 5, 125, 20, 3),
                (5, 15, 0, 21, 1),
                (5, 16, 0, 20, 1),
                (5, 3, 0, 19, 1),
            ].into_iter().enumerate() {
                b.forward_key(kind, key, held);
                d.write(level, &[vol]);
                d.write(mute, &[mode]);
                b.tick(3110 + i as u32 * 5);
                assert_eq!(b.s(DIRTY), 1, "key {key}, kind {kind}");
            }
            assert!(b.present(0, true) != home);
            d.write(level, &[0]); // Asynchronous readback, no key or OSD.
            b.tick(3200);
            assert!(b.present(1, true) != home);
            b.tick(4400);
            assert!(b.present(0, true) == home, "hardware HUD did not expire");
        });
    });
    assert_eq!(writes, 0, "hardware reports echoed as amplifier commands");
    assert_eq!(reports, [
        0x0112, 0x10113, 0x10114, 0x10214, 0x10314,
        0x10115, 0x10114, 0x10113, 0x10100, 0x0100,
    ]);
    assert_eq!((b.s(FOCUS), b.s(DISABLED)), (focus, 0));
    b.check_stack();
    "Stock key down/repeat/release, mute, ATT, rotary and asynchronous zero volume updated the transient HUD without command echo.".into()
}

// Exercise the real logical layers used by owner_continuity. The other
// scenarios use a synthetic, single-window stack in category 13.
fn volume_osd(image: &[u8], state: u32, avh_call: u32) -> String {
    for (win, flag, object, mode, priority) in [
        (31, 0xa055_7b60, 0xa055_7b70, 1, 17),
        (24, 0xa055_7b50, 0xa055_7b54, 2, 16),
    ] {
        let b = Board::init(image, state);
        let d = &b.d;
        let layer = |cat: u32, id: Option<u32>| {
            d.write(WINDOW + cat, &[u8::from(id.is_some())]);
            d.put(WINDOW + 0x44 + cat * 64, id.unwrap_or(0));
        };
        layer(13, None);
        layer(7, Some(43));
        d.write(STSMNG_DISP_SEL, &[0x10]);
        d.write(STSMNG_DISP_BASE0, &[1]);
        d.write(STSMNG_DISP_BASE0 + 0x28, &[18]);
        d.write(STSMNG_DISP_BASE0 + 0x1c492, &[1]);
        b.start();
        b.present(0, true);
        b.tick(3100);
        let home = b.present(1, true);
        let focus = b.s(FOCUS);
        let retained = || {
            assert_ne!(focus, 0);
            assert_eq!(
                (b.s(FOCUS), b.s(VISIBLE), b.s(LOST), b.s(DISABLED)),
                (focus, 1, 0, 0)
            );
            assert_eq!(b.s(PAGE), 0);
        };
        let overlay = |show: bool| {
            layer(15, show.then_some(win));
            d.write(flag, &[u8::from(show)]);
            let handle = if show { ROOT + 0x400 } else { 0 };
            d.put(object, handle);
            d.put(WM_DEPTH, if show { 2 } else { 1 });
            d.put(WM_STACK_BASE + 4, handle);
        };
        b.touch(3200, 0, 44, 144);
        assert_eq!((b.s(PRESSED), b.s(CLAIMED)), (1, 1));
        overlay(true);
        d.write(STSMNG_DISP_BASE0 + 0x1c492, &[mode]);
        assert_eq!(d.run(STOCK_WINDOW, 0, &[]), win);
        // A flip can happen before Task 31 sees the OSD. Check the complete
        // scanout on both sides of that drain, including the active-buffer guard.
        assert!(b.present(0, true) == home);
        retained();
        b.tick(3217);
        retained();
        assert_eq!(b.s(PRESSED), 0);
        b.touch(3234, 1, 44, 144);
        assert_eq!(b.s(CLAIMED), 0);
        retained();
        let hud = b.present(1, true);
        assert!(hud != home);
        assert!(
            hud[66 * 840 * 4..] == home[66 * 840 * 4..],
            "HUD displaced Material Home"
        );
        let pixel = |frame: &[u8], x: usize| read_u32(frame, (40 * 840 + x) * 4);
        assert_eq!(pixel(&hud, 270) == pixel(&hud, 520), mode == 2);
        d.write(STSMNG_DISP_BASE0 + 0x28, &[32]);
        let next_mute = if win == 24 { 3 } else { 1 };
        d.write(STSMNG_DISP_BASE0 + 0x1c492, &[next_mute]);
        let tel = b.sample_payload(avh_call, 108, TELEMETRY_BYTES, 4150);
        assert_eq!(&tel[109..111], &[32, next_mute]);
        assert_eq!(&tel[114..116], &[win as u8, if win == 31 { 1 } else { 2 }]);
        let updated = b.present(0, true);
        retained();
        assert!(updated != hud);
        assert_ne!(pixel(&updated, 460), pixel(&updated, 520));
        overlay(false);
        b.tick(4167);
        assert!(
            b.present(1, true) == home,
            "HUD remained after OSD dismissal"
        );
        retained();

        overlay(true);
        b.tick(4200);
        b.present(0, true);
        retained();
        // Priority dialog during a TEL interrupt, or the rear camera. Leave
        // the original OSD flag, handle and logical entry live underneath.
        if priority == 16 {
            d.write(STSMNG_DISP_BASE0, &[7]);
        }
        layer(16, Some(priority));
        d.put(WM_DEPTH, 3);
        d.put(WM_STACK_BASE + 8, ROOT + 0x800);
        b.tick(4217);
        assert_eq!((b.s(FOCUS), b.s(VISIBLE), b.s(DISABLED)), (0, 0, 0));
        b.present(1, false);
        b.check_stack();
    }
    "Volume and Mute/ATT overlays kept full Material scanout, cancelled touches, updated and cleared the HUD, and yielded to camera and TEL priority UI.".into()
}

fn early_stock_touch(image: &[u8], state: u32) -> String {
    const AV_MENU_OPEN: u32 = 0xa058_5d5c;
    const AV_MENU_ALPHA: u32 = 0xa053_26e0;
    // Every early sample must still reach Pioneer unchanged.
    let sample = |b: &Board, ms: u32, kind: u32| {
        b.produce(kind, 240, 240);
        b.d.put(TICK_MS, ms);
        b.forward(kind);
        b.tick(ms);
    };

    // Case A: a tap during the 2000 ms grace period only restarts the wait.
    let b = Board::init(image, state);
    b.tick(1000);
    assert_eq!(b.s(TRACKING), 1);
    sample(&b, 1500, 0);
    sample(&b, 1540, 1);
    assert_eq!((b.s(DISABLED), b.s(FOCUS), b.s(ARENA)), (0, 0, 0));
    b.tick(3539);
    assert_eq!(b.s(FOCUS), 0, "opened before Home was idle for 2000 ms after the tap");
    b.assert_arena_pristine("grace period restarted by a tap");
    b.present(0, false);
    b.tick(3540);
    assert_ne!(b.s(FOCUS), 0, "one tap cancelled automatic opening");
    b.present(1, true);
    assert_eq!((b.s(DISABLED), b.s(VISIBLE)), (0, 1));
    b.check_stack();

    // Case B: a 3000 ms hold is the recovery bypass, including across a clock
    // wrap. Nothing may open under the finger or for the rest of the boot.
    for start in [1500, u32::MAX - 1000] {
        let b = Board::init(image, state);
        b.tick(start.wrapping_sub(500));
        for held in (0..3000).step_by(125) {
            sample(&b, start.wrapping_add(held), 0);
            assert_eq!((b.s(DISABLED), b.s(FOCUS)), (0, 0), "changed after holding {held} ms");
        }
        sample(&b, start.wrapping_add(3000), 0);
        assert_eq!(b.s(DISABLED), 1, "recovery hold did not keep Pioneer");
        sample(&b, start.wrapping_add(3040), 1);
        b.tick(start.wrapping_add(9000));
        b.stock_key(14, 1000);
        b.tick(start.wrapping_add(9100));
        assert_eq!((b.s(FOCUS), b.s(ARENA)), (0, 0));
        assert_eq!(b.d.get(HEAP_BRK), RESERVED_END);
        b.assert_arena_pristine("recovery hold");
        b.present(0, false);
        b.d.put(AV_MENU_OPEN, 1);
        b.d.put(AV_MENU_ALPHA, 0xff);
        b.present(1, false);
    }

    // Case C: separate taps, and contacts whose release was lost, never add
    // up to a hold.
    let b = Board::init(image, state);
    b.tick(1000);
    for i in 0..30 {
        sample(&b, 1200 + i * 200, 0);
        sample(&b, 1260 + i * 200, 1);
    }
    for i in 0..8 {
        sample(&b, 7200 + i * 600, 0);
    }
    assert_eq!((b.s(DISABLED), b.s(FOCUS)), (0, 0));
    b.tick(13400);
    assert_ne!(b.s(FOCUS), 0);

    // Case D: a tap after OPEN but before the first frame withdraws that frame.
    let b = Board::init(image, state);
    b.start();
    assert_ne!(b.s(FOCUS), 0);
    assert_eq!(b.s(VISIBLE), 0);
    for (ms, kind) in [(3050, 0), (3090, 1)] {
        b.produce(kind, 240, 240);
        b.d.put(TICK_MS, ms);
        b.forward(kind);
    }
    // The compositor can run before the next UI pass.
    b.present(0, false);
    assert_eq!(b.s(VISIBLE), 0);
    b.tick(3100);
    assert_eq!((b.s(DISABLED), b.s(FOCUS), b.s(SURFACE)), (0, 0, 0));
    b.present(1, false);
    b.tick(3200);
    b.tick(5199);
    assert_eq!(b.s(FOCUS), 0);
    b.tick(5200);
    assert_ne!(b.s(FOCUS), 0, "a tap before the first frame cancelled opening");
    b.present(0, true);

    // Case E: while an early touch holds Material back, the AV menu button and
    // long HOME open it at once. Without that touch they stay with Pioneer.
    for button in [true, false] {
        let b = Board::init(image, state);
        b.d.put(AV_MENU_OPEN, 1);
        b.d.put(AV_MENU_ALPHA, 0xff);
        b.tick(1000);
        b.present(0, false);
        b.stock_key(14, 1000);
        sample(&b, 1500, 0);
        sample(&b, 1540, 1);
        b.present_pioneer_home(1);
        if button {
            b.dispatch_swallowed(1700, 0, 519, 412);
            b.tick(1700);
            assert_eq!(b.s(FOCUS), 0);
            b.dispatch_swallowed(1760, 1, 519, 412);
        } else {
            b.stock_key(14, 0);
            b.dispatch_raw_swallowed(1760, 5, 14, 1000);
        }
        b.tick(1760);
        assert_ne!(b.s(FOCUS), 0, "return control ignored (button: {button})");
        assert_eq!((b.s(DISABLED), b.s(PAGE)), (0, 0));
        b.present(0, true);
    }

    "Early taps reach Pioneer and restart the 2000 ms wait, the AV menu button and long HOME work meanwhile, and only a 3000 ms hold keeps Pioneer for the boot.".into()
}

fn timeouts_and_clock_wrap(image: &[u8], state: u32) -> String {
    // Case A: 2000ms grace period across u32::MAX millisecond wrap.
    let b = Board::init(image, state);
    let t0 = u32::MAX - 1000;
    b.tick(t0);
    assert_eq!(b.s(ORIGIN), t0);
    assert_eq!(b.s(FOCUS), 0);
    b.tick(t0.wrapping_add(1999));
    assert_eq!(b.s(FOCUS), 0, "opened 1ms early across clock wrap");
    b.tick(t0.wrapping_add(2000));
    assert_ne!(b.s(FOCUS), 0);
    assert_eq!(b.s(DIRTY), 1);
    b.present(0, true);

    // Case B: pressed drag timeout (> 3000ms) across u32::MAX wrap.
    b.tap(t0.wrapping_add(2200), 44, 144);
    b.present(1, true);
    assert_eq!(b.s(PAGE), 1);
    let rev = b.s(REVISION);
    let sound = b.s(SOUND);
    let drag_t = u32::MAX - 500;
    b.touch(drag_t, 0, 128, 141);
    b.touch(drag_t.wrapping_add(40), 0, 128, 110);
    b.present(0, true); // flush drag preview frame so PRESENT_TIMEOUT_MS does not fire first
    assert_eq!(b.s(PRESSED), 1);
    assert_eq!(b.s(LAST), drag_t.wrapping_add(40));
    b.tick(drag_t.wrapping_add(40 + 3000));
    assert_eq!(b.s(PRESSED), 1, "cancelled at exact 3000ms boundary instead of >3000ms");
    b.tick(drag_t.wrapping_add(40 + 3001));
    assert_eq!(b.s(PRESSED), 0, "stale pressed drag did not cancel past 3000ms across wrap");
    b.touch(drag_t.wrapping_add(40 + 3040), 1, 128, 110);
    assert_eq!(b.s(REVISION), rev, "cancelled drag committed on late UP");
    assert_eq!(b.s(SOUND), sound);
    assert_eq!(b.s(DISABLED), 0);
    assert_eq!(b.s(VISIBLE), 1);

    // Case C: present timeout (3000ms) across u32::MAX wrap without present() running.
    let b2 = Board::init(image, state);
    let s0 = u32::MAX - 2500;
    b2.tick(s0);
    let open_t = s0.wrapping_add(2000);
    b2.tick(open_t);
    assert_ne!(b2.s(FOCUS), 0);
    assert_eq!(b2.s(DIRTY), 1);
    b2.tick(open_t.wrapping_add(2999));
    assert_eq!(b2.s(DISABLED), 0, "abandoned 1ms before PRESENT_TIMEOUT_MS");
    assert_ne!(b2.s(FOCUS), 0);
    b2.tick(open_t.wrapping_add(3000));
    assert_eq!(b2.s(DISABLED), 1, "present timeout across wrap did not retire");
    assert_eq!(b2.s(FOCUS), 0);
    assert_eq!(b2.s(VISIBLE), 0);
    assert_eq!(b2.s(DIRTY), 0);
    b2.present(1, false);
    b2.produce(0, 240, 240);
    b2.forward(0);

    // Case D: non-wrapping present timeout after interactive dirty frame.
    let b3 = Board::init(image, state);
    b3.start();
    b3.present(0, true);
    b3.tap(4000, 44, 144);
    assert_eq!(b3.s(DIRTY), 1);
    b3.tick(6999);
    assert_eq!(b3.s(DISABLED), 0);
    b3.tick(7100);
    assert_eq!(b3.s(DISABLED), 1);
    assert_eq!(b3.s(FOCUS), 0);
    assert_eq!(b3.s(VISIBLE), 0);
    b3.present(0, false);

    "Timeouts and u32::MAX clock wrap (grace period, pressed drag cancel, pending present timeout) passed.".into()
}

fn low_memory(image: &[u8], state: u32, meta: PackagedMeta) -> String {
    // Case A (negative headroom boundary): brk = LIMIT - 1 MiB + 1 (0xa14f0000) must retire
    // without touching the reserved arena or calling stock_malloc/stock_morecore.
    let b = Board::init(image, state);
    let over_headroom = HEADROOM_MAX_BRK + 1;
    assert_eq!(over_headroom, 0xa14f_0000);
    b.d.put(HEAP_BRK, over_headroom);
    b.tick(1000);
    b.tick(3000);
    assert_eq!(b.s(DISABLED), 1, "brk above LIMIT - 1 MiB did not retire");
    assert_eq!(b.s(ARENA), 0, "published arena despite < 1 MiB unextended stock heap headroom");
    assert_eq!(b.s(FOCUS), 0);
    assert_eq!(b.s(VISIBLE), 0);
    assert_eq!(b.d.get(HEAP_BRK), over_headroom, "brk mutated despite headroom guard");
    b.assert_arena_pristine("headroom rejection");
    b.present(0, false);
    b.present(1, false);
    b.produce(0, 200, 200);
    b.forward(0);

    // Case B (positive headroom boundary): brk = LIMIT - 1 MiB (0xa14effff) leaves exact 1 MiB
    // unextended stock heap and MUST admit Material Home cleanly with zero allocator calls.
    let b_ok = Board::init(image, state);
    b_ok.d.put(HEAP_BRK, HEADROOM_MAX_BRK);
    b_ok.start();
    assert_eq!(b_ok.s(DISABLED), 0);
    assert_eq!(b_ok.s(ARENA), STACK_TOP);
    assert_eq!(b_ok.d.get(HEAP_BRK), HEADROOM_MAX_BRK);
    b_ok.present(0, true);
    b_ok.check_stack();

    // Case C: brk below RESERVED_END (including STACK_TOP and RESERVED_END - 1) and above LIMIT
    // must all fail reserved() without touching arena or opening.
    for bad_brk in [0u32, STACK_TOP, RESERVED_END - 1, HEAP_LIMIT + 1] {
        let b2 = Board::init(image, state);
        b2.d.put(HEAP_BRK, bad_brk);
        b2.tick(1000);
        b2.tick(3000);
        assert_eq!(b2.s(FOCUS), 0, "opened with invalid brk {bad_brk:#x}");
        assert_eq!(b2.s(ARENA), 0, "published arena with invalid brk {bad_brk:#x}");
        b2.assert_arena_pristine("invalid brk range");
        b2.present(0, false);
        b2.produce(0, 200, 200);
        b2.forward(0);
    }

    // Case D: avh_construct refuses initialization if brk is already preoccupied (non-zero).
    for pre_brk in [0xa11b_0ec8u32, 0xa11c_0000u32] {
        let d = Board::boot_raw(image, false);
        d.put(FLOOR, 0x5a5a_5a5a);
        d.put(HEAP_BRK, pre_brk);
        d.run(meta.ctor - B, 0, &[]);
        assert_eq!(d.get(state), 0, "cookie set despite pre-occupied brk {pre_brk:#x}");
        assert_ne!(d.get(FLOOR), GUARD, "stack guard written despite failed reservation");
        assert_eq!(d.get(HEAP_BRK), pre_brk);
        let b3 = Board::finish_board_init(d, state);
        b3.assert_arena_pristine("pre-occupied brk");
        b3.tick(1000);
        b3.tick(3000);
        assert_eq!(b3.s(COOKIE), 0);
        assert_eq!(b3.s(FOCUS), 0);
        assert_eq!(b3.s(ARENA), 0);
        b3.assert_arena_pristine("pre-occupied brk post-grace");
        b3.present(0, false);
        b3.produce(0, 200, 200);
        b3.forward(0);
    }

    // Case E: Realistic stock newlib allocations (512 KiB resident + 1,612,800 B transient).
    // When both are live at initial grace expiry, brk exceeds LIMIT - 1 MiB -> Material retires
    // cleanly without touching arena or stock canaries.
    let res_size = 512 * 1024u32;
    let tmp_size = PIXELS as u32; // 1,612,800 B
    let canary_head = [0x13u8, 0x37, 0xc0, 0xde, 0x55, 0xaa, 0x42, 0x99];
    let canary_tail = [0xfeu8, 0xed, 0xfa, 0xce, 0x91, 0x82, 0x73, 0x64];
    {
        let br = Board::init(image, state);
        let p_res = br.d.run(STOCK_MALLOC, 0, &[res_size]);
        assert!(p_res >= RESERVED_END && p_res + res_size <= HEAP_LIMIT + 1);
        assert!(br.d.get(HEAP_BRK) <= HEADROOM_MAX_BRK);
        br.d.write(p_res, &canary_head);
        br.d.write(p_res + res_size - 8, &canary_tail);

        let p_tmp = br.d.run(STOCK_MALLOC, 0, &[tmp_size]);
        assert!(p_tmp >= p_res + res_size && p_tmp + tmp_size <= HEAP_LIMIT + 1);
        assert!(
            br.d.get(HEAP_BRK) > HEADROOM_MAX_BRK,
            "expected resident 512 KiB + transient 1,612,800 B to exceed 1 MiB headroom"
        );
        br.d.write(p_tmp, &canary_head);
        br.d.write(p_tmp + tmp_size - 8, &canary_tail);

        let brk_live = br.d.get(HEAP_BRK);
        br.tick(1000);
        br.tick(3000);
        assert_eq!(br.s(DISABLED), 1, "active 512 KiB + 1.6 MB stock load did not block activation");
        assert_eq!(br.s(ARENA), 0);
        assert_eq!(br.s(FOCUS), 0);
        assert_eq!(br.d.get(HEAP_BRK), brk_live);
        br.assert_arena_pristine("transient stock pressure rejection");
        assert_eq!(br.d.bytes(p_res, 8), canary_head);
        assert_eq!(br.d.bytes(p_res + res_size - 8, 8), canary_tail);
        assert_eq!(br.d.bytes(p_tmp, 8), canary_head);
        assert_eq!(br.d.bytes(p_tmp + tmp_size - 8, 8), canary_tail);
    }

    // Case F: Resident 512 KiB + transient 1,612,800 B released before activation via real
    // stock_free trims brk back within 1 MiB headroom -> activation succeeds, and a subsequent
    // 1,612,800 B post-activation stock allocation & free coexists safely with Material Home.
    {
        let br2 = Board::init(image, state);
        let p_res = br2.d.run(STOCK_MALLOC, 0, &[res_size]);
        assert!(p_res >= RESERVED_END && p_res + res_size <= HEAP_LIMIT + 1);
        br2.d.write(p_res, &canary_head);
        br2.d.write(p_res + res_size - 8, &canary_tail);

        let p_tmp = br2.d.run(STOCK_MALLOC, 0, &[tmp_size]);
        assert!(p_tmp >= p_res + res_size && br2.d.get(HEAP_BRK) > HEADROOM_MAX_BRK);
        br2.d.write(p_tmp, &canary_head);
        br2.d.write(p_tmp + tmp_size - 8, &canary_tail);
        br2.d.run(STOCK_FREE, 0, &[p_tmp]);
        let brk_trimmed = br2.d.get(HEAP_BRK);
        assert!(
            brk_trimmed >= RESERVED_END && brk_trimmed <= HEADROOM_MAX_BRK,
            "stock_free did not trim brk ({brk_trimmed:#x}) within 1 MiB headroom"
        );
        assert_eq!(br2.d.bytes(p_res, 8), canary_head);
        assert_eq!(br2.d.bytes(p_res + res_size - 8, 8), canary_tail);

        br2.start();
        assert_eq!(br2.s(ARENA), STACK_TOP);
        assert_eq!(br2.d.get(HEAP_BRK), brk_trimmed);
        br2.present(0, true);
        assert_eq!(br2.d.bytes(p_res, 8), canary_head);
        assert_eq!(br2.d.bytes(p_res + res_size - 8, 8), canary_tail);

        // Post-activation 1,612,800 B stock allocation coexists without overlapping Material arena.
        let p_post = br2.d.run(STOCK_MALLOC, 0, &[tmp_size]);
        assert!(p_post >= RESERVED_END && p_post + tmp_size <= HEAP_LIMIT + 1);
        assert!(p_post >= p_res + res_size);
        br2.d.write(p_post, &canary_head);
        br2.d.write(p_post + tmp_size - 8, &canary_tail);
        let brk_post = br2.d.get(HEAP_BRK);
        br2.tap(3400, 44, 144);
        br2.present(1, true);
        assert_eq!(br2.s(PAGE), 1);
        assert_eq!(br2.d.get(HEAP_BRK), brk_post);
        assert_eq!(br2.d.bytes(p_res, 8), canary_head);
        assert_eq!(br2.d.bytes(p_res + res_size - 8, 8), canary_tail);
        assert_eq!(br2.d.bytes(p_post, 8), canary_head);
        assert_eq!(br2.d.bytes(p_post + tmp_size - 8, 8), canary_tail);
        br2.check_stack();

        br2.d.run(STOCK_FREE, 0, &[p_post]);
        assert_eq!(br2.d.get(HEAP_BRK), brk_trimmed);
        assert_eq!(br2.d.bytes(p_res, 8), canary_head);
        assert_eq!(br2.d.bytes(p_res + res_size - 8, 8), canary_tail);
    }

    "Single early reservation (0x1c0000), 1 MiB headroom boundaries, invalid/preoccupied brk, and realistic 512 KiB / 1.6 MB stock allocator coexistence passed.".into()
}

fn guard_and_fault_retirement(image: &[u8], state: u32, trap: PackagedMeta) -> String {
    // Case A: stack guard corrupted before issue(OPEN).
    let b = Board::init(image, state);
    b.d.put(FLOOR, 0xdead_beef);
    b.tick(1000);
    b.tick(3000);
    assert_eq!(b.s(DISABLED), 1, "pre-call stack guard check failed to retire");
    assert_eq!(b.s(FOCUS), 0);
    assert_eq!(b.s(VISIBLE), 0);
    assert_eq!(b.s(SURFACE), 0);
    assert_eq!(b.s(BUSY), 0);
    assert_eq!(b.d.get(HEAP_BRK), RESERVED_END);
    b.assert_arena_pristine("pre-call stack guard corruption");
    b.present(0, false);
    b.produce(0, 200, 200);
    b.forward(0);

    // Case B: stack guard corrupted while inside avh_call (tests post-call guard check).
    let b2 = Board::init(image, state);
    b2.start();
    b2.present(0, true);
    b2.dispatch_swallowed(3200, 0, 44, 144);
    b2.dispatch_swallowed(3260, 1, 44, 144);
    b2.d.put(TICK_MS, 3260);
    let (task, sp) = b2.ui_task_sp();
    b2.d.put(UI_TCB, task);
    b2.d.set(SP, sp);
    let mut corrupted = false;
    b2.d.with_code_hook(
        trap.blx_site,
        trap.blx_site,
        |_| {
            if !corrupted {
                assert_eq!(b2.d.reg(SP), STACK_TOP);
                b2.d.put(FLOOR, 0xbaad_f00d);
                corrupted = true;
            }
        },
        || {
            b2.d.go(B + DRAIN, B + DRAIN + 4);
        },
    );
    assert!(corrupted, "did not hit avh_call blx site for post-call guard test");
    assert_eq!(b2.d.reg(SP), sp);
    b2.d.put(UI_TCB, b2.ui);
    assert_eq!(b2.s(DISABLED), 1, "post-call stack guard check failed to retire");
    assert_eq!(b2.s(FOCUS), 0);
    assert_eq!(b2.s(VISIBLE), 0);
    assert_eq!(b2.s(SURFACE), 0);
    assert_eq!(b2.s(BUSY), 0);
    b2.present(1, false);

    // Case C: Rust panic calling material_board_fault(1) inside avh_call during avh_drain.
    let b3 = Board::init(image, state);
    b3.start();
    b3.present(0, true);
    b3.dispatch_swallowed(3200, 0, 44, 144);
    b3.dispatch_swallowed(3260, 1, 44, 144);
    b3.d.put(TICK_MS, 3260);
    let (task, sp) = b3.ui_task_sp();
    b3.d.put(UI_TCB, task);
    b3.d.set(SP, sp);
    let mut stopped_at_blx = false;
    b3.d.with_code_hook(
        trap.blx_site,
        trap.blx_site,
        |_| {
            assert_eq!(b3.d.reg(SP), STACK_TOP);
            stopped_at_blx = true;
            b3.d.stop();
        },
        || {
            let rc = b3.d.emu(B + DRAIN, B + DRAIN + 4, 450_000_000);
            assert_eq!(rc, 0, "emulation failed before avh_call blx site");
        },
    );
    assert!(stopped_at_blx, "did not hit avh_call blx site for fault test");
    assert_eq!(b3.d.reg(PC), trap.blx_site);
    assert_eq!(b3.d.reg(SP), STACK_TOP);
    // Simulate #[panic_handler] invoking material_board_fault(1) from the private stack.
    b3.d.set(R0, 1);
    b3.d.go(trap.fault, B + DRAIN + 4);
    assert_eq!(b3.d.reg(SP), sp, "material_board_fault did not restore UI task SP");
    b3.d.put(UI_TCB, b3.ui);
    assert_eq!(b3.s(DISABLED), 1, "material_board_fault did not retire controller");
    assert_eq!(b3.s(FOCUS), 0);
    assert_eq!(b3.s(VISIBLE), 0);
    assert_eq!(b3.s(SURFACE), 0);
    assert_eq!(b3.s(BUSY), 0);
    assert_eq!(b3.d.get(FLOOR), GUARD);
    b3.present(0, false);
    b3.produce(0, 200, 200);
    b3.forward(0);

    // Case D: calling material_board_fault outside avh_call hits udf #0 rather than dereferencing null SP.
    let b4 = Board::init(image, state);
    b4.d.set(SP, 0xa069_cdd0);
    b4.d.set(LR, STOP);
    b4.d.set(R0, 1);
    let rc = b4.d.emu(trap.fault, STOP, 64);
    assert_ne!(rc, 0, "material_board_fault outside avh_call should trap on udf #0");
    assert_eq!(b4.d.reg(PC), trap.udf_site);

    "Stack guard (pre-call and post-call) and material_board_fault (in-call retirement and outside-call udf trap) passed.".into()
}

fn busy_graphics(image: &[u8], state: u32) -> String {
    let b = Board::init(image, state);
    b.start();
    b.present(0, true);

    // Case A: IDLE status register (0x9c100008) missing any required bit of 0x505.
    let mut ms = 3200;
    for (idx, val) in [0x504, 0x501, 0x405, 0x105, 0x0].into_iter().enumerate() {
        b.d.put(IDLE, val);
        b.present(idx % 2, false);
        assert_eq!(b.s(VISIBLE), 0);
        assert_eq!(b.s(REPAINT), 1);
        assert_eq!(b.s(LOST), 0);
        assert_eq!(b.s(BUSY), 0);
        b.d.put(IDLE, 0x505);
        ms += 50;
        b.tick(ms);
        assert_eq!(b.s(REPAINT), 0);
        b.present((idx + 1) % 2, true);
    }

    // Case B: DMA status register (0x9c110008) missing bits of 0x8080, without and with PRESSED.
    for (idx, val) in [0x8000, 0x0080, 0x0].into_iter().enumerate() {
        b.d.put(DMA, val);
        b.present(idx % 2, false);
        assert_eq!(b.s(VISIBLE), 0);
        assert_eq!(b.s(REPAINT), 1);
        assert_eq!(b.s(LOST), 0);
        b.d.put(DMA, 0x8080);
        ms += 50;
        b.tick(ms);
        assert_eq!(b.s(REPAINT), 0);
        b.present(idx % 2, true);
    }
    // Busy DMA while an EQ slider drag is actively pressed must leave back buffer
    // untouched, cancel/release the drag cleanly on drain (never committing on late UP),
    // and recover display ownership cleanly regardless of cancel-in-place vs full-release.
    ms += 50;
    b.tap(ms, 44, 144);
    b.present(1, true);
    assert_eq!(b.s(PAGE), 1);
    let rev = b.s(REVISION);
    let sound = b.s(SOUND);
    ms += 100;
    b.touch(ms, 0, 128, 141);
    b.touch(ms + 40, 0, 128, 110);
    assert_eq!(b.s(PRESSED), 1);
    b.d.put(DMA, 0x8000);
    b.present(0, false);
    assert_eq!(b.s(VISIBLE), 0);
    assert_eq!(b.s(REPAINT), 1);
    assert_eq!(b.s(BUSY), 0);
    b.d.put(DMA, 0x8080);
    ms += 80;
    b.tick(ms);
    assert_eq!(b.s(PRESSED), 0, "active drag not cancelled/released after busy DMA");
    // Late UP must be swallowed (claimed) and must not commit the interrupted drag.
    b.dispatch_swallowed(ms + 40, 1, 128, 110);
    b.tick(ms + 40);
    assert_eq!(b.s(CLAIMED), 0);
    assert_eq!(b.s(REVISION), rev, "interrupted drag committed on late UP after busy DMA");
    assert_eq!(b.s(SOUND), sound);

    // Recover display (either direct repaint if focus retained, or grace re-open if released).
    if b.s(FOCUS) == 0 {
        b.tick(ms + 100);
        b.tick(ms + 2100);
        ms += 2100;
    } else {
        ms += 100;
    }
    b.present(1, true);

    // Case C: state.busy contention on both synchronous Task 31 and synthetic Task 30 4 KiB stack.
    b.set_s(BUSY, 1);
    b.present(0, false);
    assert_eq!(b.s(BUSY), 1, "compositor must not clear UI task's lease");
    assert_eq!(b.s(VISIBLE), 0);
    assert_eq!(b.s(REPAINT), 1);
    assert_eq!(b.s(LOST), 0);
    b.present_task30(0, false);
    assert_eq!(b.s(BUSY), 1, "Task 30 stress must not clear UI task's lease");
    assert_eq!(b.s(VISIBLE), 0);
    assert_eq!(b.s(REPAINT), 1);
    assert_eq!(b.s(LOST), 0);
    // With owner lost while state.busy == 1, compositor must mark LOST on Task 30 as well.
    b.d.put(TOP, 17);
    b.present_task30(1, false);
    assert_eq!(b.s(BUSY), 1);
    assert_eq!(b.s(VISIBLE), 0);
    assert_eq!(b.s(LOST), 1);
    b.set_s(BUSY, 0);
    b.tick(ms + 2300);
    assert_eq!(b.s(FOCUS), 0);
    assert_eq!(b.s(VISIBLE), 0);
    b.d.put(TOP, 43);
    b.tick(ms + 2400);
    b.tick(ms + 4400);
    b.present(0, true);

    // Case D: PENDING (0xa00096e4) == 0 does not touch back buffer or flip.
    let slot = b.d.get(BACK_SLOT);
    let buffer = FRAMES[slot as usize];
    b.d.write(buffer, &vec![0x55; PIXELS]);
    b.d.put(PENDING, 0);
    let pc = PRESENT[0];
    b.call(pc, pc + 4, &[0]);
    assert_eq!(b.d.get(BACK_SLOT), slot);
    assert!(b.d.bytes(buffer, PIXELS).iter().all(|&v| v == 0x55));

    "Busy graphics (IDLE, DMA with/without pressed drag, state.busy contention, inactive PENDING) passed.".into()
}

fn no_wrong_format_writes(image: &[u8], state: u32) -> String {
    // Case A: format 7 (RGB565 service path) blocks startup in avh_drain.
    let b = Board::init(image, state);
    let slot0 = b.d.get(BACK_SLOT);
    let desc0 = DESC_BASE + slot0 * 8;
    let orig_fmt0 = b.d.get(desc0 + 4);
    b.d.put(desc0 + 4, (7 << 16) | 840);
    b.tick(1000);
    b.tick(3000);
    assert_eq!(b.s(FOCUS), 0, "opened on format-7 surface");
    assert_eq!(b.s(ARENA), 0);
    b.d.put(desc0 + 4, orig_fmt0);

    // Prepare active session and guard all three framebuffers (slots 0, 1, and service slot 3).
    b.start();
    b.present(0, true);
    let svc_guard = vec![0x77u8; PIXELS];
    b.d.write(SERVICE_SLOT, &svc_guard);

    let check_rejected_present = |b: &Board, site: usize, label: &str| {
        let slot = b.d.get(BACK_SLOT);
        let front = FRAMES[1 - slot as usize];
        let back = FRAMES[slot as usize];
        let front_before = b.d.bytes(front, PIXELS);
        let back_guard = vec![0x55u8; PIXELS];
        b.d.write(back, &back_guard);
        b.d.put(PENDING, 1);
        let pc = PRESENT[site];
        assert_eq!(b.call(pc, pc + 4, &[0]), 1, "{label}");
        assert_eq!(b.s(VISIBLE), 0, "{label}: visible stayed 1");
        assert_eq!(b.s(LOST), 1, "{label}: lost not set");
        assert_eq!(b.s(BUSY), 0, "{label}: busy leaked");
        assert!(b.d.bytes(back, PIXELS) == back_guard, "{label}: wrote to wrong-format back buffer");
        assert!(b.d.bytes(front, PIXELS) == front_before, "{label}: wrote to front buffer");
        assert!(b.d.bytes(SERVICE_SLOT, PIXELS) == svc_guard, "{label}: wrote to service slot 3");
    };

    // Case B: format 7 (RGB565) during active session on PRESENT[0].
    let slot = b.d.get(BACK_SLOT);
    let desc = DESC_BASE + slot * 8;
    let orig_fmt = b.d.get(desc + 4);
    b.d.put(desc + 4, (7 << 16) | 840);
    check_rejected_present(&b, 0, "format 7 RGB565");
    b.d.put(desc + 4, orig_fmt);
    b.tick(3200);
    assert_eq!(b.s(FOCUS), 0);

    // Re-open, test wrong width (800 instead of 840) on PRESENT[1].
    b.tick(3300);
    b.tick(5300);
    b.present(1, true);
    let slot = b.d.get(BACK_SLOT);
    let desc = DESC_BASE + slot * 8;
    let orig_fmt = b.d.get(desc + 4);
    b.d.put(desc + 4, (9 << 16) | 800);
    check_rejected_present(&b, 1, "wrong width 800");
    b.d.put(desc + 4, orig_fmt);
    b.tick(5400);

    // Re-open, test wrong base address (service slot 3 address 0xa9d38ae0).
    b.tick(5500);
    b.tick(7500);
    b.present(0, true);
    let slot = b.d.get(BACK_SLOT);
    let desc = DESC_BASE + slot * 8;
    let orig_base = b.d.get(desc);
    b.d.put(desc, SERVICE_SLOT);
    check_rejected_present(&b, 0, "service slot base address");
    b.d.put(desc, orig_base);
    b.tick(7600);

    // Re-open, test front == back slot aliasing.
    b.tick(7700);
    b.tick(9700);
    b.present(1, true);
    let slot = b.d.get(BACK_SLOT);
    b.d.put(FRONT_SLOT, slot);
    check_rejected_present(&b, 1, "front==back slot alias");
    b.d.put(FRONT_SLOT, 1 - b.d.get(BACK_SLOT));
    b.tick(9800);

    // Re-open, test out-of-range slot == 2 (stop at stock_present entry to verify delegation without writes).
    b.tick(9900);
    b.tick(11900);
    b.present(0, true);
    let f0_before = b.d.bytes(FRAMES[0], PIXELS);
    let f1_before = b.d.bytes(FRAMES[1], PIXELS);
    b.d.put(BACK_SLOT, 2);
    b.d.put(PENDING, 1);
    b.d.flush_tb();
    b.call(PRESENT[0], STOCK_PRESENT, &[0]);
    assert_eq!(b.s(VISIBLE), 0);
    assert_eq!(b.s(LOST), 1);
    assert_eq!(b.s(BUSY), 0);
    assert!(b.d.bytes(FRAMES[0], PIXELS) == f0_before);
    assert!(b.d.bytes(FRAMES[1], PIXELS) == f1_before);
    assert!(b.d.bytes(SERVICE_SLOT, PIXELS) == svc_guard);
    b.d.put(BACK_SLOT, 1 - b.d.get(FRONT_SLOT));
    b.tick(12000);

    // Re-open, verify avh_drain releases an active session if descriptor flips to format 7.
    b.tick(12100);
    b.tick(14100);
    b.present(1, true);
    let slot = b.d.get(BACK_SLOT);
    let desc = DESC_BASE + slot * 8;
    b.d.put(desc + 4, (7 << 16) | 840);
    b.tick(14200);
    assert_eq!(b.s(FOCUS), 0);
    assert_eq!(b.s(VISIBLE), 0);
    assert_eq!(b.s(SURFACE), 0);

    "No wrong-format buffer writes (format 7 RGB565, width 800, service slot 3 address, slot aliasing, slot==2) passed.".into()
}

fn popup_and_camera_mid_frame(image: &[u8], state: u32) -> String {
    let b = Board::init(image, state);
    b.start();
    let expected_home = b.present(0, true);
    let mut ms = 3300u32;

    // Helper: run mid-frame owner switch at the 2nd stock_window (0x325dc8) call in avh_present.
    // The first frame of a grant keeps stock's pixels and hands them straight
    // back. Later ones overwrite them, so the slot must wait for a redraw.
    let run_mid_frame = |first: bool,
                         site: usize,
                         seed: u32,
                         label: &str,
                         mutate: &dyn Fn(&Board),
                         restore_owner: &dyn Fn(&Board),
                         ms: &mut u32| {
        if first {
            *ms += 50;
            b.release(*ms);
            *ms += 50;
            b.tick(*ms);
            *ms += 2000;
            b.tick(*ms);
            assert_ne!(b.s(FOCUS), 0, "{label}: no new grant");
        }
        let slot = b.d.get(BACK_SLOT);
        let front = FRAMES[1 - slot as usize];
        let front_before = b.d.bytes(front, PIXELS);
        let stock_back = stock_pattern(seed);
        let mut saw_material_copy = false;

        let res = b.present_at_window_hit(site, 2, &stock_back, |board, buf| {
            // Confirm avh_present actually copied Material Home pixels into back buffer
            // before the second stock_window check (proving true mid-frame interception).
            let mid = board.d.bytes(buf, 64);
            assert_ne!(mid, &stock_back[..64], "{label}: expected Material copy before 2nd stock_window");
            saw_material_copy = true;
            mutate(board);
        });
        assert!(saw_material_copy);
        assert_eq!(res, 1, "{label}: avh_present return value");
        assert_eq!(b.s(BUSY), 0, "{label}: busy leaked");
        assert_eq!(b.s(VISIBLE), 0, "{label}: visible must clear on mid-frame owner switch");
        assert_eq!(b.s(LOST), 1, "{label}: lost must be set");
        assert!(b.d.bytes(front, PIXELS) == front_before, "{label}: modified active front buffer");
        if first {
            assert_eq!(b.s(SURFACE), 0, "{label}: surface pointer must be cleared");
            assert_eq!(b.d.get(FRONT_SLOT), slot, "{label}: stock_present must flip restored buffer");
            assert_eq!(b.d.get(BACK_SLOT), 1 - slot);
            assert_eq!(b.d.get(PENDING), 0);
            assert!(
                b.d.bytes(FRAMES[slot as usize], PIXELS) == stock_back,
                "{label}: failed to restore original stock pixels byte-for-byte"
            );
        } else {
            assert_eq!(b.d.get(BACK_SLOT), slot, "{label}: flipped a lost Material frame");
            assert_eq!(b.d.get(PENDING), 1, "{label}: dropped stock's pending flip");
            let pc = PRESENT[site];
            assert_eq!(b.call(pc, pc + 4, &[0]), 1);
            assert_eq!(b.d.get(BACK_SLOT), slot, "{label}: retry flipped stale Material");
            assert!(b.d.bytes(front, PIXELS) == front_before, "{label}: modified active front buffer");
        }

        // UI drain must cleanly release while camera/popup owns display.
        *ms += 50;
        b.tick(*ms);
        assert_eq!(b.s(FOCUS), 0, "{label}: focus not released on drain");
        assert_eq!(b.s(VISIBLE), 0);
        // The half-written slot stays blocked until stock may redraw it.
        let held = !first && b.d.get(REDRAW_INHIBIT) != 0;
        assert_eq!(b.s(LOST), u32::from(held), "{label}");
        assert_eq!(b.s(SURFACE), 0);
        b.produce(0, 240, 240);
        b.forward(0);
        if !first {
            // The drain asked stock to redraw. Its frame passes untouched.
            let fresh = stock_pattern(seed ^ 0x5a5a_5a5a);
            b.d.write(FRAMES[slot as usize], &fresh);
            b.d.put(PENDING, 1);
            let pc = PRESENT[site];
            assert_eq!(b.call(pc, pc + 4, &[0]), 1);
            assert_eq!(b.d.get(FRONT_SLOT), slot, "{label}: fresh priority frame blocked");
            assert!(b.d.bytes(FRAMES[slot as usize], PIXELS) == fresh, "{label}: overwrote a priority frame");
        }

        // Restore Home ownership and confirm clean recovery + pixel-exact re-render.
        restore_owner(&b);
        *ms += 50;
        b.tick(*ms);
        *ms += 2000;
        b.tick(*ms);
        let recovered = b.present(1 - site, true);
        assert!(recovered == expected_home, "{label}: recovered Home pixels differ from clean Home");
    };

    for first in [true, false] {
        // Case A: camera (ID 17) mid-frame at 2nd stock_window call on PRESENT[0].
        run_mid_frame(
            first,
            0,
            0x1111_0001,
            "camera mid-frame (ID 17)",
            &|board| board.d.put(TOP, 17),
            &|board| board.d.put(TOP, 43),
            &mut ms,
        );

        // Case B: popup stacked above Home root in window manager (ID stays 43, depth=2, top!=ROOT) on PRESENT[1].
        run_mid_frame(
            first,
            1,
            0x2222_0002,
            "popup window stack mid-frame (depth=2)",
            &|board| {
                board.d.put(WM_DEPTH, 2);
                board.d.put(WM_STACK_BASE + 4, ROOT + 0x100);
            },
            &|board| {
                board.d.put(WM_DEPTH, 1);
                board.d.put(WM_STACK_BASE + 4, 0);
            },
            &mut ms,
        );

        // Case C: popup logical window ID (e.g. ID 50) mid-frame at 2nd stock_window call on PRESENT[0].
        run_mid_frame(
            first,
            0,
            0x3333_0003,
            "popup logical ID mid-frame (ID 50)",
            &|board| board.d.put(TOP, 50),
            &|board| board.d.put(TOP, 43),
            &mut ms,
        );

        // Case D: redraw inhibit flag mid-frame at 2nd stock_window call on PRESENT[1].
        run_mid_frame(
            first,
            1,
            0x4444_0004,
            "redraw inhibit mid-frame",
            &|board| board.d.put(REDRAW_INHIBIT, 1),
            &|board| board.d.put(REDRAW_INHIBIT, 0),
            &mut ms,
        );
    }

    // Case E: camera switch occurring during stock_present (at 3rd stock_window call).
    let stock_back = stock_pattern(0x5555_0005);
    let res = b.present_at_window_hit(0, 3, &stock_back, |board, _buf| {
        board.d.put(TOP, 17);
    });
    assert_eq!(res, 1);
    assert_eq!(b.s(BUSY), 0);
    assert_eq!(b.s(VISIBLE), 0);
    assert_eq!(b.s(LOST), 1);
    ms += 50;
    b.tick(ms);
    assert_eq!(b.s(FOCUS), 0);
    assert_eq!(b.s(SURFACE), 0);
    b.d.put(TOP, 43);
    ms += 50;
    b.tick(ms);
    ms += 2000;
    b.tick(ms);
    let recovered = b.present(1, true);
    assert!(recovered == expected_home);

    "Popup and camera mid-frame switches at 2nd and 3rd stock_window (0x325dc8) calls restored stock pixels and recovered cleanly.".into()
}

/// Mandatory regression for the mid-copy `!idle()` (`restore == 0`) stale-flip defect:
/// After `!idle()` aborts a mid-frame copy without restoring the inactive slot, releasing
/// busy and immediately re-invoking `avh_present` before UI drain or stock redraw (without
/// altering frame memory or manually resetting `PENDING`) must NEVER flip stale Material
/// pixels onto the active display and must NEVER overwrite an active or changed-format slot.
/// After a proper simulated stock redraw, the fresh priority frame must present intact.
fn mid_frame_busy_stale_flip(image: &[u8], state: u32) -> String {
    let b = Board::init(image, state);
    b.start();
    let expected_home = b.present(0, true);
    let svc_guard = vec![0x77u8; PIXELS];
    b.d.write(SERVICE_SLOT, &svc_guard);
    let mut ms = 3400u32;

    let run_case = |site: usize,
                    seed: u32,
                    label: &str,
                    inject_mid_copy: &dyn Fn(&Board),
                    release_busy: &dyn Fn(&Board),
                    restore_home: &dyn Fn(&Board),
                    ms: &mut u32| {
        let slot = b.d.get(BACK_SLOT);
        let front = FRAMES[1 - slot as usize];
        let front_before = b.d.bytes(front, PIXELS);
        let stock_back = stock_pattern(seed);
        let mut saw_material_copy = false;

        // 1. Mid-copy !idle() (optionally combined with camera/popup owner switch) at 2nd stock_window call.
        let res = b.present_at_window_hit(site, 2, &stock_back, |board, buf| {
            let mid = board.d.bytes(buf, 64);
            assert_ne!(mid, &stock_back[..64], "{label}: expected Material copy before 2nd stock_window");
            saw_material_copy = true;
            inject_mid_copy(board);
        });
        assert!(saw_material_copy);
        assert_eq!(res, 1, "{label}: 1st avh_present return value");
        assert_eq!(b.s(BUSY), 0, "{label}: busy leaked after 1st avh_present");
        assert_eq!(b.s(VISIBLE), 0, "{label}: visible stayed 1 after mid-copy busy");
        assert_eq!(b.d.get(BACK_SLOT), slot, "{label}: flipped slot while accelerator was busy");
        assert!(b.d.bytes(front, PIXELS) == front_before, "{label}: active front buffer modified during 1st call");
        assert!(b.d.bytes(SERVICE_SLOT, PIXELS) == svc_guard, "{label}: service slot modified during 1st call");

        // 2. Release busy and IMMEDIATELY call avh_present again BEFORE UI drain or stock redraw,
        //    without modifying frame memory or manually resetting PENDING.
        release_busy(&b);
        let pc = PRESENT[site];
        let res2 = b.call(pc, pc + 4, &[0]);
        assert_eq!(res2, 1, "{label}: 2nd avh_present return value");
        assert_eq!(b.s(BUSY), 0, "{label}: busy leaked after 2nd avh_present");
        assert_eq!(b.s(VISIBLE), 0, "{label}: visible unexpectedly set after 2nd avh_present");
        assert!(b.d.bytes(SERVICE_SLOT, PIXELS) == svc_guard, "{label}: service slot overwritten on 2nd call");

        let front_slot_after = b.d.get(FRONT_SLOT);
        let active_front = FRAMES[front_slot_after as usize];
        let active_pixels = b.d.bytes(active_front, PIXELS);
        if front_slot_after == slot {
            // If the controller chose to restore & flip `slot`, the flipped buffer MUST match the
            // original `stock_back` pixels byte-for-byte — NEVER un-restored stale Material pixels.
            assert!(
                active_pixels == stock_back,
                "{label}: REGRESSION — stale un-restored Material pixels flipped onto active display before stock redraw"
            );
        } else {
            // Otherwise it deferred flipping until stock redraw; active front buffer must be untouched.
            assert_eq!(front_slot_after, 1 - slot, "{label}: unexpected front slot {front_slot_after}");
            assert!(active_pixels == front_before, "{label}: active front buffer corrupted on 2nd call");
        }

        // 3. Run UI drain, then simulate a proper stock redraw into the current back slot and confirm
        //    the fresh original-priority frame presents cleanly without overwriting.
        *ms += 50;
        b.tick(*ms);
        assert_eq!(b.s(FOCUS), 0, "{label}: focus not released on drain");
        assert_eq!(b.s(VISIBLE), 0);
        assert_eq!(b.s(SURFACE), 0);

        let redraw_slot = b.d.get(BACK_SLOT);
        let redraw_buf = FRAMES[redraw_slot as usize];
        let prior_front = FRAMES[1 - redraw_slot as usize];
        let prior_front_bytes = b.d.bytes(prior_front, PIXELS);
        let fresh_priority = stock_pattern(seed ^ 0x5a5a_5a5a);
        b.d.write(redraw_buf, &fresh_priority);
        b.d.put(PENDING, 1);
        let alt = PRESENT[1 - site];
        assert_eq!(b.call(alt, alt + 4, &[0]), 1, "{label}: fresh redraw present failed");
        assert_eq!(b.d.get(FRONT_SLOT), redraw_slot, "{label}: fresh priority frame did not flip to front");
        assert_eq!(b.d.get(BACK_SLOT), 1 - redraw_slot);
        assert_eq!(b.d.get(PENDING), 0);
        assert_eq!(b.s(VISIBLE), 0);
        assert!(b.d.bytes(prior_front, PIXELS) == prior_front_bytes, "{label}: fresh present wrote active buffer");
        assert!(
            b.d.bytes(redraw_buf, PIXELS) == fresh_priority,
            "{label}: fresh priority frame overwritten during presentation"
        );
        assert!(b.d.bytes(SERVICE_SLOT, PIXELS) == svc_guard);

        // 4. Restore Home ownership and verify clean recovery + exact Home pixels.
        restore_home(&b);
        *ms += 50;
        b.tick(*ms);
        *ms += 2000;
        b.tick(*ms);
        let recovered = b.present(site, true);
        assert!(recovered == expected_home, "{label}: recovered Home pixels differ from clean Home");
    };

    // Subcase 1: mid-copy !idle() with normal Home owner (no owner change).
    run_case(
        0,
        0x7101_0001,
        "mid-copy !idle() normal Home owner",
        &|board| board.d.put(IDLE, 0),
        &|board| board.d.put(IDLE, 0x505),
        &|_| {},
        &mut ms,
    );

    // Subcase 2: mid-copy !idle() + owner switch to reverse camera (ID 17).
    run_case(
        0,
        0x7102_0002,
        "mid-copy !idle() + camera (ID 17)",
        &|board| {
            board.d.put(IDLE, 0);
            board.d.put(TOP, 17);
        },
        &|board| board.d.put(IDLE, 0x505),
        &|board| board.d.put(TOP, 43),
        &mut ms,
    );

    // Subcase 3: mid-copy DMA busy + owner switch to popup window stack (depth=2).
    run_case(
        1,
        0x7103_0003,
        "mid-copy DMA busy + popup stack (depth=2)",
        &|board| {
            board.d.put(DMA, 0);
            board.d.put(WM_DEPTH, 2);
            board.d.put(WM_STACK_BASE + 4, ROOT + 0x100);
        },
        &|board| board.d.put(DMA, 0x8080),
        &|board| {
            board.d.put(WM_DEPTH, 1);
            board.d.put(WM_STACK_BASE + 4, 0);
        },
        &mut ms,
    );

    // Subcase 4: mid-copy !idle() + camera (ID 17) + changed-format slot (format 7 RGB565)
    // before the follow-up avh_present: must neither overwrite the changed-format slot
    // nor flip stale Material pixels over camera.
    let slot = b.d.get(BACK_SLOT);
    let front = FRAMES[1 - slot as usize];
    let back = FRAMES[slot as usize];
    let front_before = b.d.bytes(front, PIXELS);
    let stock_back = stock_pattern(0x7104_0004);
    let desc = DESC_BASE + slot * 8;
    let orig_fmt = b.d.get(desc + 4);
    let res = b.present_at_window_hit(0, 2, &stock_back, |board, buf| {
        assert_ne!(board.d.bytes(buf, 64), &stock_back[..64]);
        board.d.put(IDLE, 0);
        board.d.put(TOP, 17);
    });
    assert_eq!(res, 1);
    assert_eq!(b.d.get(BACK_SLOT), slot);
    assert!(b.d.bytes(front, PIXELS) == front_before);
    let changed_slot_bytes = b.d.bytes(back, PIXELS);

    // Switch back slot descriptor to RGB565 (format 7) and release busy before immediate avh_present.
    b.d.put(desc + 4, (7 << 16) | 840);
    b.d.put(IDLE, 0x505);
    let pc = PRESENT[0];
    assert_eq!(b.call(pc, pc + 4, &[0]), 1);
    assert_eq!(b.s(BUSY), 0);
    assert_eq!(b.s(VISIBLE), 0);
    assert!(
        b.d.bytes(back, PIXELS) == changed_slot_bytes,
        "changed-format RGB565 slot was overwritten during follow-up avh_present"
    );
    assert!(b.d.bytes(front, PIXELS) == front_before, "active front buffer overwritten");
    assert!(b.d.bytes(SERVICE_SLOT, PIXELS) == svc_guard);
    assert_ne!(
        b.d.get(FRONT_SLOT),
        slot,
        "REGRESSION — stale Material pixels flipped over camera from changed-format RGB565 slot"
    );

    // Restore format 9, drain, simulate fresh camera redraw, and confirm clean presentation + Home recovery.
    b.d.put(desc + 4, orig_fmt);
    ms += 50;
    b.tick(ms);
    assert_eq!(b.s(FOCUS), 0);
    let redraw_slot = b.d.get(BACK_SLOT);
    let redraw_buf = FRAMES[redraw_slot as usize];
    let fresh_cam = stock_pattern(0x7104_5a5a);
    b.d.write(redraw_buf, &fresh_cam);
    b.d.put(PENDING, 1);
    assert_eq!(b.call(PRESENT[1], PRESENT[1] + 4, &[0]), 1);
    assert_eq!(b.d.get(FRONT_SLOT), redraw_slot);
    assert_eq!(b.d.get(PENDING), 0);
    assert!(b.d.bytes(redraw_buf, PIXELS) == fresh_cam);
    b.d.put(TOP, 43);
    ms += 50;
    b.tick(ms);
    ms += 2000;
    b.tick(ms);
    let recovered = b.present(0, true);
    assert!(recovered == expected_home);

    "Mid-copy !idle() follow-up avh_present blocked stale Material flip (normal, camera, popup, changed-format RGB565) and presented fresh priority frames cleanly.".into()
}

/// Focused continued-interruption regression:
/// 1) Sustained accelerator busy across > 4 consecutive flip opportunities (6 calls)
///    before any fresh stock render must never leak stale Material pixels onto camera
///    output, while allowing bounded early returns and eventually presenting fresh
///    priority redraws cleanly.
/// 2) Partial camera redraw modifying pixels outside the 8 sparse sample coordinates
///    must not be overwritten by old saved stock pixels and must not leak stale Material
///    pixels into flipped camera output.
/// 3) Full fresh camera redraw whose pixels happen to coincide with Material at all 8
///    sparse sample coordinates must preserve the fresh camera pixels intact and flip
///    cleanly, with zero stale retouch on subsequent post-recovery frames.
/// 4) Sustained busy transitioning into a changed-format (RGB565) slot must not
///    overwrite the changed-format, active, or service slot or leak stale Material.
fn continued_interruption(image: &[u8], state: u32) -> String {
    const PX_COUNT: usize = 840 * 480;
    const SAMPLE_POS: [usize; 8] = [
        0,
        PX_COUNT / 7,
        2 * PX_COUNT / 7,
        3 * PX_COUNT / 7,
        4 * PX_COUNT / 7,
        5 * PX_COUNT / 7,
        6 * PX_COUNT / 7,
        PX_COUNT - 1,
    ];

    let b = Board::init(image, state);
    b.start();
    let expected_home = b.present(0, true);
    let svc_guard = vec![0x77u8; PIXELS];
    b.d.write(SERVICE_SLOT, &svc_guard);
    let mut ms = 3500u32;

    // --- Subcase 1: Sustained !idle() across 6 (> 4) consecutive flip opportunities ---
    {
        let slot = b.d.get(BACK_SLOT);
        let front = FRAMES[1 - slot as usize];
        let back = FRAMES[slot as usize];
        let front_before = b.d.bytes(front, PIXELS);
        let stock_back = stock_pattern(0x8101_0001);
        let res = b.present_at_window_hit(0, 2, &stock_back, |board, buf| {
            assert_ne!(board.d.bytes(buf, 64), &stock_back[..64]);
            board.d.put(IDLE, 0);
            board.d.put(TOP, 17);
        });
        assert_eq!(res, 1);
        assert_eq!(b.d.get(BACK_SLOT), slot);
        assert!(b.d.bytes(front, PIXELS) == front_before);
        let known_material = b.d.bytes(back, PIXELS);
        assert_ne!(known_material, stock_back);

        // Keep accelerator busy across 6 consecutive flip opportunities without drain or redraw.
        for attempt in 1..=6usize {
            let pc = PRESENT[attempt % 2];
            assert_eq!(b.call(pc, pc + 4, &[0]), 1, "sustained busy call #{attempt}");
            assert_eq!(b.s(BUSY), 0, "busy lock leaked on sustained call #{attempt}");
            assert_eq!(b.s(VISIBLE), 0, "visible set during sustained busy #{attempt}");
            assert!(
                b.d.bytes(SERVICE_SLOT, PIXELS) == svc_guard,
                "service slot overwritten during sustained busy #{attempt}"
            );
            let cur_front = b.d.get(FRONT_SLOT);
            let cur_pixels = b.d.bytes(FRAMES[cur_front as usize], PIXELS);
            if cur_front == slot {
                assert!(
                    cur_pixels == stock_back && cur_pixels != known_material,
                    "REGRESSION — sustained busy call #{attempt} (>4 defers) leaked stale Material pixels onto camera output"
                );
            } else {
                assert_eq!(cur_front, 1 - slot);
                assert!(
                    cur_pixels == front_before,
                    "active front buffer corrupted during sustained busy #{attempt}"
                );
            }
        }

        // Release busy, drain, and confirm two consecutive fresh camera redraws get through
        // intact with zero post-recovery retouch.
        b.d.put(IDLE, 0x505);
        ms += 50;
        b.tick(ms);
        assert_eq!(b.s(FOCUS), 0);
        for (idx, seed) in [0x8101_aaaa_u32, 0x8101_bbbb_u32].into_iter().enumerate() {
            let rslot = b.d.get(BACK_SLOT);
            let rbuf = FRAMES[rslot as usize];
            let pfront = FRAMES[1 - rslot as usize];
            let pfront_before = b.d.bytes(pfront, PIXELS);
            let fresh_cam = stock_pattern(seed);
            b.d.write(rbuf, &fresh_cam);
            b.d.put(PENDING, 1);
            let pc = PRESENT[idx % 2];
            assert_eq!(b.call(pc, pc + 4, &[0]), 1);
            assert_eq!(b.d.get(FRONT_SLOT), rslot, "fresh camera frame #{idx} failed to flip");
            assert_eq!(b.d.get(PENDING), 0);
            assert_eq!(b.s(VISIBLE), 0);
            assert!(b.d.bytes(pfront, PIXELS) == pfront_before);
            assert!(
                b.d.bytes(rbuf, PIXELS) == fresh_cam,
                "fresh camera frame #{idx} modified during or after recovery"
            );
            assert!(b.d.bytes(SERVICE_SLOT, PIXELS) == svc_guard);
        }

        b.d.put(TOP, 43);
        ms += 50;
        b.tick(ms);
        ms += 2000;
        b.tick(ms);
        assert!(b.present(0, true) == expected_home);
    }

    // --- Subcase 2: Partial camera redraw changing content OUTSIDE the 8 sampled positions ---
    {
        let slot = b.d.get(BACK_SLOT);
        let front = FRAMES[1 - slot as usize];
        let back = FRAMES[slot as usize];
        let front_before = b.d.bytes(front, PIXELS);
        let stock_back = stock_pattern(0x8202_0002);
        let res = b.present_at_window_hit(0, 2, &stock_back, |board, buf| {
            assert_ne!(board.d.bytes(buf, 64), &stock_back[..64]);
            board.d.put(IDLE, 0);
            board.d.put(TOP, 17);
        });
        assert_eq!(res, 1);
        assert_eq!(b.d.get(BACK_SLOT), slot);
        let known_material = b.d.bytes(back, PIXELS);

        // Build a partial camera redraw in a contiguous interior band (pixels 2000..40000),
        // deliberately disjoint from all 8 SAMPLE_POS coordinates.
        let band_start = 2000usize;
        let band_end = 40_000usize;
        for &p in &SAMPLE_POS {
            assert!(p < band_start || p >= band_end, "partial band overlaps sample pos {p}");
        }
        let mut partial_buf = known_material.clone();
        let cam_band = stock_pattern(0x8202_cafe);
        partial_buf[band_start * 4..band_end * 4]
            .copy_from_slice(&cam_band[band_start * 4..band_end * 4]);
        let expected_band = partial_buf[band_start * 4..band_end * 4].to_vec();
        assert_ne!(expected_band, stock_back[band_start * 4..band_end * 4]);
        assert_ne!(expected_band, known_material[band_start * 4..band_end * 4]);

        b.d.write(back, &partial_buf);
        b.d.put(PENDING, 1);
        b.d.put(IDLE, 0x505);
        assert_eq!(b.call(PRESENT[1], PRESENT[1] + 4, &[0]), 1);
        assert_eq!(b.s(BUSY), 0);
        assert_eq!(b.s(VISIBLE), 0);
        assert!(b.d.bytes(front, PIXELS) == front_before);
        assert!(b.d.bytes(SERVICE_SLOT, PIXELS) == svc_guard);

        let after_back = b.d.bytes(back, PIXELS);
        assert!(
            after_back[band_start * 4..band_end * 4] == expected_band,
            "REGRESSION — partial camera redraw outside the 8 sampled positions was overwritten with stale saved stock pixels"
        );
        if b.d.get(FRONT_SLOT) == slot {
            // If flipped, untouched stale Material pixels outside the partial band must not leak.
            assert!(
                after_back[0..64] != known_material[0..64],
                "REGRESSION — flipped partial camera frame leaked untouched Material pixels"
            );
        }

        // Drain and verify full fresh camera frame flips cleanly + no post-recovery retouch.
        ms += 50;
        b.tick(ms);
        assert_eq!(b.s(FOCUS), 0);
        for (idx, seed) in [0x8202_1111_u32, 0x8202_2222_u32].into_iter().enumerate() {
            let rslot = b.d.get(BACK_SLOT);
            let rbuf = FRAMES[rslot as usize];
            let fresh_cam = stock_pattern(seed);
            b.d.write(rbuf, &fresh_cam);
            b.d.put(PENDING, 1);
            let pc = PRESENT[idx % 2];
            assert_eq!(b.call(pc, pc + 4, &[0]), 1);
            assert_eq!(b.d.get(FRONT_SLOT), rslot);
            assert_eq!(b.d.get(PENDING), 0);
            assert!(b.d.bytes(rbuf, PIXELS) == fresh_cam);
            assert!(b.d.bytes(SERVICE_SLOT, PIXELS) == svc_guard);
        }

        b.d.put(TOP, 43);
        ms += 50;
        b.tick(ms);
        ms += 2000;
        b.tick(ms);
        assert!(b.present(1, true) == expected_home);
    }

    // --- Subcase 3: Full fresh camera redraw coinciding with Material at ALL 8 sampled positions ---
    {
        let slot = b.d.get(BACK_SLOT);
        let front = FRAMES[1 - slot as usize];
        let back = FRAMES[slot as usize];
        let front_before = b.d.bytes(front, PIXELS);
        let stock_back = stock_pattern(0x8303_0003);
        let res = b.present_at_window_hit(1, 2, &stock_back, |board, buf| {
            assert_ne!(board.d.bytes(buf, 64), &stock_back[..64]);
            board.d.put(DMA, 0);
            board.d.put(TOP, 17);
        });
        assert_eq!(res, 1);
        assert_eq!(b.d.get(BACK_SLOT), slot);
        let known_material = b.d.bytes(back, PIXELS);

        // Full fresh camera frame whose background matches Material at all 8 SAMPLE_POS points.
        let mut coinciding_cam = stock_pattern(0x8303_beef);
        for &p in &SAMPLE_POS {
            coinciding_cam[p * 4..p * 4 + 4].copy_from_slice(&known_material[p * 4..p * 4 + 4]);
        }
        assert_ne!(coinciding_cam[64..128], known_material[64..128]);
        assert_ne!(coinciding_cam[64..128], stock_back[64..128]);

        b.d.write(back, &coinciding_cam);
        b.d.put(PENDING, 1);
        b.d.put(DMA, 0x8080);

        let mut flipped = false;
        for attempt in 0..=2usize {
            let pc = PRESENT[attempt % 2];
            assert_eq!(b.call(pc, pc + 4, &[0]), 1);
            assert_eq!(b.s(BUSY), 0);
            assert_eq!(b.s(VISIBLE), 0);
            assert!(b.d.bytes(front, PIXELS) == front_before);
            assert!(b.d.bytes(SERVICE_SLOT, PIXELS) == svc_guard);
            assert!(
                b.d.bytes(back, PIXELS) == coinciding_cam,
                "REGRESSION — fresh camera redraw coinciding at all 8 sample positions was clobbered by saved stock pixels"
            );
            if b.d.get(FRONT_SLOT) == slot {
                flipped = true;
                break;
            }
        }
        assert!(flipped, "fresh coinciding camera redraw never flipped to front");
        assert_eq!(b.d.get(PENDING), 0);

        // Post-recovery: drain and verify a subsequent fresh camera frame flips cleanly with no stale retouch.
        ms += 50;
        b.tick(ms);
        assert_eq!(b.s(FOCUS), 0);
        let rslot = b.d.get(BACK_SLOT);
        let rbuf = FRAMES[rslot as usize];
        let post_cam = stock_pattern(0x8303_feed);
        b.d.write(rbuf, &post_cam);
        b.d.put(PENDING, 1);
        assert_eq!(b.call(PRESENT[0], PRESENT[0] + 4, &[0]), 1);
        assert_eq!(b.d.get(FRONT_SLOT), rslot);
        assert_eq!(b.d.get(PENDING), 0);
        assert!(b.d.bytes(rbuf, PIXELS) == post_cam);
        assert!(b.d.bytes(SERVICE_SLOT, PIXELS) == svc_guard);

        b.d.put(TOP, 43);
        ms += 50;
        b.tick(ms);
        ms += 2000;
        b.tick(ms);
        assert!(b.present(0, true) == expected_home);
    }

    // --- Subcase 4: Sustained busy transitioning into a changed-format (RGB565) slot ---
    {
        let slot = b.d.get(BACK_SLOT);
        let front = FRAMES[1 - slot as usize];
        let back = FRAMES[slot as usize];
        let front_before = b.d.bytes(front, PIXELS);
        let stock_back = stock_pattern(0x8404_0004);
        let desc = DESC_BASE + slot * 8;
        let orig_fmt = b.d.get(desc + 4);
        let res = b.present_at_window_hit(0, 2, &stock_back, |board, buf| {
            assert_ne!(board.d.bytes(buf, 64), &stock_back[..64]);
            board.d.put(IDLE, 0);
            board.d.put(TOP, 17);
        });
        assert_eq!(res, 1);
        assert_eq!(b.d.get(BACK_SLOT), slot);
        // Two busy flip attempts while format is still 9.
        for _ in 0..2 {
            assert_eq!(b.call(PRESENT[0], PRESENT[0] + 4, &[0]), 1);
            assert_eq!(b.d.get(FRONT_SLOT), 1 - slot);
            assert!(b.d.bytes(front, PIXELS) == front_before);
        }
        // Format switches to RGB565 (7) and busy clears before next avh_present.
        let rgb565_bytes = b.d.bytes(back, PIXELS);
        b.d.put(desc + 4, (7 << 16) | 840);
        b.d.put(IDLE, 0x505);
        assert_eq!(b.call(PRESENT[1], PRESENT[1] + 4, &[0]), 1);
        assert_eq!(b.s(BUSY), 0);
        assert_eq!(b.s(VISIBLE), 0);
        assert!(
            b.d.bytes(back, PIXELS) == rgb565_bytes,
            "changed-format RGB565 slot overwritten after sustained busy"
        );
        assert!(b.d.bytes(front, PIXELS) == front_before);
        assert!(b.d.bytes(SERVICE_SLOT, PIXELS) == svc_guard);
        assert_ne!(
            b.d.get(FRONT_SLOT),
            slot,
            "REGRESSION — stale Material pixels flipped from changed-format RGB565 slot after sustained busy"
        );

        // Restore format 9, drain, verify fresh camera redraw flips cleanly + Home recovers.
        b.d.put(desc + 4, orig_fmt);
        ms += 50;
        b.tick(ms);
        assert_eq!(b.s(FOCUS), 0);
        let rslot = b.d.get(BACK_SLOT);
        let rbuf = FRAMES[rslot as usize];
        let fresh_cam = stock_pattern(0x8404_5555);
        b.d.write(rbuf, &fresh_cam);
        b.d.put(PENDING, 1);
        assert_eq!(b.call(PRESENT[0], PRESENT[0] + 4, &[0]), 1);
        assert_eq!(b.d.get(FRONT_SLOT), rslot);
        assert_eq!(b.d.get(PENDING), 0);
        assert!(b.d.bytes(rbuf, PIXELS) == fresh_cam);

        b.d.put(TOP, 43);
        ms += 50;
        b.tick(ms);
        ms += 2000;
        b.tick(ms);
        assert!(b.present(1, true) == expected_home);
    }

    "Continued interruption (sustained >4 busy flips, partial redraw outside 8 samples, 8-sample coinciding redraw, changed-format transition, post-recovery no-retouch) passed.".into()
}

/// Residual-slot and RGB565 service-transition safety regression:
/// 1) Successful Material present -> fresh normal camera flip -> partial redraw on the
///    former Material slot (no intervening full overwrite) must not leak residual Material;
///    a subsequent full stock/camera redraw must present cleanly.
/// 2) Interrupted copy + format change to full valid RGB565 service redraw (0xc4e00 bytes)
///    with proper format-7 descriptors must yield to service without starvation or writes
///    to changed-format/service/active slots; returning to 32-bit with partial upper/lower
///    redraws must not leak old UI, followed by a clean full 32-bit redraw with focus dropped.
/// 3) Even after focus has been dropped: a partial redraw modifying every 8x8/linear sample
///    and all 16 (4x4) regions while leaving an untouched 30x30 non-uniform Material patch
///    must not leak Material, whereas a full priority redraw matching background at scattered
///    points (including all 4 corners) must preserve fresh data and flip cleanly.
fn residual_slot_and_service_safety(image: &[u8], state: u32) -> String {
    const W: usize = 840;
    const H: usize = 480;
    const GRID_ROWS: [usize; 8] = [0, 68, 137, 205, 274, 342, 411, 479];
    const GRID_COLS: [usize; 8] = [0, 120, 240, 360, 480, 600, 720, 839];

    let patch_bytes = |frame: &[u8], x0: usize, y0: usize, w: usize, h: usize| -> Vec<u8> {
        let mut out = Vec::with_capacity(w * h * 4);
        for y in y0..y0 + h {
            let off = (y * W + x0) * 4;
            out.extend_from_slice(&frame[off..off + w * 4]);
        }
        out
    };
    let copy_patch = |dst: &mut [u8], src: &[u8], x0: usize, y0: usize, w: usize, h: usize| {
        for y in y0..y0 + h {
            let off = (y * W + x0) * 4;
            dst[off..off + w * 4].copy_from_slice(&src[off..off + w * 4]);
        }
    };

    let b = Board::init(image, state);
    b.start();
    let expected_home = b.present(0, true);
    let svc_guard = vec![0x77u8; PIXELS];
    b.d.write(SERVICE_SLOT, &svc_guard);
    let mut ms = 3600u32;

    // --- Part 1: Successful Material -> fresh camera flip -> partial redraw on former Material slot ---
    {
        let mat_slot = b.d.get(FRONT_SLOT);
        let cam_slot = b.d.get(BACK_SLOT);
        assert_eq!(cam_slot, 1 - mat_slot);
        let known_material = b.d.bytes(FRAMES[mat_slot as usize], PIXELS);

        // Switch to camera and drop Material focus.
        b.d.put(TOP, 17);
        ms += 50;
        b.tick(ms);
        assert_eq!(b.s(FOCUS), 0);
        assert_eq!(b.s(VISIBLE), 0);

        // Fresh full camera frame flips into cam_slot, leaving mat_slot inactive with Material pixels.
        let cam_frame = stock_pattern(0x9101_0001);
        b.d.write(FRAMES[cam_slot as usize], &cam_frame);
        b.d.put(PENDING, 1);
        assert_eq!(b.call(PRESENT[1], PRESENT[1] + 4, &[0]), 1);
        assert_eq!(b.d.get(FRONT_SLOT), cam_slot);
        assert_eq!(b.d.get(BACK_SLOT), mat_slot);
        assert_eq!(b.d.get(PENDING), 0);
        assert!(b.d.bytes(FRAMES[cam_slot as usize], PIXELS) == cam_frame);
        assert!(b.d.bytes(SERVICE_SLOT, PIXELS) == svc_guard);

        // Partial camera HUD redraw on former Material slot (rows 40..120 only; rest still Material).
        let mut partial_cam = b.d.bytes(FRAMES[mat_slot as usize], PIXELS);
        let hud_full = stock_pattern(0x9101_cafe);
        copy_patch(&mut partial_cam, &hud_full, 0, 40, W, 80);
        let expected_hud = patch_bytes(&partial_cam, 0, 40, W, 80);
        let untouched_mat = patch_bytes(&known_material, 200, 200, 64, 64);

        b.d.write(FRAMES[mat_slot as usize], &partial_cam);
        b.d.put(PENDING, 1);
        assert_eq!(b.call(PRESENT[0], PRESENT[0] + 4, &[0]), 1);
        assert_eq!(b.s(BUSY), 0);
        assert_eq!(b.s(VISIBLE), 0);
        assert!(
            b.d.bytes(FRAMES[cam_slot as usize], PIXELS) == cam_frame,
            "active camera front buffer modified during partial redraw on former Material slot"
        );
        assert!(b.d.bytes(SERVICE_SLOT, PIXELS) == svc_guard);
        let after_mat_slot = b.d.bytes(FRAMES[mat_slot as usize], PIXELS);
        assert!(
            patch_bytes(&after_mat_slot, 0, 40, W, 80) == expected_hud,
            "fresh partial camera HUD overwritten on former Material slot"
        );
        if b.d.get(FRONT_SLOT) == mat_slot {
            assert!(
                patch_bytes(&after_mat_slot, 200, 200, 64, 64) != untouched_mat,
                "REGRESSION — residual Material frame leaked after normal camera flip + partial redraw"
            );
        }

        // Full stock/camera redraw into current BACK_SLOT must succeed cleanly.
        let rslot = b.d.get(BACK_SLOT);
        let pfront = FRAMES[1 - rslot as usize];
        let pfront_before = b.d.bytes(pfront, PIXELS);
        let full_cam = stock_pattern(0x9101_beef);
        b.d.write(FRAMES[rslot as usize], &full_cam);
        b.d.put(PENDING, 1);
        assert_eq!(b.call(PRESENT[1], PRESENT[1] + 4, &[0]), 1);
        assert_eq!(b.d.get(FRONT_SLOT), rslot);
        assert_eq!(b.d.get(PENDING), 0);
        assert!(b.d.bytes(FRAMES[rslot as usize], PIXELS) == full_cam);
        assert!(b.d.bytes(pfront, PIXELS) == pfront_before);

        b.d.put(TOP, 43);
        ms += 50;
        b.tick(ms);
        ms += 2000;
        b.tick(ms);
        assert!(b.present(0, true) == expected_home);
    }

    // --- Part 2: Interrupted copy -> full valid RGB565 service redraw (0xc4e00 B) -> return to 32-bit ---
    {
        let slot = b.d.get(BACK_SLOT);
        let front = FRAMES[1 - slot as usize];
        let back = FRAMES[slot as usize];
        let front_before = b.d.bytes(front, PIXELS); // Material Home currently on front
        let stock_back = stock_pattern(0x9202_0002);
        let orig_fmt0 = b.d.get(DESC_BASE + 4);
        let orig_fmt1 = b.d.get(DESC_BASE + 12);
        let orig_pfmt = b.d.get(PRESENTER_FMT);

        let res = b.present_at_window_hit(0, 2, &stock_back, |board, buf| {
            assert_ne!(board.d.bytes(buf, 64), &stock_back[..64]);
            board.d.put(IDLE, 0);
            board.d.put(TOP, 17);
        });
        assert_eq!(res, 1);
        assert_eq!(b.d.get(BACK_SLOT), slot);
        assert!(b.d.bytes(front, PIXELS) == front_before);
        let tail_material = b.d.bytes(back + RGB565_BYTES as u32, PIXELS - RGB565_BYTES);

        // Configure proper RGB565 (format 7) descriptors and write a full fresh 0xc4e00-byte service frame.
        b.d.put(DESC_BASE + 4, (7 << 16) | 840);
        b.d.put(DESC_BASE + 12, (7 << 16) | 840);
        b.d.put(PRESENTER_FMT, 7);
        let rgb565_frame = stock_pattern(0x9202_5650)[..RGB565_BYTES].to_vec();
        b.d.write(back, &rgb565_frame);
        b.d.put(PENDING, 1);
        b.d.put(IDLE, 0x505);

        assert_eq!(b.call(PRESENT[1], PRESENT[1] + 4, &[0]), 1);
        assert_eq!(b.s(BUSY), 0);
        assert_eq!(b.s(VISIBLE), 0);
        assert_eq!(
            b.d.get(FRONT_SLOT),
            slot,
            "REGRESSION — fresh valid RGB565 service redraw starved after interrupted copy"
        );
        assert_eq!(b.d.get(BACK_SLOT), 1 - slot);
        assert_eq!(b.d.get(PENDING), 0);
        assert!(
            b.d.bytes(back, RGB565_BYTES) == rgb565_frame,
            "changed-format RGB565 service frame overwritten"
        );
        assert!(
            b.d.bytes(back + RGB565_BYTES as u32, PIXELS - RGB565_BYTES) == tail_material,
            "bytes past RGB565 frame overwritten in changed-format slot"
        );
        assert!(b.d.bytes(front, PIXELS) == front_before, "active front slot overwritten");
        assert!(b.d.bytes(SERVICE_SLOT, PIXELS) == svc_guard, "service slot 3 overwritten");

        // Return to 32-bit format 9 and drop focus via UI drain.
        b.d.put(DESC_BASE + 4, orig_fmt0);
        b.d.put(DESC_BASE + 12, orig_fmt1);
        b.d.put(PRESENTER_FMT, orig_pfmt);
        ms += 50;
        b.tick(ms);
        assert_eq!(b.s(FOCUS), 0);

        // Partial UPPER redraw (rows 0..240) on 1-slot (still holding old Material front_before in rows 240..480).
        let s_a = b.d.get(BACK_SLOT);
        assert_eq!(s_a, 1 - slot);
        let mut partial_upper = b.d.bytes(FRAMES[s_a as usize], PIXELS);
        let upper_src = stock_pattern(0x9202_a001);
        copy_patch(&mut partial_upper, &upper_src, 0, 0, W, H / 2);
        let old_lower_mat = patch_bytes(&front_before, 100, 300, 64, 64);
        b.d.write(FRAMES[s_a as usize], &partial_upper);
        b.d.put(PENDING, 1);
        assert_eq!(b.call(PRESENT[0], PRESENT[0] + 4, &[0]), 1);
        assert!(b.d.bytes(SERVICE_SLOT, PIXELS) == svc_guard);
        if b.d.get(FRONT_SLOT) == s_a {
            let flipped = b.d.bytes(FRAMES[s_a as usize], PIXELS);
            assert!(
                patch_bytes(&flipped, 100, 300, 64, 64) != old_lower_mat,
                "REGRESSION — return from RGB565 to 32-bit leaked old Material in lower half"
            );
        }

        // Full 32-bit redraw rotates BACK_SLOT back to `slot` (which holds RGB565 in lower 0xc4e00
        // and old Material `tail_material` in upper 0xc4e00..PIXELS).
        let rot_slot = b.d.get(BACK_SLOT);
        let full_rot = stock_pattern(0x9202_b002);
        b.d.write(FRAMES[rot_slot as usize], &full_rot);
        b.d.put(PENDING, 1);
        assert_eq!(b.call(PRESENT[1], PRESENT[1] + 4, &[0]), 1);
        assert_eq!(b.d.get(FRONT_SLOT), rot_slot);
        assert!(b.d.bytes(FRAMES[rot_slot as usize], PIXELS) == full_rot);

        // If `slot` is now BACK_SLOT, test partial UPPER redraw leaving old Material tail in rows 240..480.
        if b.d.get(BACK_SLOT) == slot {
            let mut partial_lower_old = b.d.bytes(back, PIXELS);
            let top_src = stock_pattern(0x9202_c003);
            copy_patch(&mut partial_lower_old, &top_src, 0, 0, W, H / 2);
            b.d.write(back, &partial_lower_old);
            b.d.put(PENDING, 1);
            assert_eq!(b.call(PRESENT[0], PRESENT[0] + 4, &[0]), 1);
            if b.d.get(FRONT_SLOT) == slot {
                assert!(
                    b.d.bytes(back + RGB565_BYTES as u32, PIXELS - RGB565_BYTES) != tail_material,
                    "REGRESSION — return from RGB565 to 32-bit leaked old Material tail"
                );
            }
        }

        // Controlled full 32-bit redraw with FOCUS == 0 must succeed cleanly.
        let final_slot = b.d.get(BACK_SLOT);
        let full_32 = stock_pattern(0x9202_d004);
        b.d.write(FRAMES[final_slot as usize], &full_32);
        b.d.put(PENDING, 1);
        assert_eq!(b.call(PRESENT[1], PRESENT[1] + 4, &[0]), 1);
        assert_eq!(b.d.get(FRONT_SLOT), final_slot);
        assert_eq!(b.d.get(PENDING), 0);
        assert!(b.d.bytes(FRAMES[final_slot as usize], PIXELS) == full_32);

        b.d.put(TOP, 43);
        ms += 50;
        b.tick(ms);
        ms += 2000;
        b.tick(ms);
        assert!(b.present(0, true) == expected_home);
    }

    // --- Part 3: Focus dropped after interruption; 30x30 non-uniform Material patch vs scattered full redraw ---
    {
        // 3A: Partial redraw modifying every 8x8/linear sample and all 16 (4x4) regions,
        // leaving one untouched 30x30 non-uniform Material patch.
        let slot = b.d.get(BACK_SLOT);
        let front = FRAMES[1 - slot as usize];
        let back = FRAMES[slot as usize];
        let front_before = b.d.bytes(front, PIXELS);
        let stock_back = stock_pattern(0x9303_0001);
        let res = b.present_at_window_hit(0, 2, &stock_back, |board, buf| {
            assert_ne!(board.d.bytes(buf, 64), &stock_back[..64]);
            board.d.put(IDLE, 0);
            board.d.put(TOP, 17);
        });
        assert_eq!(res, 1);
        assert_eq!(b.d.get(BACK_SLOT), slot);
        let known_material = b.d.bytes(back, PIXELS);

        // Drop focus BEFORE the follow-up present.
        ms += 50;
        b.tick(ms);
        assert_eq!(b.s(FOCUS), 0);

        // Locate a 30x30 patch disjoint from all 64 8x8 grid points & 8 linear points with >= 8 distinct colors.
        let mut chosen = None;
        'find_patch: for y0 in (10..H - 35).step_by(12) {
            if GRID_ROWS.iter().any(|&r| r >= y0 && r < y0 + 30) {
                continue;
            }
            for x0 in (10..W - 35).step_by(12) {
                if GRID_COLS.iter().any(|&c| c >= x0 && c < x0 + 30) {
                    continue;
                }
                let p = patch_bytes(&known_material, x0, y0, 30, 30);
                let mut uniq = BTreeSet::new();
                for px in p.chunks_exact(4) {
                    uniq.insert([px[0], px[1], px[2], px[3]]);
                    if uniq.len() >= 8 {
                        chosen = Some((x0, y0, p));
                        break 'find_patch;
                    }
                }
            }
        }
        let (px0, py0, mat_patch) =
            chosen.expect("could not find non-uniform 30x30 Material patch disjoint from 8x8 grid");

        // Fresh camera pixels cover every 8x8 sample, every linear sample, and all 16 (4x4) regions,
        // leaving only the 30x30 non-uniform Material patch untouched.
        let mut partial_with_30x30 = stock_pattern(0x9303_cafe);
        copy_patch(&mut partial_with_30x30, &known_material, px0, py0, 30, 30);
        b.d.write(back, &partial_with_30x30);
        b.d.put(PENDING, 1);
        b.d.put(IDLE, 0x505);

        assert_eq!(b.call(PRESENT[1], PRESENT[1] + 4, &[0]), 1);
        assert_eq!(b.s(BUSY), 0);
        assert_eq!(b.s(VISIBLE), 0);
        assert!(b.d.bytes(front, PIXELS) == front_before);
        assert!(b.d.bytes(SERVICE_SLOT, PIXELS) == svc_guard);
        if b.d.get(FRONT_SLOT) == slot {
            let flipped = b.d.bytes(back, PIXELS);
            assert!(
                patch_bytes(&flipped, px0, py0, 30, 30) != mat_patch,
                "REGRESSION — untouched 30x30 non-uniform Material patch leaked despite all 8x8 samples & 16 regions changed"
            );
        }

        // Controlled full redraw after focus dropped must succeed cleanly.
        let rslot = b.d.get(BACK_SLOT);
        let full_after = stock_pattern(0x9303_feed);
        b.d.write(FRAMES[rslot as usize], &full_after);
        b.d.put(PENDING, 1);
        assert_eq!(b.call(PRESENT[0], PRESENT[0] + 4, &[0]), 1);
        assert_eq!(b.d.get(FRONT_SLOT), rslot);
        assert_eq!(b.d.get(PENDING), 0);
        assert!(b.d.bytes(FRAMES[rslot as usize], PIXELS) == full_after);

        b.d.put(TOP, 43);
        ms += 50;
        b.tick(ms);
        ms += 2000;
        b.tick(ms);
        assert!(b.present(1, true) == expected_home);

        // 3B: Full priority redraw matching Material background at 4 scattered corners passes even with FOCUS == 0.
        let slot2 = b.d.get(BACK_SLOT);
        let front2 = FRAMES[1 - slot2 as usize];
        let back2 = FRAMES[slot2 as usize];
        let front2_before = b.d.bytes(front2, PIXELS);
        let stock_back2 = stock_pattern(0x9303_0002);
        let res2 = b.present_at_window_hit(0, 2, &stock_back2, |board, buf| {
            assert_ne!(board.d.bytes(buf, 64), &stock_back2[..64]);
            board.d.put(DMA, 0);
            board.d.put(TOP, 17);
        });
        assert_eq!(res2, 1);
        assert_eq!(b.d.get(BACK_SLOT), slot2);
        let known_mat2 = b.d.bytes(back2, PIXELS);

        ms += 50;
        b.tick(ms);
        assert_eq!(b.s(FOCUS), 0);

        let mut scattered_full = stock_pattern(0x9303_7777);
        for &(cx, cy) in &[(0usize, 0usize), (W - 1, 0), (0, H - 1), (W - 1, H - 1)] {
            let off = (cy * W + cx) * 4;
            scattered_full[off..off + 4].copy_from_slice(&known_mat2[off..off + 4]);
        }
        b.d.write(back2, &scattered_full);
        b.d.put(PENDING, 1);
        b.d.put(DMA, 0x8080);

        assert_eq!(b.call(PRESENT[1], PRESENT[1] + 4, &[0]), 1);
        assert_eq!(b.s(BUSY), 0);
        assert_eq!(b.s(VISIBLE), 0);
        assert!(b.d.bytes(front2, PIXELS) == front2_before);
        assert!(b.d.bytes(SERVICE_SLOT, PIXELS) == svc_guard);
        assert!(
            b.d.bytes(back2, PIXELS) == scattered_full,
            "full priority redraw with scattered background matches was overwritten"
        );
        assert_eq!(
            b.d.get(FRONT_SLOT),
            slot2,
            "REGRESSION — full priority redraw with scattered background matches failed to flip after focus drop"
        );
        assert_eq!(b.d.get(PENDING), 0);

        b.d.put(TOP, 43);
        ms += 50;
        b.tick(ms);
        ms += 2000;
        b.tick(ms);
        assert!(b.present(0, true) == expected_home);
    }

    "Residual Material slot, RGB565 service redraw/return, 30x30 patch containment and scattered full redraw after focus drop passed.".into()
}

fn delayed_contact_release_and_queue_contention(image: &[u8], state: u32) -> String {
    let b = Board::init(image, state);
    b.start();
    b.present(0, true);

    // Case A: queue contention while compositor holds state.busy == 1.
    // Dispatched touches must stay queued across a contended avh_drain and execute once busy clears.
    b.set_s(BUSY, 1);
    b.dispatch_swallowed(3200, 0, 44, 144);
    b.dispatch_swallowed(3260, 1, 44, 144);
    b.tick(3260); // enter() fails while busy==1; queued contacts must survive
    assert_eq!(b.s(PAGE), 0);
    assert_eq!(b.s(DIRTY), 0);
    b.set_s(BUSY, 0);
    b.tick(3280);
    assert_eq!(b.s(PAGE), 1, "queued tap lost during state.busy contention");
    assert_eq!(b.s(DIRTY), 1);
    b.present(1, true);

    // Case B: multi-contact drag batched in queue before single avh_drain.
    let rev = b.s(REVISION);
    let sound = b.s(SOUND);
    b.dispatch_swallowed(3400, 0, 128, 141);
    b.dispatch_swallowed(3430, 0, 128, 110);
    b.dispatch_swallowed(3460, 1, 128, 110);
    assert_eq!(b.s(REVISION), rev, "contacts processed before avh_drain");
    b.tick(3470);
    assert_ne!(b.s(REVISION), rev, "batched drag did not apply in FIFO order");
    assert_ne!(b.s(SOUND), sound);
    assert_eq!(b.s(PRESSED), 0);
    b.present(0, true);

    // Case C: out-of-bounds / negative coordinates cancel an active drag.
    let rev = b.s(REVISION);
    let sound = b.s(SOUND);
    b.touch(3600, 0, 128, 141);
    b.touch(3630, 0, 128, 210);
    assert_eq!(b.s(PRESSED), 1);
    b.dispatch_raw_swallowed(3650, 2, 840, 210); // x == WIDTH (out of bounds)
    b.tick(3650);
    assert_eq!(b.s(PRESSED), 0, "out-of-bounds x did not cancel drag");
    b.touch(3680, 1, 128, 210);
    assert_eq!(b.s(REVISION), rev);
    assert_eq!(b.s(SOUND), sound);
    b.present(1, true); // clear dirty cancel frame before starting next drag

    b.touch(3720, 0, 128, 141);
    assert_eq!(b.s(PRESSED), 1);
    b.dispatch_raw_swallowed(3740, 2, u32::MAX, 141); // negative signed x
    b.tick(3740);
    assert_eq!(b.s(PRESSED), 0, "negative x did not cancel drag");
    b.touch(3760, 1, 128, 141);
    assert_eq!(b.s(REVISION), rev);

    // Case D: queue overflow (> 8 contacts before avh_drain) sets LOST and releases cleanly.
    for i in 0..8u32 {
        b.dispatch_swallowed(3900 + i * 10, 0, 128, 141 + i);
        assert_eq!(b.s(LOST), 0, "overflow triggered early at count {}", i + 1);
    }
    b.dispatch_swallowed(3990, 0, 128, 160); // 9th contact overflows queue
    assert_eq!(b.s(LOST), 1, "9th queued contact did not mark LOST");
    b.tick(4000);
    assert_eq!(b.s(FOCUS), 0);
    assert_eq!(b.s(VISIBLE), 0);
    assert_eq!(b.s(SURFACE), 0);
    assert_eq!(b.s(LOST), 0);
    b.present(1, false);
    // Finish the claimed contact so subsequent touches are fresh.
    b.dispatch_swallowed(4020, 1, 128, 160);
    assert_eq!(b.s(CLAIMED), 0);

    // Re-open after overflow release.
    b.tick(4100);
    b.tick(6100);
    b.present(0, true);

    // Case E: delayed contact stale on dequeue (> 3000ms across u32::MAX wrap).
    // Outcome-based check: stale tap must not navigate page, and session must either
    // settle/release immediately on that drain or mark LOST and release on the next cycle.
    let t_q = u32::MAX - 500;
    b.dispatch_swallowed(t_q, 0, 44, 237);
    b.dispatch_swallowed(t_q.wrapping_add(40), 1, 44, 237);
    b.tick(t_q.wrapping_add(3001));
    assert_eq!(b.s(PAGE), 1, "stale queued tap should not navigate page");
    assert!(
        (b.s(FOCUS) == 0 && b.s(VISIBLE) == 0 && b.s(SURFACE) == 0) || b.s(LOST) == 1,
        "stale queued contact neither released immediately nor marked LOST"
    );
    b.present(1, false);
    assert_eq!(b.s(VISIBLE), 0);
    b.tick(t_q.wrapping_add(3050));
    assert_eq!(b.s(FOCUS), 0);
    assert_eq!(b.s(SURFACE), 0);
    assert_eq!(b.s(LOST), 0);

    // Re-open, Case F: owner switches to camera while contacts are queued.
    b.tick(10000);
    b.tick(12000);
    b.present(0, true);
    b.dispatch_swallowed(12100, 0, 44, 237);
    b.dispatch_swallowed(12140, 1, 44, 237);
    b.d.put(TOP, 17);
    b.tick(12150);
    assert_eq!(b.s(FOCUS), 0);
    assert_eq!(b.s(VISIBLE), 0);
    assert_eq!(b.s(PAGE), 1, "queued tap executed after camera took over");

    // Re-open, Case G: delayed release continuation suppression across MOVE and UP after interruption.
    b.d.put(TOP, 43);
    b.tick(12200);
    b.tick(14200);
    b.present(1, true);
    b.touch(14300, 0, 200, 200);
    assert_eq!(b.s(CLAIMED), 1);
    assert_eq!(b.s(PRESSED), 1);
    b.d.put(TOP, 17);
    b.tick(14320);
    assert_eq!(b.s(FOCUS), 0);
    assert_eq!(b.s(CLAIMED), 1, "claimed must survive release until UP");
    // MOVE (kind == 2) must be swallowed and keep CLAIMED == 1.
    b.dispatch_raw_swallowed(14340, 2, 220, 200);
    assert_eq!(b.s(CLAIMED), 1);
    // UP (kind == 1) must be swallowed and clear CLAIMED == 0.
    b.dispatch_swallowed(14360, 1, 220, 200);
    assert_eq!(b.s(CLAIMED), 0);
    // Fresh DOWN on camera must forward to stock.
    b.produce(0, 220, 200);
    b.forward(0);

    // Case H: delayed release continuation suppression after permanent DISABLED == 1
    // (triggered within the 3000ms claimed freshness window so both old and new controllers agree).
    let b2 = Board::init(image, state);
    b2.start();
    b2.present(0, true);
    b2.touch(3200, 0, 200, 200);
    assert_eq!(b2.s(CLAIMED), 1);
    assert_eq!(b2.s(PRESSED), 1);
    // Trigger permanent disable via corrupted stack guard on the next in-flight contact (50ms later).
    b2.d.put(FLOOR, 0x1234_5678);
    b2.touch(3250, 0, 210, 200);
    assert_eq!(b2.s(DISABLED), 1);
    assert_eq!(b2.s(CLAIMED), 1);
    b2.dispatch_raw_swallowed(3270, 2, 215, 200);
    assert_eq!(b2.s(CLAIMED), 1);
    b2.dispatch_swallowed(3290, 1, 215, 200);
    assert_eq!(b2.s(CLAIMED), 0);
    b2.produce(0, 215, 200);
    b2.d.put(TICK_MS, 3310);
    b2.forward(0);

    "Delayed contact, queue contention (busy lease, FIFO batching, overflow, stale wrap, OOB cancel) and continuation release suppression passed.".into()
}

fn worker_limit() -> usize {
    let jobs = env::var("JOBS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or_else(|| {
            thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1)
        });
    let Some(value) = env::var_os("AVH_NATIVE_JOBS") else {
        return jobs;
    };
    let limit = value
        .to_str()
        .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or_else(|| {
            eprintln!("AVH_NATIVE_JOBS must be a positive integer.");
            process::exit(2);
        });
    jobs.min(limit)
}

// Live diagnostics stay separate from the ordered, packaged stdout report.
struct Progress {
    file: Mutex<fs::File>,
    started: Instant,
}

impl Progress {
    fn from_env() -> Option<Self> {
        let path = env::var_os("AVH_NATIVE_PROGRESS")?;
        let file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap_or_else(|err| {
                eprintln!("Cannot create fresh AVH_NATIVE_PROGRESS file {path:?}: {err}");
                process::exit(2);
            });
        Some(Self { file: Mutex::new(file), started: Instant::now() })
    }

    fn record(&self, event: std::fmt::Arguments<'_>) {
        let mut file = self.file.lock().unwrap_or_else(|err| err.into_inner());
        let result = writeln!(file, "{}ms {event}", self.started.elapsed().as_millis())
            .and_then(|()| file.flush());
        // Preserve the original assertion if a failure report also fails.
        if !thread::panicking() {
            result.expect("failed to write AVH_NATIVE_PROGRESS");
        }
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        if thread::panicking() {
            self.record(format_args!("FAIL native-check"));
        }
    }
}

/// Once Material holds both slots, a drain flips its own frame through stock's
/// flush instead of requesting a stock repaint. The base fixture leaves the
/// graphics layer uninitialized, so every other scenario takes the repaint.
fn direct_flip(image: &[u8], state: u32) -> String {
    const GFX: u32 = 0xa031_5920;
    const INVALIDATE: u32 = 0x1d1b88;
    let b = Board::init(image, state);
    b.start();
    b.present(0, true);
    b.present(1, true);
    // Stock's graphics layer is up, with its own static semaphore.
    b.d.put(GFX + 0xf4, 2);
    b.d.put(GFX + 0xf8, 1);
    b.d.put(STOCK_GFX_SEM, 1);

    // The Rust rail enables press feedback after six real-time intervals.
    for i in 1..=10 {
        b.tick(3000 + i * 17);
        if b.s(DIRTY) != 0 {
            b.present(0, true);
        }
    }
    // Send one touch sample and report whether the drain flipped a frame and
    // how many stock repaints it asked for.
    let sample = |ms, kind, x, y| {
        let slot = b.d.get(BACK_SLOT);
        let front = b.d.bytes(FRAMES[1 - slot as usize], PIXELS);
        let back = b.d.bytes(FRAMES[slot as usize], PIXELS);
        let mut repaints = 0;
        b.d.with_code_hook(
            B + INVALIDATE,
            B + INVALIDATE,
            |_| repaints += 1,
            || b.touch(ms, kind, x, y),
        );
        assert!(
            b.d.bytes(FRAMES[1 - slot as usize], PIXELS) == front,
            "wrote into the displayed buffer"
        );
        assert_eq!(b.s(BUSY), 0);
        let flipped = b.d.get(FRONT_SLOT) == slot;
        if flipped {
            assert_eq!(b.d.get(BACK_SLOT), 1 - slot);
            assert_eq!(b.d.get(PENDING), 0);
            let mut screen = b.d.bytes(FRAMES[slot as usize], PIXELS);
            assert!(screen != front, "flip without a visible change at {ms}");
            for p in screen.chunks_exact_mut(4) {
                p.swap(0, 2);
            }
            assert!(
                screen == b.d.bytes(b.s(SURFACE), PIXELS),
                "flipped scanout differs from Rust pixels"
            );
            assert_eq!((b.s(DIRTY), b.s(VISIBLE)), (0, 1));
        } else {
            assert!(
                b.d.bytes(FRAMES[slot as usize], PIXELS) == back,
                "wrote a slot without flipping it"
            );
        }
        (flipped, repaints)
    };

    // A press highlight and the page it opens both reach the screen in the
    // drain that received them, with no stock repaint.
    assert_eq!(sample(3200, 0, 44, 144), (true, 0));
    assert_eq!(sample(3217, 1, 44, 144), (true, 0));
    assert_eq!(b.s(PAGE), 1);
    b.tick(3500); // Finish the slide before editing EQ.
    assert_eq!(sample(3517, 0, 128, 141), (true, 0));
    assert_eq!(sample(3534, 0, 128, 109), (true, 0));
    assert_eq!(sample(3550, 1, 128, 109), (true, 0));

    // A pending stock draw and a busy accelerator require the normal repaint.
    b.d.put(PENDING, 1);
    assert_eq!(sample(3600, 0, 182, 141), (false, 1));
    assert_eq!((b.s(DIRTY), b.d.get(PENDING)), (1, 1));
    b.present(0, true);
    assert_eq!(sample(3617, 1, 182, 141), (true, 0));
    b.d.put(IDLE, 0);
    assert_eq!(sample(3650, 0, 128, 141), (false, 1));
    b.d.put(IDLE, 0x505);
    b.present(0, true);
    assert_eq!(sample(3667, 1, 128, 141), (true, 0));

    // A clean new back buffer has no surviving mixed Material tile. Refuse
    // the direct copy even if the old per-slot flags and Home still match.
    let back = FRAMES[b.d.get(BACK_SLOT) as usize];
    b.d.write(back, &stock_pattern(0xd1ec_7000));
    assert_eq!(sample(3700, 0, 182, 141), (false, 1));
    b.present(0, true);
    assert_eq!(sample(3717, 1, 182, 141), (true, 0));

    // Camera priority can arrive while waiting for the graphics semaphore.
    // Intercept the stock call site after lock acquisition, before avh_present.
    let mut callbacks = 0;
    let site = B + PRESENT[0];
    let result = b.d.with_code_hook(
        site,
        site,
        |_| {
            callbacks += 1;
            b.d.write(0xa040_3ade, &[1]);
        },
        || sample(3750, 0, 128, 141),
    );
    assert_eq!(callbacks, 1);
    assert_eq!(result, (false, 1));
    assert_eq!(b.d.get(PENDING), 0);
    assert_eq!((b.s(VISIBLE), b.s(LOST)), (0, 1));
    b.d.write(0xa040_3ade, &[0]);
    b.touch(3767, 1, 128, 141);
    assert_eq!(b.s(FOCUS), 0);
    "Rail press, release and EQ moves flipped through stock in the same drain. Pending draws, busy graphics, missing Material pixels and camera takeover respected.".into()
}

fn main() {
    let mut args = env::args_os().skip(1);
    let path = args.next().expect("usage: native-check <image> <capture-dir> <state-decimal>");
    let dir = PathBuf::from(args.next().expect("missing fresh capture directory argument"));
    let state: u32 = args
        .next()
        .expect("missing state decimal address argument")
        .to_str()
        .expect("state address must be UTF-8 decimal")
        .parse()
        .expect("invalid decimal state address");
    assert!(args.next().is_none(), "expected exactly 3 arguments: image, capture-dir, state");

    let workers = worker_limit();
    let progress = Progress::from_env();
    let image = fs::read(path).expect("failed to read AVH image");
    assert!(
        (LOCAL_BASE..FLOOR).contains(&state) && state % 4 == 0,
        "state address {state:#x} outside controller RAM"
    );
    let meta = verify_packaged_sites(&image);
    verify_stock_bindings(&image, meta.avh_call);
    #[cfg(controller_vm)]
    if dir == Path::new("vm") || dir == Path::new("vm-test") {
        return controller_vm::run(&image, state, dir == Path::new("vm-test"));
    }
    fs::create_dir(&dir).expect("capture directory must not already exist");

    use native_services::ports;
    type CaseFn = Box<dyn FnOnce(&[u8], u32, &Path, PackagedMeta) -> String + Send>;
    let cases: Vec<(&'static str, CaseFn)> = vec![
        ("system-settings", Box::new(|img, st, _, m| ports::settings(img, st, m.avh_call))),
        ("mixtrax", Box::new(|img, st, _, m| ports::mixtrax(img, st, m.avh_call))),
        ("guidance", Box::new(|img, st, _, m| ports::guidance_volume(img, st, m.avh_call))),
        ("video-settings", Box::new(|img, st, _, m| ports::video_settings(img, st, m.avh_call))),
        ("steering", Box::new(|img, st, _, m| ports::steering(img, st, m.avh_call))),
        ("interactions", Box::new(|img, st, d, _| interactions(img, st, d))),
        ("settings", Box::new(|img, st, d, _| settings(img, st, d))),
        ("early-stock-touch", Box::new(|img, st, _, _| early_stock_touch(img, st))),
        ("timeouts-clock-wrap", Box::new(|img, st, _, _| timeouts_and_clock_wrap(img, st))),
        ("low-memory", Box::new(|img, st, _, m| low_memory(img, st, m))),
        ("guard-fault", Box::new(|img, st, _, m| guard_and_fault_retirement(img, st, m))),
        ("busy-graphics", Box::new(|img, st, _, _| busy_graphics(img, st))),
        ("wrong-format", Box::new(|img, st, _, _| no_wrong_format_writes(img, st))),
        ("popup-camera-mid-frame", Box::new(|img, st, _, _| popup_and_camera_mid_frame(img, st))),
        (
            "mid-frame-busy-stale-flip",
            Box::new(|img, st, _, _| mid_frame_busy_stale_flip(img, st)),
        ),
        (
            "continued-interruption",
            Box::new(|img, st, _, _| continued_interruption(img, st)),
        ),
        (
            "residual-slot-and-service-safety",
            Box::new(|img, st, _, _| residual_slot_and_service_safety(img, st)),
        ),
        ("direct-flip", Box::new(|img, st, _, _| direct_flip(img, st))),
        (
            "window-mapping",
            Box::new(|img, st, _, _| native_display::window_mapping(img, st)),
        ),
        ("neon-gate", Box::new(|img, st, _, _| native_display::neon_gate(img, st))),
        (
            "slot-damage",
            Box::new(|img, st, _, _| native_display::slot_damage(img, st)),
        ),
        (
            "slot-damage/stock-window",
            Box::new(|img, st, _, _| on_stock_window(|| native_display::slot_damage(img, st))),
        ),
        (
            "lost-partial-copy",
            Box::new(|img, st, _, _| native_display::lost_partial_copy(img, st)),
        ),
        (
            "lost-partial-copy/stock-window",
            Box::new(|img, st, _, _| on_stock_window(|| native_display::lost_partial_copy(img, st))),
        ),
        (
            "direct-flip/stock-window",
            Box::new(|img, st, _, _| on_stock_window(|| direct_flip(img, st))),
        ),
        (
            "popup-camera-mid-frame/stock-window",
            Box::new(|img, st, _, _| on_stock_window(|| popup_and_camera_mid_frame(img, st))),
        ),
        (
            "residual-slot/stock-window",
            Box::new(|img, st, _, _| on_stock_window(|| residual_slot_and_service_safety(img, st))),
        ),
        (
            "compact-priority-crop/stock-window",
            Box::new(|img, st, _, _| on_stock_window(|| native_crop::crop(img, st))),
        ),
        (
            "delayed-contact-queue",
            Box::new(|img, st, _, _| delayed_contact_release_and_queue_contention(img, st)),
        ),
        (
            "brightness",
            Box::new(|img, st, _, _| native_services::brightness(img, st)),
        ),
        (
            "sound",
            Box::new(|img, st, _, _| native_services::sound(img, st)),
        ),
        (
            "volume-osd",
            Box::new(|img, st, _, m| volume_osd(img, st, m.avh_call)),
        ),
        (
            "hardware-volume",
            Box::new(|img, st, _, m| hardware_volume(img, st, m.avh_call)),
        ),
        (
            "hardware-sources",
            Box::new(|img, st, _, m| native_sources::hardware_sources(img, st, m.avh_call)),
        ),
        (
            "telemetry",
            Box::new(|img, st, _, m| native_services::telemetry(img, st, m.avh_call)),
        ),
        (
            "linux-diagnostics",
            Box::new(|img, st, _, m| native_services::diag::verify(img, st, m.avh_call)),
        ),
        (
            "native-actions",
            Box::new(|img, st, _, m| native_services::native_actions(img, st, m.avh_call)),
        ),
        (
            "preferences",
            Box::new(|img, st, _, _| native_services::prefs::verify(img, st)),
        ),
        (
            "material-files",
            Box::new(|img, st, _, m| native_services::ports::catalog::verify(img, st, m.avh_call)),
        ),
        (
            "direct-dial",
            Box::new(|img, st, _, m| native_services::ports::direct_dial(img, st, m.avh_call)),
        ),
        (
            "material-ports",
            Box::new(|img, st, _, m| native_services::ports::verify(img, st, m.avh_call)),
        ),
        (
            "source-handoffs",
            Box::new(|img, st, _, _| {
                let used = native_sources::valid_handoffs_and_reentry(img, st);
                format!("Material AV playback, explicit Pioneer handoff, projection and 250 ms reentry passed. Stack {used} B.")
            }),
        ),
        (
            "source-lockouts",
            Box::new(|img, st, _, _| {
                let used = native_sources::lockouts_cancel_and_lease(img, st);
                format!(
                    "Priority, interrupt, cancellation and lease guards passed. Stack {used} B."
                )
            }),
        ),
        (
            "usb-art",
            Box::new(|img, st, _, _| native_sources::usb_art(img, st)),
        ),
        (
            "bt-player",
            Box::new(|img, st, _, m| native_sources::bt_player(img, st, m.avh_call)),
        ),
        (
            "sources",
            Box::new(|img, st, _, _| native_sources::sources(img, st)),
        ),
        (
            "touch",
            Box::new(|img, st, _, _| native_touch::touch(img, st)),
        ),
        (
            "clock",
            Box::new(|img, st, _, _| native_clock::clock(img, st)),
        ),
        (
            "compact-priority-crop",
            Box::new(|img, st, _, _| native_crop::crop(img, st)),
        ),
    ];

    let total = cases.len();
    let jobs = workers.min(total);
    let queue = Mutex::new(cases.into_iter().enumerate());
    let results: Mutex<Vec<Option<(&'static str, Result<String, String>)>>> =
        Mutex::new(vec![None; total]);

    thread::scope(|scope| {
        let mut handles = Vec::with_capacity(jobs);
        for _ in 0..jobs {
            handles.push(scope.spawn(|| loop {
                let next = { queue.lock().unwrap().next() };
                let Some((idx, (name, func))) = next else { break };
                let timing = progress.as_ref().map(|log| {
                    log.record(format_args!("START {name}"));
                    (log, Instant::now())
                });
                let outcome = panic::catch_unwind(AssertUnwindSafe(|| func(&image, state, &dir, meta)))
                    .map_err(|payload| {
                        if let Some(s) = payload.downcast_ref::<&str>() {
                            (*s).to_owned()
                        } else if let Some(s) = payload.downcast_ref::<String>() {
                            s.clone()
                        } else {
                            "scenario panicked".to_owned()
                        }
                    });
                if let Some((log, start)) = timing {
                    let elapsed = start.elapsed().as_millis();
                    let status = if outcome.is_ok() { "PASS" } else { "FAIL" };
                    log.record(format_args!("{status} {name} elapsed={elapsed}ms"));
                }
                results.lock().unwrap()[idx] = Some((name, outcome));
            }));
        }
        for handle in handles {
            handle.join().unwrap();
        }
    });

    let mut failed = 0usize;
    let mut capture_ok = true;
    for entry in results.into_inner().unwrap() {
        let (name, outcome) = entry.expect("missing scenario result");
        match outcome {
            Ok(summary) => println!("[{name}] {summary}"),
            Err(msg) => {
                failed += 1;
                if name == "interactions" || name == "settings" {
                    capture_ok = false;
                }
                println!("[{name}] FAILED: {msg}");
            }
        }
    }
    if capture_ok {
        for name in [
            "home",
            "equalizer",
            "subwoofer",
            "display",
            "settings",
            "spatial",
            "atmos",
        ] {
            let p = dir.join(format!("{name}.rgba"));
            assert_eq!(
                fs::metadata(&p).expect("missing expected capture").len(),
                PIXELS as u64,
                "wrong capture length for {name}.rgba"
            );
        }
    }
    if failed > 0 {
        eprintln!("{failed} of {total} ARM fixture scenario(s) failed.");
        if let Some(log) = &progress {
            log.record(format_args!("FAIL native-check"));
        }
        process::exit(1);
    }
    println!(
        "All {total} ARM fixture scenarios passed; 7 .rgba captures verified. Hardware, physical display grant, updater acceptance and recovery remain unverified."
    );
    if let Some(log) = &progress {
        log.record(format_args!("PASS native-check"));
    }
}
