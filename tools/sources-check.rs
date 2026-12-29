//! CPU-only ARMv7-A verification harness for panel/port/avh811/sources.h.
//!
//! Clearly separates three verification tiers in output:
//! 1. [BUILD] Freestanding ARM32 C11 compile, exact 28-symbol link interface,
//!    and clean-object hygiene (no host paths or extracted stock strings).
//! 2. [STUBBED] Unicorn ARM32 execution against deterministic mock stubs for
//!    guards, priority UI, ambiguous/stale/uninitialized states, zero
//!    unsolicited overlay closes, invalid metadata, and playback/projection.
//! 3. [EMULATED-8.11] When given `--firmware <path-to-CVJ2791-G.avh>`, links
//!    sources.h directly against the 28 India 8.11 ARM VMAs and executes real
//!    read-only getters and real stock switch dispatchers with OS/IPC service
//!    boundaries intercepted in guest memory (never modifying the image).
//! 4. [UNVERIFIED] Explicitly marks live receiver and vehicle behavior untested.
use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

include!("arm_cpu.rs");

const XIP_BASE: u32 = 0x20e0_0000;
const RAM_BASE: u32 = 0xa11b_0f00;
const TEST_STACK: u32 = 0xe0_0e00;
const NOW_BUF: u32 = 0xe0_0100;
const PROJ_BUF: u32 = 0xe0_0280;
const LDR_PC_PC_MINUS_4: u32 = 0xe51f_f004;

const EXPECTED_IMPORTS: &[&str] = &[
    "stock_aap_allowed",
    "stock_aap_connected",
    "stock_aap_interrupt",
    "stock_aap_show",
    "stock_bt_artist",
    "stock_bt_audio_setting",
    "stock_bt_connected",
    "stock_bt_play_state",
    "stock_bt_title",
    "stock_carplay_active",
    "stock_carplay_interrupt",
    "stock_ext_mode",
    "stock_front_source",
    "stock_idl_state",
    "stock_radio_band_type",
    "stock_radio_freq",
    "stock_radio_ps",
    "stock_radio_subband",
    "stock_select_source",
    "stock_source_list",
    "stock_source_masks",
    "stock_usb_device_type",
    "stock_usb_media_type",
    "stock_usb_play_state",
    "stock_win_close",
    "stock_win_exists",
    "stock_win_open",
    "stock_window",
];

const STOCK_VMAS: &[(&str, u32)] = &[
    ("stock_window", 0x2042_43c8),
    ("stock_front_source", 0x2038_5648),
    ("stock_source_list", 0x2038_55dc),
    ("stock_source_masks", 0x2038_5668),
    ("stock_select_source", 0x2045_fe90),
    ("stock_win_exists", 0x2042_42e4),
    ("stock_win_open", 0x2042_4fbc),
    ("stock_win_close", 0x2042_5270),
    ("stock_carplay_active", 0x2036_fc14),
    ("stock_carplay_interrupt", 0x2036_fbb4),
    ("stock_aap_connected", 0x2046_3730),
    ("stock_aap_allowed", 0x2045_e2ac),
    ("stock_aap_show", 0x2046_3ba0),
    ("stock_aap_interrupt", 0x203d_e4ac),
    ("stock_bt_audio_setting", 0x2038_3154),
    ("stock_usb_device_type", 0x2037_356c),
    ("stock_ext_mode", 0x2037_262c),
    ("stock_idl_state", 0x204b_3ed4),
    ("stock_radio_band_type", 0x2038_29e8),
    ("stock_radio_subband", 0x2038_29d0),
    ("stock_radio_freq", 0x2038_292c),
    ("stock_radio_ps", 0x2038_28c8),
    ("stock_bt_connected", 0x2036_b670),
    ("stock_bt_play_state", 0x203e_15e0),
    ("stock_bt_title", 0x203e_1458),
    ("stock_bt_artist", 0x203e_1448),
    ("stock_usb_media_type", 0x2038_9128),
    ("stock_usb_play_state", 0x2038_8fa0),
];

/// Intercepted OS/IPC/UI-queue service boundaries inside India 8.11 firmware.
/// Patched only inside Unicorn's volatile guest RAM copy (never on disk).
const SERVICE_BOUNDARIES: &[(&str, u32, &str)] = &[
    ("ui_event_post", 0x202c_ff58, "trap_ui_event"),
    ("carplay_ipc_send", 0x2037_0f4c, "trap_cp_ipc"),
    ("av_notify_primary", 0x2037_32a4, "trap_av_notify"),
    ("av_notify_secondary", 0x2045_df80, "trap_av_notify2"),
    ("carplay_request_ui", 0x2045_eca4, "trap_cp_req_ui"),
    ("win_create_backend", 0x2042_5a60, "trap_win_create"),
    ("aap_video_focus", 0x2046_2170, "trap_aap_vfocus"),
    ("aap_ipc_notify", 0x203d_e63c, "trap_aap_ipc"),
    ("win_preclose_hook", 0x2042_5044, "trap_win_preclose"),
    ("win_destroy_hook", 0x2042_4b28, "trap_win_destroy"),
    ("win_status_notify", 0x2037_430c, "trap_win_status"),
];

impl Cpu {
    fn call(&self, entry: u32, args: &[u32]) -> u32 {
        self.set(SP, TEST_STACK);
        self.set(LR, STOP);
        for (i, &v) in args.iter().enumerate() {
            self.set(R0 + i as i32, v);
        }
        let rc = unsafe { uc_emu_start(self.0, entry.into(), STOP.into(), 500_000, 100_000) };
        assert_eq!(
            (rc, self.reg(PC)),
            (0, STOP),
            "ARM32 call to 0x{entry:08x} did not finish cleanly (rc={rc}, pc=0x{:08x})",
            self.reg(PC)
        );
        self.reg(R0)
    }
    fn read_bytes(&self, addr: u32, len: usize) -> Vec<u8> {
        let mut buf = vec![0u8; len];
        assert_eq!(
            unsafe { uc_mem_read(self.0, addr.into(), buf.as_mut_ptr(), len) },
            0
        );
        buf
    }
    fn write_u32(&self, addr: u32, val: u32) {
        self.write(addr, &val.to_le_bytes());
    }
    fn patch_branch(&self, target_vma: u32, dest_vma: u32) {
        self.write_u32(target_vma, LDR_PC_PC_MINUS_4);
        self.write_u32(target_vma + 4, dest_vma);
    }
}

fn run_ok(mut cmd: Command) -> String {
    let out = cmd.output().expect("failed to execute tool");
    if !out.status.success() {
        panic!(
            "command failed: {:?}\nstdout:\n{}\nstderr:\n{}",
            cmd,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    String::from_utf8(out.stdout).unwrap()
}

fn sym_addr(elf: &Path, name: &str) -> u32 {
    let out = run_ok({
        let mut c = Command::new("llvm-nm");
        c.args(["-gP", "--defined-only"]).arg(elf);
        c
    });
    for line in out.lines() {
        let mut it = line.split_ascii_whitespace();
        if let (Some(sym), Some(_ty), Some(addr)) = (it.next(), it.next(), it.next()) {
            if sym == name {
                return u32::from_str_radix(addr, 16).unwrap();
            }
        }
    }
    panic!("symbol {name} not found in {}", elf.display());
}

fn load_elf_segments(cpu: &Cpu, elf: &Path) {
    let bytes = fs::read(elf).unwrap();
    assert_eq!(&bytes[0..4], b"\x7fELF");
    let phoff = u32::from_le_bytes(bytes[28..32].try_into().unwrap()) as usize;
    let phentsize = u16::from_le_bytes(bytes[42..44].try_into().unwrap()) as usize;
    let phnum = u16::from_le_bytes(bytes[44..46].try_into().unwrap()) as usize;
    let mut mapped = BTreeSet::new();
    let mut segs = Vec::new();
    for i in 0..phnum {
        let o = phoff + i * phentsize;
        let p_type = u32::from_le_bytes(bytes[o..o + 4].try_into().unwrap());
        if p_type != 1 {
            continue;
        }
        let p_offset = u32::from_le_bytes(bytes[o + 4..o + 8].try_into().unwrap()) as usize;
        let p_vaddr = u32::from_le_bytes(bytes[o + 8..o + 12].try_into().unwrap());
        let p_filesz = u32::from_le_bytes(bytes[o + 16..o + 20].try_into().unwrap()) as usize;
        let p_memsz = u32::from_le_bytes(bytes[o + 20..o + 24].try_into().unwrap()) as usize;
        let p_flags = u32::from_le_bytes(bytes[o + 24..o + 28].try_into().unwrap());
        let perms = (if p_flags & 4 != 0 { 1 } else { 0 })
            | (if p_flags & 2 != 0 { 2 } else { 0 })
            | (if p_flags & 1 != 0 { 4 } else { 0 });
        let first = p_vaddr & !4095;
        let last = (p_vaddr + p_memsz as u32 + 4095) & !4095;
        let mut pg = first;
        while pg < last {
            if mapped.insert(pg) {
                cpu.map(pg, 4096, perms);
            }
            pg += 4096;
        }
        segs.push((p_vaddr, p_offset, p_filesz));
    }
    for (p_vaddr, p_offset, p_filesz) in segs {
        if p_filesz > 0 {
            cpu.write(p_vaddr, &bytes[p_offset..p_offset + p_filesz]);
        }
    }
}

/// Exact mirror of panel/src/media.rs Now::valid() invariants.
fn validate_material_now(raw: &[u8]) {
    assert_eq!(raw.len(), 256);
    let u = |off: usize| u32::from_le_bytes(raw[off..off + 4].try_into().unwrap());
    let session = u(0);
    let source = u(4);
    let item = u(8);
    let state = u(12);
    let caps = u(16);
    let modes = u(20);
    let pos = u(24);
    let dur = u(28);
    let band = u(32);
    let khz = u(36);
    let presets: [u32; 6] = [u(40), u(44), u(48), u(52), u(56), u(60)];
    let title = &raw[64..160];
    let artist = &raw[160..256];

    let check_text = |buf: &[u8]| {
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        let s = std::str::from_utf8(&buf[..end]).expect("invalid UTF-8 in material_now");
        assert!(
            !s.chars().any(char::is_control),
            "control character in material_now text: {s:?}"
        );
    };
    check_text(title);
    check_text(artist);
    assert!(session != 0, "session must be nonzero");
    assert!((2..=5).contains(&source), "invalid source {source}");
    assert!(state <= 3, "invalid play state {state}");
    assert_eq!(caps, 0, "read-only binding must keep caps == 0");
    assert_eq!(modes, 0, "modes must be 0");
    assert_eq!(pos, 0);
    assert_eq!(dur, 0);
    if state != 0 {
        assert!(item != 0, "active playback state must have nonzero item");
    }
    if source == 3 && state != 0 {
        assert!(band <= 3, "invalid tuner band {band}");
        let valid_f = |f: u32| {
            if band == 3 {
                (100..=30000).contains(&f)
            } else {
                (60000..=110000).contains(&f)
            }
        };
        assert!(valid_f(khz), "invalid tuner frequency {khz} for band {band}");
        for p in presets {
            assert!(p == 0 || valid_f(p), "invalid preset {p}");
        }
    } else {
        assert_eq!((band, khz, presets), (0, 0, [0; 6]));
    }
}

fn c_text(buf: &[u8]) -> &str {
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    std::str::from_utf8(&buf[..end]).unwrap()
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

fn check_freestanding_imports(work: &Path, include_dir: &Path) {
    let smoke_c = work.join("smoke.c");
    let smoke_o = work.join("smoke.o");
    fs::write(
        &smoke_c,
        r#"
#include "sources.h"
int wrap_eligible(uint32_t s) { return avh_source_eligible(s); }
int wrap_select(uint32_t s) { return avh_source_select(s); }
int wrap_playback(uint32_t sess, uint32_t s, struct material_now *n) {
    return avh_source_playback(sess, s, n);
}
void wrap_projection(uint8_t *c, uint8_t *al, uint8_t *ac, uint8_t *st) {
    avh_source_projection(c, al, ac, st);
}
"#,
    )
    .unwrap();
    let work_abs = fs::canonicalize(work).unwrap_or_else(|_| work.to_path_buf());
    let cwd = env::current_dir().unwrap();
    run_ok({
        let mut c = Command::new("clang");
        c.args([
            "--target=armv7a-none-eabi",
            "-std=c11",
            "-marm",
            "-mfloat-abi=soft",
            "-ffreestanding",
            "-fno-builtin",
            "-fno-ident",
            "-Werror",
            "-Wall",
            "-Wextra",
            "-Wpedantic",
            "-O2",
        ])
        .arg(format!("-ffile-prefix-map={}=", work_abs.display()))
        .arg(format!("-ffile-prefix-map={}=", cwd.display()))
        .arg("-I")
        .arg(include_dir)
        .arg("-c")
        .arg(&smoke_c)
        .arg("-o")
        .arg(&smoke_o);
        c
    });
    let nm = run_ok({
        let mut c = Command::new("llvm-nm");
        c.arg("--undefined-only").arg(&smoke_o);
        c
    });
    let got: BTreeSet<String> = nm
        .lines()
        .filter_map(|l| l.split_ascii_whitespace().last().map(str::to_string))
        .collect();
    let expected: BTreeSet<String> = EXPECTED_IMPORTS.iter().map(|s| s.to_string()).collect();
    assert_eq!(got, expected, "unexpected freestanding imports");

    // Clean-output hygiene: ensure no private host paths or extracted stock strings leak into .o.
    let obj = fs::read(&smoke_o).unwrap();
    let mut forbidden: Vec<Vec<u8>> = vec![
        b"/home/".to_vec(),
        b"/.work/".to_vec(),
        b"/.t3/".to_vec(),
        b"CVJ2791".to_vec(),
        b"ui_ws_".to_vec(),
        b"stsmng".to_vec(),
    ];
    if let Ok(home) = env::var("HOME") {
        if !home.is_empty() {
            forbidden.push(home.into_bytes());
        }
    }
    forbidden.push(cwd.to_string_lossy().as_bytes().to_vec());
    for needle in &forbidden {
        assert!(
            !contains_bytes(&obj, needle),
            "forbidden string leaked into compiled object: {:?}",
            String::from_utf8_lossy(needle)
        );
    }

    println!(
        "[BUILD] freestanding ARMv7-A C11 OK: 0 warnings, {} exact stock symbols, 0 libc imports, clean output.",
        got.len()
    );
}

fn check_mock_execution(work: &Path, include_dir: &Path) {
    let harness_c = work.join("mock_harness.c");
    let harness_o = work.join("mock_harness.o");
    let harness_ld = work.join("mock_harness.ld");
    let harness_elf = work.join("mock_harness.elf");

    fs::write(
        &harness_c,
        r#"
#include "sources.h"

struct mock_env {
    uint32_t window;
    uint32_t front_source;
    uint32_t masks_rc;
    uint8_t avail[4];
    uint8_t alt[4];
    uint8_t source_list[18];
    uint8_t pad0[2];
    uint32_t carplay_active;
    uint32_t carplay_interrupt;
    uint32_t aap_connected;
    uint32_t aap_allowed;
    uint32_t aap_interrupt;
    uint32_t bt_audio_setting;
    uint32_t usb_device_type;
    uint32_t ext_mode;
    uint32_t idl_state;
    uint8_t win_exists_val[128]; /* exact return value per win_id (0, 1, or corrupt >1) */
    uint32_t radio_band_type;
    uint32_t radio_subband;
    uint8_t radio_digits[6];
    uint8_t radio_dot;
    uint8_t radio_flag;
    uint8_t radio_ps[8];
    uint32_t bt_connected;
    uint32_t bt_play_state;
    uint8_t bt_title[68];
    uint8_t bt_artist[68];
    uint32_t usb_media_type;
    uint32_t usb_play_state;
    uint32_t log_count;
    uint32_t log[16][4];
};

volatile struct mock_env env;

static void record(uint32_t tag, uint32_t a0, uint32_t a1, uint32_t a2) {
    uint32_t i = env.log_count;
    if (i < 16u) {
        env.log[i][0] = tag;
        env.log[i][1] = a0;
        env.log[i][2] = a1;
        env.log[i][3] = a2;
        env.log_count = i + 1u;
    }
}

uint32_t stock_window(void) { return env.window; }
uint32_t stock_front_source(void) { return env.front_source; }
void stock_source_list(uint8_t dst[18]) {
    for (unsigned i = 0; i < 18u; ++i) dst[i] = env.source_list[i];
}
uint32_t stock_source_masks(uint8_t avail[4], uint8_t alt[4]) {
    for (unsigned i = 0; i < 4u; ++i) {
        avail[i] = env.avail[i];
        alt[i] = env.alt[i];
    }
    return env.masks_rc;
}
void stock_select_source(uint32_t req_code, uint32_t param) { record(1u, req_code, param, 0u); }
uint32_t stock_win_exists(uint32_t win_id) {
    return win_id < 128u ? (uint32_t)env.win_exists_val[win_id] : 0u;
}
void stock_win_open(uint32_t win_id, uint32_t close_id, uint32_t p2, uint32_t p3) {
    record(2u, win_id, close_id, (p2 << 16) | (p3 & 0xffffu));
}
void stock_win_close(uint32_t win_id, uint32_t param) { record(3u, win_id, param, 0u); }
uint32_t stock_carplay_active(void) { return env.carplay_active; }
uint32_t stock_carplay_interrupt(void) { return env.carplay_interrupt; }
uint32_t stock_aap_connected(void) { return env.aap_connected; }
uint32_t stock_aap_allowed(void) { return env.aap_allowed; }
void stock_aap_show(uint32_t mode) { record(4u, mode, 0u, 0u); }
uint32_t stock_aap_interrupt(void) { return env.aap_interrupt; }
uint32_t stock_bt_audio_setting(void) { return env.bt_audio_setting; }
uint32_t stock_usb_device_type(void) { return env.usb_device_type; }
uint32_t stock_ext_mode(void) { return env.ext_mode; }
uint32_t stock_idl_state(void) { return env.idl_state; }
uint32_t stock_radio_band_type(void) { return env.radio_band_type; }
uint32_t stock_radio_subband(void) { return env.radio_subband; }
void stock_radio_freq(uint8_t digits[6], uint8_t *dot_pos, uint8_t *flag) {
    for (unsigned i = 0; i < 6u; ++i) digits[i] = env.radio_digits[i];
    *dot_pos = env.radio_dot;
    *flag = env.radio_flag;
}
void stock_radio_ps(uint8_t ps[8]) {
    for (unsigned i = 0; i < 8u; ++i) ps[i] = env.radio_ps[i];
}
uint32_t stock_bt_connected(void) { return env.bt_connected; }
uint32_t stock_bt_play_state(void) { return env.bt_play_state; }
const uint8_t *stock_bt_title(void) { return (const uint8_t *)env.bt_title; }
const uint8_t *stock_bt_artist(void) { return (const uint8_t *)env.bt_artist; }
uint32_t stock_usb_media_type(void) { return env.usb_media_type; }
uint32_t stock_usb_play_state(uint32_t media_type) {
    return media_type == env.usb_media_type ? env.usb_play_state : 0u;
}

int entry_eligible(uint32_t s) { return avh_source_eligible(s); }
int entry_select(uint32_t s) { return avh_source_select(s); }
int entry_playback(uint32_t sess, uint32_t s, struct material_now *n) {
    return avh_source_playback(sess, s, n);
}
void entry_projection(uint8_t *out4) {
    avh_source_projection(out4, out4 + 1, out4 + 2, out4 + 3);
}
"#,
    )
    .unwrap();

    fs::write(
        &harness_ld,
        format!(
            r#"
OUTPUT_FORMAT(elf32-littlearm)
OUTPUT_ARCH(arm)
ENTRY(entry_select)
SECTIONS {{
    . = 0x{XIP_BASE:08x};
    .text : {{ *(.text .text.*) }}
    .rodata : {{ *(.rodata .rodata.*) }}
    . = 0x{RAM_BASE:08x};
    .data : {{ *(.data .data.*) }}
    .bss : {{ *(.bss .bss.* COMMON) }}
}}
"#
        ),
    )
    .unwrap();

    run_ok({
        let mut c = Command::new("clang");
        c.args([
            "--target=armv7a-none-eabi",
            "-std=c11",
            "-marm",
            "-mfloat-abi=soft",
            "-ffreestanding",
            "-fno-builtin",
            "-Werror",
            "-Wall",
            "-Wextra",
            "-O2",
            "-I",
        ])
        .arg(include_dir)
        .arg("-c")
        .arg(&harness_c)
        .arg("-o")
        .arg(&harness_o);
        c
    });
    run_ok({
        let mut c = Command::new("ld.lld");
        c.args(["-m", "armelf", "-static", "--no-undefined", "-T"])
            .arg(&harness_ld)
            .arg(&harness_o)
            .arg("-o")
            .arg(&harness_elf);
        c
    });

    let cpu = Cpu::new(false);
    load_elf_segments(&cpu, &harness_elf);
    let env_addr = sym_addr(&harness_elf, "env");
    let fn_eligible = sym_addr(&harness_elf, "entry_eligible");
    let fn_select = sym_addr(&harness_elf, "entry_select");
    let fn_playback = sym_addr(&harness_elf, "entry_playback");
    let fn_proj = sym_addr(&harness_elf, "entry_projection");

    const O_WINDOW: u32 = 0;
    const O_FRONT: u32 = 4;
    const O_MASKS_RC: u32 = 8;
    const O_AVAIL: u32 = 12;
    const O_LIST: u32 = 20;
    const O_CP_ACT: u32 = 40;
    const O_CP_INT: u32 = 44;
    const O_AA_CONN: u32 = 48;
    const O_AA_ALLOW: u32 = 52;
    const O_AA_INT: u32 = 56;
    const O_BT_SET: u32 = 60;
    const O_USB_DEV: u32 = 64;
    const O_EXT_MODE: u32 = 68;
    const O_IDL: u32 = 72;
    const O_WIN_VAL: u32 = 76;
    const O_R_BTYPE: u32 = 204;
    const O_R_SUB: u32 = 208;
    const O_R_DIG: u32 = 212;
    const O_R_DOT: u32 = 218;
    const O_R_PS: u32 = 220;
    const O_BT_CONN: u32 = 228;
    const O_BT_ST: u32 = 232;
    const O_BT_TITLE: u32 = 236;
    const O_BT_ARTIST: u32 = 304;
    const O_USB_MTYPE: u32 = 372;
    const O_USB_ST: u32 = 376;
    const O_LOG_CNT: u32 = 380;
    const O_LOG: u32 = 384;

    let reset_env = || {
        cpu.write(env_addr, &[0u8; 640]);
        cpu.write_u32(env_addr + O_WINDOW, 43);
        cpu.write_u32(env_addr + O_FRONT, 1); // Source OFF (valid initialized)
        cpu.write_u32(env_addr + O_MASKS_RC, 2);
        cpu.write(env_addr + O_AVAIL, &[1 << 6, (1 << 1) | (1 << 3), 1 << 4, 0]);
        cpu.write(env_addr + O_LIST, &[2, 16, 22, 14, 1, 0]);
        cpu.write_u32(env_addr + O_BT_SET, 2);
    };
    let set_win = |win_id: u32, val: u8| {
        cpu.write(env_addr + O_WIN_VAL + win_id, &[val]);
    };
    let read_log = || -> Vec<(u32, u32, u32, u32)> {
        let n = cpu.get(env_addr + O_LOG_CNT) as usize;
        (0..n)
            .map(|i| {
                let b = env_addr + O_LOG + (i as u32) * 16;
                (cpu.get(b), cpu.get(b + 4), cpu.get(b + 8), cpu.get(b + 12))
            })
            .collect()
    };

    // 1. AV switch dispatch submits ONLY stock_select_source; never closes overlays.
    for &(mat_src, expected_req) in &[(2u32, 15u32), (3, 5), (4, 11), (5, 10)] {
        reset_env();
        assert_eq!(cpu.call(fn_eligible, &[mat_src]), 1);
        assert_eq!(cpu.call(fn_select, &[mat_src]), 1);
        assert_eq!(read_log(), vec![(1, expected_req, 0, 0)]);
    }
    reset_env();
    cpu.write_u32(env_addr + O_CP_ACT, 1);
    cpu.write_u32(env_addr + O_EXT_MODE, 3);
    set_win(20, 1);
    set_win(5, 1);
    assert_eq!(cpu.call(fn_select, &[3]), 1);
    assert_eq!(read_log(), vec![(1, 5, 0, 0)]); // zero unsolicited win_close

    // 2. Already-active AV source: closes Home (43) ONLY when no overlay is open.
    //    When any overlay is open, delegates to stock_select_source (zero win_close).
    for &(mat_src, sys_src, win_id, req_code) in &[
        (2u32, 22u32, 6u32, 15u32),
        (3, 2, 81, 5),
        (4, 16, 91, 11),
        (4, 16, 92, 11),
        (5, 14, 3, 10),
    ] {
        reset_env();
        cpu.write_u32(env_addr + O_FRONT, sys_src);
        set_win(win_id, 1);
        assert_eq!(cpu.call(fn_select, &[mat_src]), 1);
        assert_eq!(read_log(), vec![(3, 43, 0, 0)]);

        for &ov in &[0u32, 4, 5, 20] {
            reset_env();
            cpu.write_u32(env_addr + O_FRONT, sys_src);
            set_win(win_id, 1);
            set_win(ov, 1);
            assert_eq!(cpu.call(fn_select, &[mat_src]), 1);
            assert_eq!(read_log(), vec![(1, req_code, 0, 0)]);
        }

        // Out-of-domain win_exists on target or overlay fails closed with zero calls.
        reset_env();
        cpu.write_u32(env_addr + O_FRONT, sys_src);
        set_win(win_id, 2);
        assert_eq!(cpu.call(fn_select, &[mat_src]), 0);
        assert!(read_log().is_empty());

        reset_env();
        cpu.write_u32(env_addr + O_FRONT, sys_src);
        set_win(win_id, 1);
        set_win(20, 2);
        assert_eq!(cpu.call(fn_select, &[mat_src]), 0);
        assert!(read_log().is_empty());
    }

    // 3. Wired CarPlay & Android Auto normal dispatch.
    reset_env();
    assert_eq!(cpu.call(fn_select, &[0]), 0);
    assert!(read_log().is_empty());
    cpu.write_u32(env_addr + O_CP_ACT, 1);
    assert_eq!(cpu.call(fn_select, &[0]), 1);
    assert_eq!(read_log(), vec![(2, 20, 110, 0)]);

    reset_env();
    cpu.write_u32(env_addr + O_AA_CONN, 1);
    assert_eq!(cpu.call(fn_select, &[1]), 0);
    assert!(read_log().is_empty());
    cpu.write_u32(env_addr + O_AA_ALLOW, 1);
    assert_eq!(cpu.call(fn_select, &[1]), 1);
    assert_eq!(read_log(), vec![(4, 0, 0, 0)]);

    // 4. Unified call, speech, IDL, and priority UI guards block ALL 6 sources (including CP & AA).
    let assert_all_six_blocked = |setup: &dyn Fn()| {
        for &(cp, aa) in &[(1u32, 0u32), (0, 1)] {
            reset_env();
            cpu.write_u32(env_addr + O_CP_ACT, cp);
            cpu.write_u32(env_addr + O_AA_CONN, aa);
            cpu.write_u32(env_addr + O_AA_ALLOW, aa);
            setup();
            for s in 0..=5 {
                assert_eq!(cpu.call(fn_eligible, &[s]), 0, "source {s} should be blocked");
                assert_eq!(cpu.call(fn_select, &[s]), 0, "select {s} should fail closed");
            }
            assert!(read_log().is_empty(), "blocked select must issue 0 stock calls");
        }
    };

    assert_all_six_blocked(&|| cpu.write_u32(env_addr + O_FRONT, 7)); // TEL call
    assert_all_six_blocked(&|| cpu.write_u32(env_addr + O_CP_INT, 1)); // CarPlay speech/call
    assert_all_six_blocked(&|| cpu.write_u32(env_addr + O_CP_INT, 2)); // CarPlay non-zero interrupt
    assert_all_six_blocked(&|| cpu.write_u32(env_addr + O_AA_INT, 1)); // AAP voice/call
    assert_all_six_blocked(&|| cpu.write_u32(env_addr + O_AA_INT, 2)); // AAP non-zero interrupt
    assert_all_six_blocked(&|| {
        set_win(103, 1);
        cpu.write_u32(env_addr + O_IDL, 3);
    }); // iDataLink lock
    assert_all_six_blocked(&|| {
        set_win(103, 1);
        cpu.write_u32(env_addr + O_IDL, 9);
    }); // iDataLink corrupt state
    assert_all_six_blocked(&|| set_win(103, 2)); // corrupt win_exists(103)
    for &pwin in &[16u32, 17, 32, 42, 72, 74, 75, 76] {
        assert_all_six_blocked(&|| set_win(pwin, 1)); // priority UI present
        assert_all_six_blocked(&|| set_win(pwin, 2)); // corrupt priority win_exists
    }

    // Projection feedback during temporary priority/speech lockout reports allowed=0.
    reset_env();
    cpu.write_u32(env_addr + O_CP_ACT, 1);
    set_win(17, 1); // Camera active
    cpu.call(fn_proj, &[PROJ_BUF]);
    assert_eq!(cpu.read_bytes(PROJ_BUF, 4), [1, 0, 1, 3]);
    reset_env();
    cpu.write_u32(env_addr + O_AA_CONN, 1);
    cpu.write_u32(env_addr + O_AA_ALLOW, 1);
    cpu.write_u32(env_addr + O_CP_INT, 1);
    cpu.call(fn_proj, &[PROJ_BUF]);
    assert_eq!(cpu.read_bytes(PROJ_BUF, 4), [2, 0, 2, 3]);

    // 5. Ambiguous, stale, and uninitialized/out-of-domain responses fail closed completely.
    let assert_fail_closed_all = |setup: &dyn Fn()| {
        reset_env();
        setup();
        for s in 0..=5 {
            assert_eq!(cpu.call(fn_eligible, &[s]), 0);
            assert_eq!(cpu.call(fn_select, &[s]), 0);
        }
        assert!(read_log().is_empty());
        cpu.call(fn_proj, &[PROJ_BUF]);
        assert_eq!(cpu.read_bytes(PROJ_BUF, 4), [0, 0, 0, 0]);
    };

    // Uninitialized / out-of-domain display & status manager responses
    assert_fail_closed_all(&|| cpu.write_u32(env_addr + O_FRONT, 0)); // stsmng_disp NULL
    assert_fail_closed_all(&|| cpu.write_u32(env_addr + O_FRONT, 35)); // out-of-range front
    assert_fail_closed_all(&|| cpu.write_u32(env_addr + O_MASKS_RC, 0)); // masks uninit
    assert_fail_closed_all(&|| cpu.write_u32(env_addr + O_CP_ACT, 3)); // stsmng NULL sentinel
    assert_fail_closed_all(&|| cpu.write_u32(env_addr + O_AA_CONN, 2)); // corrupt aap_connected
    assert_fail_closed_all(&|| cpu.write_u32(env_addr + O_EXT_MODE, 5)); // corrupt ext_mode
    // Ambiguous dual projection
    assert_fail_closed_all(&|| {
        cpu.write_u32(env_addr + O_CP_ACT, 1);
        cpu.write_u32(env_addr + O_AA_CONN, 1);
        cpu.write_u32(env_addr + O_AA_ALLOW, 1);
    });
    // Stale / contradictory external mode
    assert_fail_closed_all(&|| cpu.write_u32(env_addr + O_EXT_MODE, 3)); // stale CarPlay ext
    assert_fail_closed_all(&|| cpu.write_u32(env_addr + O_EXT_MODE, 4)); // stale AAP ext
    assert_fail_closed_all(&|| {
        cpu.write_u32(env_addr + O_CP_ACT, 1);
        cpu.write_u32(env_addr + O_EXT_MODE, 4);
    });
    assert_fail_closed_all(&|| {
        cpu.write_u32(env_addr + O_AA_CONN, 1);
        cpu.write_u32(env_addr + O_EXT_MODE, 3);
    });

    // Corrupt aap_allowed (>1) fails closed for AA selection & projection
    reset_env();
    cpu.write_u32(env_addr + O_AA_CONN, 1);
    cpu.write_u32(env_addr + O_AA_ALLOW, 2);
    assert_eq!(cpu.call(fn_eligible, &[1]), 0);
    cpu.call(fn_proj, &[PROJ_BUF]);
    assert_eq!(cpu.read_bytes(PROJ_BUF, 4), [0, 0, 0, 0]);

    // Non-Home top window, BT setting disabled, USB occupied by AAP, corrupt usb_dev_type, invalid IDs
    reset_env();
    cpu.write_u32(env_addr + O_WINDOW, 17);
    assert_eq!(cpu.call(fn_select, &[3]), 0);
    reset_env();
    cpu.write_u32(env_addr + O_BT_SET, 1);
    assert_eq!(cpu.call(fn_eligible, &[2]), 0);
    assert_eq!(cpu.call(fn_eligible, &[3]), 1);
    reset_env();
    cpu.write_u32(env_addr + O_USB_DEV, 3);
    cpu.write_u32(env_addr + O_AA_CONN, 1);
    assert_eq!(cpu.call(fn_eligible, &[4]), 0);
    reset_env();
    cpu.write_u32(env_addr + O_USB_DEV, 5); // out-of-domain usb_device_type
    assert_eq!(cpu.call(fn_eligible, &[4]), 0);
    reset_env();
    assert_eq!(cpu.call(fn_select, &[6]), 0);
    assert_eq!(cpu.call(fn_select, &[0xffff_ffff]), 0);

    // 6. Read-only playback feedback + invalid/stale metadata checks.
    // Valid Radio FM1 98.30 MHz + RDS PS
    reset_env();
    cpu.write_u32(env_addr + O_FRONT, 2);
    cpu.write_u32(env_addr + O_R_BTYPE, 1);
    cpu.write_u32(env_addr + O_R_SUB, 1);
    cpu.write(env_addr + O_R_DIG, &[0x0f, 0x0f, 9, 8, 3, 0]);
    cpu.write(env_addr + O_R_DOT, &[4]);
    cpu.write(env_addr + O_R_PS, b"AIR FM  ");
    assert_eq!(cpu.call(fn_playback, &[10, 3, NOW_BUF]), 1);
    let raw = cpu.read_bytes(NOW_BUF, 256);
    validate_material_now(&raw);
    assert_eq!(u32::from_le_bytes(raw[12..16].try_into().unwrap()), 2);
    assert_eq!(u32::from_le_bytes(raw[36..40].try_into().unwrap()), 98300);
    assert_eq!(c_text(&raw[64..160]), "AIR FM");

    // Radio invalid dot_pos=0 on FM, invalid BCD digit 0x0a, bad subband, out-of-band -> UNAVAILABLE
    for &(btype, sub, digits, dot) in &[
        (1u32, 1u32, [0x0f, 0x0f, 0x0f, 0x0f, 9, 8], 0u8), // FM dot_pos=0 uninit
        (1, 1, [0x0f, 0x0f, 9, 8, 0x0a, 0], 4),            // bad BCD digit
        (1, 0, [0x0f, 0x0f, 9, 8, 3, 0], 4),               // bad subband 0
        (1, 4, [0x0f, 0x0f, 9, 8, 3, 0], 4),               // bad subband 4
        (1, 1, [0x0f, 0x0f, 5, 0, 0, 0], 4),               // FM out-of-band low
        (2, 0, [0x0f, 0x0f, 1, 0, 8, 0], 4),               // AM with nonzero dot_pos
        (5, 0, [0x0f, 0x0f, 1, 0, 8, 0], 0),               // invalid band type
    ] {
        cpu.write_u32(env_addr + O_R_BTYPE, btype);
        cpu.write_u32(env_addr + O_R_SUB, sub);
        cpu.write(env_addr + O_R_DIG, &digits);
        cpu.write(env_addr + O_R_DOT, &[dot]);
        assert_eq!(cpu.call(fn_playback, &[10, 3, NOW_BUF]), 1);
        let raw = cpu.read_bytes(NOW_BUF, 256);
        validate_material_now(&raw);
        assert_eq!(u32::from_le_bytes(raw[12..16].try_into().unwrap()), 0);
    }

    // Radio valid AM 1080 kHz + control byte in RDS PS -> PS cleared, freq preserved
    cpu.write_u32(env_addr + O_R_BTYPE, 2);
    cpu.write(env_addr + O_R_DIG, &[0x0f, 0x0f, 1, 0, 8, 0]);
    cpu.write(env_addr + O_R_DOT, &[0]);
    cpu.write(env_addr + O_R_PS, b"BAD\x07PS  ");
    assert_eq!(cpu.call(fn_playback, &[10, 3, NOW_BUF]), 1);
    let raw = cpu.read_bytes(NOW_BUF, 256);
    validate_material_now(&raw);
    assert_eq!(u32::from_le_bytes(raw[12..16].try_into().unwrap()), 2);
    assert_eq!(u32::from_le_bytes(raw[36..40].try_into().unwrap()), 1080);
    assert_eq!(c_text(&raw[64..160]), "");

    // BT Audio valid UTF-8 + malformed UTF-8 / control / UTF-16 / unknown charset / stale play state
    reset_env();
    cpu.write_u32(env_addr + O_FRONT, 22);
    cpu.write_u32(env_addr + O_BT_CONN, 1);
    cpu.write_u32(env_addr + O_BT_ST, 3);
    let mut rec_ok = [0u8; 68];
    rec_ok[0] = 2;
    rec_ok[1] = 9;
    let tb = "Café Track".as_bytes();
    rec_ok[2..2 + tb.len()].copy_from_slice(tb);
    cpu.write(env_addr + O_BT_TITLE, &rec_ok);

    let bad_records: &[&[u8]] = &[
        &[1, 9, b'A', 0],                     // rec[0] != 2
        &[2, 8, b'A', 0],                     // UTF-16 rejected
        &[2, 0, b'A', 0],                     // charset 0 uninit
        &[2, 11, b'A', 0],                    // unknown charset
        &[2, 9, 0xc0, 0xaf, 0],               // overlong 2-byte UTF-8
        &[2, 9, 0xe0, 0x80, 0xaf, 0],         // overlong 3-byte UTF-8
        &[2, 9, 0xed, 0xa0, 0x80, 0],         // UTF-16 surrogate
        &[2, 9, 0xf4, 0x90, 0x80, 0x80, 0],   // > U+10FFFF
        &[2, 9, 0xc2, 0],                     // truncated 2-byte UTF-8
        &[2, 9, b'X', 0x07, b'Y', 0],         // C0 control
        &[2, 9, 0xc2, 0x85, 0],               // C1 control U+0085
        &[2, 1, b'A', 0x80, 0],               // non-ASCII in ASCII charset
    ];
    for bad in bad_records {
        let mut rec = [0u8; 68];
        rec[..bad.len()].copy_from_slice(bad);
        cpu.write(env_addr + O_BT_ARTIST, &rec);
        assert_eq!(cpu.call(fn_playback, &[11, 2, NOW_BUF]), 1);
        let raw = cpu.read_bytes(NOW_BUF, 256);
        validate_material_now(&raw);
        assert_eq!(u32::from_le_bytes(raw[12..16].try_into().unwrap()), 2);
        assert_eq!(c_text(&raw[64..160]), "Café Track");
        assert_eq!(c_text(&raw[160..256]), "");
    }

    // Stale/corrupt BT connection & play states fail closed to UNAVAILABLE
    for &(conn, st) in &[(0u32, 3u32), (2, 3), (1, 0), (1, 4)] {
        cpu.write_u32(env_addr + O_BT_CONN, conn);
        cpu.write_u32(env_addr + O_BT_ST, st);
        assert_eq!(cpu.call(fn_playback, &[11, 2, NOW_BUF]), 1);
        let raw = cpu.read_bytes(NOW_BUF, 256);
        validate_material_now(&raw);
        assert_eq!(u32::from_le_bytes(raw[12..16].try_into().unwrap()), 0);
    }

    // USB valid PAUSED/PLAYING/READY + stale/corrupt play states (0, 22) -> UNAVAILABLE
    reset_env();
    cpu.write_u32(env_addr + O_FRONT, 16);
    cpu.write_u32(env_addr + O_USB_MTYPE, 1);
    cpu.write_u32(env_addr + O_USB_ST, 3);
    assert_eq!(cpu.call(fn_playback, &[12, 4, NOW_BUF]), 1);
    let raw = cpu.read_bytes(NOW_BUF, 256);
    validate_material_now(&raw);
    assert_eq!(u32::from_le_bytes(raw[12..16].try_into().unwrap()), 3);
    for &bad_st in &[0u32, 22] {
        cpu.write_u32(env_addr + O_USB_ST, bad_st);
        assert_eq!(cpu.call(fn_playback, &[12, 4, NOW_BUF]), 1);
        let raw = cpu.read_bytes(NOW_BUF, 256);
        validate_material_now(&raw);
        assert_eq!(u32::from_le_bytes(raw[12..16].try_into().unwrap()), 0);
    }

    // Invalid playback arguments
    assert_eq!(cpu.call(fn_playback, &[0, 3, NOW_BUF]), 0);
    assert_eq!(cpu.call(fn_playback, &[1, 1, NOW_BUF]), 0);
    assert_eq!(cpu.call(fn_playback, &[1, 3, 0]), 0);

    println!(
        "[STUBBED] Mock ARM32 suite OK: 6-source dispatch, 0 unsolicited closes, priority/speech/ambiguous/uninit guards, and invalid metadata checks passed."
    );
}

fn check_firmware_abi(work: &Path, include_dir: &Path, fw_path: &Path) {
    let fw = fs::read(fw_path).expect("failed to read firmware image");
    assert!(fw.len() >= 0x00cf_0000, "firmware image too short");

    const VMA_BASE: u32 = 0x200f_e600;
    for &(name, vma) in STOCK_VMAS {
        assert_eq!(vma & 3, 0, "{name} VMA not 4-byte aligned");
        assert!(
            (0x2010_0000..0x2066_c400).contains(&vma),
            "{name} VMA 0x{vma:08x} outside application text"
        );
        let off = (vma - VMA_BASE) as usize;
        let word = u32::from_le_bytes(fw[off..off + 4].try_into().unwrap());
        assert_ne!(word, 0xffff_ffff, "{name} points to erased flash");
    }

    // Link sources.h wrapper AND service-boundary trap stubs directly against the 28 India 8.11 VMAs.
    let live_c = work.join("live_check.c");
    let live_o = work.join("live_check.o");
    let live_ld = work.join("live_check.ld");
    let live_elf = work.join("live_check.elf");

    fs::write(
        &live_c,
        r#"
#include "sources.h"

struct trap_state {
    uint32_t count;
    uint32_t entries[24][5]; /* tag, r0, r1, r2, r3 */
    uint8_t cp_ipc_buf[16];
};
volatile struct trap_state traps;

static uint32_t log_trap(uint32_t tag, uint32_t a0, uint32_t a1, uint32_t a2, uint32_t a3) {
    uint32_t i = traps.count;
    if (i < 24u) {
        traps.entries[i][0] = tag;
        traps.entries[i][1] = a0;
        traps.entries[i][2] = a1;
        traps.entries[i][3] = a2;
        traps.entries[i][4] = a3;
        traps.count = i + 1u;
    }
    return 0u;
}

uint32_t trap_ui_event(uint32_t a0, uint32_t a1, uint32_t a2) {
    return log_trap(1u, a0, a1, a2, 0u);
}
uint32_t trap_cp_ipc(uint32_t buf_ptr, uint32_t a1) {
    const volatile uint8_t *p = (const volatile uint8_t *)(uintptr_t)buf_ptr;
    if (p) {
        for (unsigned i = 0; i < 16u; ++i)
            traps.cp_ipc_buf[i] = p[i];
    }
    return log_trap(2u, buf_ptr, a1, 0u, 0u);
}
uint32_t trap_av_notify(uint32_t a0, uint32_t a1) {
    return log_trap(3u, a0, a1, 0u, 0u);
}
uint32_t trap_av_notify2(uint32_t a0, uint32_t a1) {
    return log_trap(4u, a0, a1, 0u, 0u);
}
uint32_t trap_cp_req_ui(uint32_t a0) {
    return log_trap(5u, a0, 0u, 0u, 0u);
}
uint32_t trap_win_create(uint32_t a0, uint32_t a1, uint32_t a2, uint32_t a3) {
    return log_trap(6u, a0, a1, a2, a3);
}
uint32_t trap_aap_vfocus(uint32_t a0) {
    return log_trap(7u, a0, 0u, 0u, 0u);
}
uint32_t trap_aap_ipc(uint32_t a0) {
    return log_trap(8u, a0, 0u, 0u, 0u);
}
uint32_t trap_win_preclose(uint32_t a0) {
    return log_trap(9u, a0, 0u, 0u, 0u);
}
uint32_t trap_win_destroy(uint32_t a0) {
    return log_trap(10u, a0, 0u, 0u, 0u);
}
uint32_t trap_win_status(uint32_t a0) {
    return log_trap(11u, a0, 0u, 0u, 0u);
}

int live_eligible(uint32_t s) { return avh_source_eligible(s); }
int live_select(uint32_t s) { return avh_source_select(s); }
int live_playback(uint32_t sess, uint32_t s, struct material_now *n) {
    return avh_source_playback(sess, s, n);
}
void live_projection(uint8_t *out4) {
    avh_source_projection(out4, out4 + 1, out4 + 2, out4 + 3);
}
"#,
    )
    .unwrap();

    let mut ld = String::from(
        "OUTPUT_FORMAT(elf32-littlearm)\nOUTPUT_ARCH(arm)\nENTRY(live_select)\n",
    );
    for &(name, vma) in STOCK_VMAS {
        ld.push_str(&format!("{name} = 0x{vma:08x};\n"));
    }
    ld.push_str(&format!(
        "SECTIONS {{\n  . = 0x{XIP_BASE:08x};\n  .text : {{ *(.text .text.*) }}\n  .rodata : {{ *(.rodata .rodata.*) }}\n  . = 0x{RAM_BASE:08x};\n  .data : {{ *(.data .data.*) }}\n  .bss : {{ *(.bss .bss.* COMMON) }}\n}}\n"
    ));
    fs::write(&live_ld, ld).unwrap();

    run_ok({
        let mut c = Command::new("clang");
        c.args([
            "--target=armv7a-none-eabi",
            "-std=c11",
            "-marm",
            "-mfloat-abi=soft",
            "-ffreestanding",
            "-fno-builtin",
            "-Werror",
            "-Wall",
            "-Wextra",
            "-O2",
            "-I",
        ])
        .arg(include_dir)
        .arg("-c")
        .arg(&live_c)
        .arg("-o")
        .arg(&live_o);
        c
    });
    run_ok({
        let mut c = Command::new("ld.lld");
        c.args(["-m", "armelf", "-static", "--no-undefined", "-T"])
            .arg(&live_ld)
            .arg(&live_o)
            .arg("-o")
            .arg(&live_elf);
        c
    });

    let cpu = Cpu::new(false);
    cpu.load(0x2010_0000, &fw[0x1a00..0x00cf_0000]);
    cpu.map(0xa000_0000, 0x0060_0000, 3);
    cpu.write(0xa000_5000, &fw[0x00c2_a75c..0x00ce_fe60]);
    load_elf_segments(&cpu, &live_elf);

    // Patch OS/IPC/UI-queue service boundaries ONLY in Unicorn's volatile guest RAM copy.
    for &(_label, target_vma, trap_sym) in SERVICE_BOUNDARIES {
        let dest = sym_addr(&live_elf, trap_sym);
        cpu.patch_branch(target_vma, dest);
    }
    cpu.flush_tb();

    let traps_addr = sym_addr(&live_elf, "traps");
    let fn_eligible = sym_addr(&live_elf, "live_eligible");
    let fn_select = sym_addr(&live_elf, "live_select");
    let fn_playback = sym_addr(&live_elf, "live_playback");
    let fn_proj = sym_addr(&live_elf, "live_projection");
    let fn_win_layer: u32 = 0x2042_4a2c;
    let fn_stock_window: u32 = 0x2042_43c8;
    let fn_stock_win_exists: u32 = 0x2042_42e4;
    let fn_stock_aap_allowed: u32 = 0x2045_e2ac;

    let cfg_ptr: u32 = 0xa05a_0000;
    let disp: u32 = 0xa041_5164;
    let text: u32 = 0xa045_8a5c;
    let stsmng: u32 = 0xa040_3abc;
    let win_tbl: u32 = 0xa051_5910;

    let clear_traps = || {
        cpu.write(traps_addr, &[0u8; 500]);
    };
    let read_traps = || -> Vec<(u32, u32, u32, u32)> {
        let n = cpu.get(traps_addr) as usize;
        (0..n)
            .map(|i| {
                let b = traps_addr + 4 + (i as u32) * 20;
                (cpu.get(b), cpu.get(b + 4), cpu.get(b + 8), cpu.get(b + 12))
            })
            .collect()
    };
    let reset_win_stack = || {
        cpu.write(win_tbl, &[0u8; 0x600]);
    };
    let push_win = |win_id: u32| {
        let layer = cpu.call(fn_win_layer, &[win_id]);
        assert!(layer < 22, "unexpected layer {layer} for win {win_id}");
        let cnt = cpu.read_bytes(win_tbl + layer, 1)[0] as u32;
        assert!(cnt < 4, "layer {layer} full");
        let slot = win_tbl + 0x44 + layer * 64 + cnt * 16;
        cpu.write_u32(slot, win_id);
        cpu.write(win_tbl + layer, &[(cnt + 1) as u8]);
    };
    let reset_live_state = || {
        clear_traps();
        reset_win_stack();
        cpu.write(0xa008_6274, &[0u8; 32]); // transition state (0xa008627c)
        cpu.write(0xa051_95b0, &[0u8; 0x100]); // pending source/open/AAP state
        cpu.write(0xa053_0830, &[0u8; 16]);
        cpu.write(0xa000_73a8, &[0u8; 16]);
        cpu.write(0xa008_8690, &[0u8; 16]);
        cpu.write(0xa055_33a8, &[0u8; 8]);
        cpu.write(0xa055_7b3c, &[0u8; 8]);
        cpu.write(0xa051_7f00, &[0u8; 8]);
        cpu.write(0xa055_0c20, &[0u8; 24]);
        cpu.write(0xa047_0198, &[0u8; 8]);
        cpu.write(stsmng, &[0u8; 0x900]);
        cpu.write(disp, &[0u8; 0x200]);
        cpu.write(disp + 0x1c410, &[0u8; 32]);
        cpu.write(disp + 0x1f6f8, &[0u8; 32]);
        cpu.write(text, &[0u8; 0x100]);

        cpu.write_u32(0xa040_3758, cfg_ptr);
        cpu.write(cfg_ptr + 16, &[1, 16, 23, 14, 0, 0xff]);
        cpu.write(cfg_ptr + 89, &[2]);
        cpu.write(0xa041_5160, &[0x10]); // disp bank 0 active
        cpu.write(0xa045_8a58, &[0x10]); // text bank 0 active
        cpu.write(disp + 393, &[1 << 6, (1 << 1) | (1 << 3), 1 << 4, 0]);
        cpu.write(disp, &[1]); // Source OFF
        push_win(43); // Home on top
    };

    // Part A: Real read-only getters (Radio, BT Audio, USB, AUX, CarPlay, AAP, uninit/ambiguous).
    reset_live_state();
    cpu.write(disp, &[2]);
    cpu.write(disp + 0x1f6fc, &[1, 2]);
    cpu.write(disp + 0x1f702, &[0x0f, 0x0f, 9, 3, 5, 0, 4, 0]);
    cpu.write(disp + 0x1f70a, b"RED FM  ");
    assert_eq!(cpu.call(fn_playback, &[20, 3, NOW_BUF]), 1);
    let raw = cpu.read_bytes(NOW_BUF, 256);
    validate_material_now(&raw);
    assert_eq!(u32::from_le_bytes(raw[12..16].try_into().unwrap()), 2);
    assert_eq!(u32::from_le_bytes(raw[32..36].try_into().unwrap()), 1);
    assert_eq!(u32::from_le_bytes(raw[36..40].try_into().unwrap()), 93500);
    assert_eq!(c_text(&raw[64..160]), "RED FM");

    cpu.write(disp, &[22]);
    cpu.write(stsmng + 0x486, &[1]);
    cpu.write(disp + 0x1f6fc, &[3]);
    let mut rec = [0u8; 68];
    rec[0] = 2;
    rec[1] = 9;
    rec[2..12].copy_from_slice(b"Live Track");
    cpu.write(text + 4, &rec);
    rec[2..13].copy_from_slice(b"Live Artist");
    cpu.write(text + 72, &rec);
    assert_eq!(cpu.call(fn_playback, &[21, 2, NOW_BUF]), 1);
    let raw = cpu.read_bytes(NOW_BUF, 256);
    validate_material_now(&raw);
    assert_eq!(u32::from_le_bytes(raw[12..16].try_into().unwrap()), 2);
    assert_eq!(c_text(&raw[64..160]), "Live Track");

    cpu.write(disp, &[16]);
    cpu.write(disp + 3, &[3]);
    cpu.write(disp + 0x1f6fc, &[4]);
    assert_eq!(cpu.call(fn_playback, &[22, 4, NOW_BUF]), 1);
    assert_eq!(
        u32::from_le_bytes(cpu.read_bytes(NOW_BUF + 12, 4).try_into().unwrap()),
        2
    );
    cpu.write(disp + 0x1f6fc, &[3]);
    assert_eq!(cpu.call(fn_playback, &[22, 4, NOW_BUF]), 1);
    assert_eq!(
        u32::from_le_bytes(cpu.read_bytes(NOW_BUF + 12, 4).try_into().unwrap()),
        3
    );

    cpu.write(disp, &[14]);
    assert_eq!(cpu.call(fn_playback, &[23, 5, NOW_BUF]), 1);
    assert_eq!(
        u32::from_le_bytes(cpu.read_bytes(NOW_BUF + 12, 4).try_into().unwrap()),
        1
    );

    // Uninitialized stsmng_disp bank (0xa0415160 == 0 -> front_source == 0) fails closed.
    reset_live_state();
    cpu.write(0xa041_5160, &[0]);
    for s in 0..=5 {
        assert_eq!(cpu.call(fn_eligible, &[s]), 0);
        assert_eq!(cpu.call(fn_select, &[s]), 0);
    }
    assert!(read_traps().is_empty());

    // Ambiguous dual projection (real stsmng+0x8d5 == 1 AND real disp+0x1c417 == 2) fails closed.
    reset_live_state();
    cpu.write(stsmng + 0x8d5, &[1]);
    cpu.write(disp + 0x1c417, &[2]);
    for s in 0..=5 {
        assert_eq!(cpu.call(fn_eligible, &[s]), 0);
        assert_eq!(cpu.call(fn_select, &[s]), 0);
    }
    cpu.call(fn_proj, &[PROJ_BUF]);
    assert_eq!(cpu.read_bytes(PROJ_BUF, 4), [0, 0, 0, 0]);
    assert!(read_traps().is_empty());

    // Real USB occupied by Android Auto (0xa00073ac=3, 0xa00073a8=1, disp+0x1c417=2) fails closed.
    reset_live_state();
    cpu.write(disp + 0x1c417, &[2]);
    cpu.write_u32(0xa000_73ac, 3);
    cpu.write_u32(0xa000_73a8, 1);
    assert_eq!(cpu.call(fn_eligible, &[4]), 0);
    assert_eq!(cpu.call(fn_eligible, &[1]), 1);

    // Part B: Real stock_select_source (0x2045fe90 -> 0x2045fc28) for all 4 AV sources.
    for &(mat_src, req_code) in &[(2u32, 15u8), (3, 5), (4, 11), (5, 10)] {
        reset_live_state();
        assert_eq!(cpu.call(fn_select, &[mat_src]), 1);
        assert_eq!(cpu.read_bytes(0xa051_95c4, 3), [req_code, 0, 0]);
        assert_eq!(cpu.get(0xa008_627c), 3);
        assert_eq!(
            read_traps(),
            vec![(1, 0, 23, 0), (3, 2, 1, 0), (4, 2, 1, 0)]
        );
    }

    // Part C: Real stock_select_source under CarPlay active: busy/superseded vs teardown IPC.
    reset_live_state();
    cpu.write(stsmng + 0x8d5, &[1]); // CarPlay active
    cpu.write_u32(0xa008_627c, 1); // transition busy
    cpu.write(0xa051_95c4, &[0x77]); // sentinel must NOT be overwritten
    assert_eq!(cpu.call(fn_select, &[3]), 1);
    assert_eq!(cpu.read_bytes(0xa051_95c4, 1), [0x77]);
    assert_eq!(read_traps(), vec![(1, 0, 24, 0)]); // Event 24 only; zero win_close

    reset_live_state();
    cpu.write(stsmng + 0x8d5, &[1]); // CarPlay active
    cpu.write(stsmng + 0x61c, &[1]); // CarPlay audio/UI active -> triggers teardown IPC
    assert_eq!(cpu.call(fn_select, &[3]), 1);
    assert_eq!(cpu.read_bytes(0xa051_95c4, 1), [5]);
    assert_eq!(cpu.get(0xa008_627c), 1);
    let tr = read_traps();
    assert_eq!(tr.len(), 1);
    assert_eq!((tr[0].0, tr[0].2), (2, 0)); // trap_cp_ipc(buf, 0) only; zero win_close

    // Part D: Real stock_win_open(20, 110, 0, 0) (0x20424fbc -> 0x2045edec) for wired CarPlay.
    reset_live_state();
    cpu.write(stsmng + 0x8d5, &[1]);
    cpu.write_u32(0xa051_95dc, 3); // CarPlay ready for RequestUI
    assert_eq!(cpu.call(fn_select, &[0]), 1);
    assert_eq!(read_traps(), vec![(5, 0, 0, 0)]); // trap_cp_req_ui(0)

    reset_live_state();
    cpu.write(stsmng + 0x8d5, &[1]);
    cpu.write_u32(0xa051_95dc, 1); // CarPlay transition busy
    assert_eq!(cpu.call(fn_select, &[0]), 1);
    assert_eq!(read_traps(), vec![(1, 0, 22, 0)]); // Event 22 busy; no RequestUI

    // CarPlay blocked by speech interrupt (stsmng+0x8d6 == 1) or Camera (win 17) -> 0 traps.
    reset_live_state();
    cpu.write(stsmng + 0x8d5, &[1]);
    cpu.write(stsmng + 0x8d6, &[1]);
    assert_eq!(cpu.call(fn_select, &[0]), 0);
    assert!(read_traps().is_empty());

    reset_live_state();
    cpu.write(stsmng + 0x8d5, &[1]);
    push_win(17); // Camera in real window stack
    assert_eq!(cpu.call(fn_select, &[0]), 0);
    assert!(read_traps().is_empty());

    // Part E: Real stock_aap_allowed (0x2045e2ac) + stock_aap_show(0) (0x20463ba0 -> 0x20463b18).
    reset_live_state();
    cpu.write(disp + 0x1c417, &[2]); // AAP connected
    assert_eq!(cpu.call(fn_stock_aap_allowed, &[]), 1);
    assert_eq!(cpu.call(fn_select, &[1]), 1);
    assert_eq!(cpu.read_bytes(0xa051_9658, 1), [1]); // AAP shown latch set by real firmware
    assert_eq!(
        read_traps(),
        vec![(6, 0, 110, 0), (7, 22, 0, 0), (8, 2, 0, 0)]
    );

    // Real AAP with win 0 already present underneath Home 43: real aap_close_higher closes Home 43.
    reset_live_state();
    cpu.write(disp + 0x1c417, &[2]);
    push_win(0);
    assert_eq!(cpu.call(fn_stock_window, &[]), 43);
    assert_eq!(cpu.call(fn_select, &[1]), 1);
    assert_eq!(cpu.call(fn_stock_win_exists, &[43]), 0);
    assert_eq!(cpu.call(fn_stock_window, &[]), 0);
    let tr = read_traps();
    assert!(tr.iter().any(|t| t.0 == 10 && t.1 == 43)); // win_destroy(43)
    assert!(tr.iter().any(|t| t.0 == 7 && t.1 == 22)); // aap_vfocus(22)
    assert!(tr.iter().any(|t| t.0 == 8 && t.1 == 2)); // aap_ipc(2)

    // Real AAP blocked by Prohibition (win 75), Flap (win 42), or AAP voice interrupt (disp+0x1c41f).
    for &pwin in &[42u32, 75] {
        reset_live_state();
        cpu.write(disp + 0x1c417, &[2]);
        push_win(pwin);
        assert_eq!(cpu.call(fn_stock_aap_allowed, &[]), 0);
        assert_eq!(cpu.call(fn_select, &[1]), 0);
        assert!(read_traps().is_empty());
    }
    reset_live_state();
    cpu.write(disp + 0x1c417, &[2]);
    cpu.write(disp + 0x1c41f, &[1]); // AAP voice interrupt
    assert_eq!(cpu.call(fn_select, &[1]), 0);
    assert!(read_traps().is_empty());

    // Part F: Real stock_win_close(43, 0) (0x20425270) for already-active AV source vs overlay present.
    reset_live_state();
    cpu.write(disp, &[2]); // Radio front
    push_win(81); // Radio window open underneath Home 43
    assert_eq!(cpu.call(fn_stock_window, &[]), 43);
    assert_eq!(cpu.call(fn_select, &[3]), 1);
    assert_eq!(cpu.call(fn_stock_win_exists, &[43]), 0);
    assert_eq!(cpu.call(fn_stock_window, &[]), 81); // Radio revealed
    let tr = read_traps();
    assert!(tr.iter().any(|t| t.0 == 10 && t.1 == 43)); // win_destroy(43)
    assert!(tr.iter().any(|t| t.0 == 11 && t.1 == 43)); // win_status(43)
    assert!(tr.iter().any(|t| t.0 == 1 && t.2 == 25 && t.3 == 43)); // ui_event(0, 25, 43)

    // Already-active Radio with Navi overlay (win 5) open: delegates to stock_select_source (0 closes).
    reset_live_state();
    cpu.write(disp, &[2]);
    push_win(81);
    push_win(5);
    assert_eq!(cpu.call(fn_select, &[3]), 1);
    assert_eq!(cpu.call(fn_stock_win_exists, &[43]), 1); // Home untouched
    assert_eq!(cpu.call(fn_stock_win_exists, &[5]), 1); // Navi overlay untouched
    assert_eq!(cpu.read_bytes(0xa051_95c4, 1), [5]);
    assert_eq!(
        read_traps(),
        vec![(1, 0, 23, 0), (3, 2, 1, 0), (4, 2, 1, 0)]
    );

    println!(
        "[EMULATED-8.11] Real India 8.11 ARM32 OK: {} stock VMAs verified; getters + 4 real switch dispatchers (select_source, win_open, aap_show, win_close) executed with {} service boundaries intercepted.",
        STOCK_VMAS.len(),
        SERVICE_BOUNDARIES.len()
    );
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut work: Option<PathBuf> = None;
    let mut fw: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--work" => {
                i += 1;
                work = Some(PathBuf::from(&args[i]));
            }
            "--firmware" => {
                i += 1;
                fw = Some(PathBuf::from(&args[i]));
            }
            other => panic!("unknown argument: {other}"),
        }
        i += 1;
    }
    let work = work.unwrap_or_else(|| {
        env::temp_dir().join(format!("avh-sources-check-{}", std::process::id()))
    });
    fs::create_dir_all(&work).unwrap();
    let include_dir = PathBuf::from("panel/port/avh811");
    assert!(
        include_dir.join("sources.h").is_file(),
        "run from the Pioneer firmware repository root"
    );

    check_freestanding_imports(&work, &include_dir);
    check_mock_execution(&work, &include_dir);
    if let Some(fw_path) = fw {
        check_firmware_abi(&work, &include_dir, &fw_path);
    }
    println!(
        "[UNVERIFIED] No physical AVH-Z5190BT receiver attached; live IPC backends, audio/video focus, CarPlay/AAP USB handshakes, and in-vehicle safety transitions remain unverified on hardware."
    );
}
