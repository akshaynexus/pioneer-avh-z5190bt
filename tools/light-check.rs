//! Isolated ARM32 CPU-only verification of panel/port/avh811/light.h against
//! the real CVJ2791-G 8.11 brightness routines in firmware/CVJ2791-G.avh.
//!
//! Compiles light.h with the freestanding ARMv7-A flags into the caller-supplied
//! scratch directory, links against the documented 8.11 XIP addresses, and runs
//! both the compiled adapter and the real stock 8.11 ARM32 instructions in
//! Unicorn with zero host or peripheral I/O.
use std::{
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::Command,
};

include!("arm_cpu.rs");

const UC_HOOK_MEM_WRITE: i32 = 1 << 11;
const UC_HOOK_MEM_READ_AFTER: i32 = 1 << 13;

extern "C" fn count_zone_read_and_poison(
    uc: Handle,
    _access: i32,
    addr: u64,
    _size: i32,
    _value: i64,
    user_data: *mut c_void,
) {
    let count = unsafe { &mut *(user_data as *mut u32) };
    *count += 1;
    // Simulate a concurrent task mutating zone out-of-bounds right after the first sample.
    let bad = 255u8;
    let rc = unsafe { uc_mem_write(uc, addr, &bad as *const u8, 1) };
    assert_eq!(rc, 0);
}

extern "C" fn count_mem_write(
    _uc: Handle,
    _access: i32,
    _addr: u64,
    _size: i32,
    _value: i64,
    user_data: *mut c_void,
) {
    let count = unsafe { &mut *(user_data as *mut u32) };
    *count += 1;
}

const BASE: u32 = 0x2010_0000 - 0x1a00;
const XIP_HARNESS: u32 = 0x20e0_0000;
const STACK: u32 = 0xe0_0e00;
const STATE_ADDR: u32 = 0xe0_0100;
const LOG_ADDR: u32 = 0xe0_0200;

const CTX: u32 = 0xa01c_3950;
const TIMER_ID_CTR: u32 = 0xa01c_2ecc;
const TIMER_TBL: u32 = 0xa0c1_e1cc;
const PIC_BOOT_DONE: u32 = 0xa051_9654;
const PIC_LAST_STEP: u32 = 0xa0d8_6c16;
const MODE_BASE: u32 = 0xa040_3abc;
const STS_SEL: u32 = 0xa041_5160;
const STS_BASE0: u32 = 0xa041_5164;
const STS_STRIDE: u32 = 0x2_1c78;

const VMA_PIC_ADJUST: u32 = BASE + 0x219c3c;
const VMA_BACKLIGHT_DUTY: u32 = BASE + 0x284e44;
const VMA_DIMMER_MODE: u32 = BASE + 0x27406c;
const VMA_CYCLE_DUTY: u32 = BASE + 0x219a04;
const VMA_THERMAL_WATCH: u32 = BASE + 0x21a160;
const VMA_MCU_SEND: u32 = BASE + 0x285238;
const VMA_LOCK: u32 = BASE + 0x551998;
const VMA_UNLOCK: u32 = BASE + 0x55198c;

const EXPECTED_CURVE: [u8; 48] = [
    4, 5, 6, 7, 8, 9, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28, 30, 32, 34, 36, 38, 40, 42, 44, 46,
    48, 50, 52, 54, 56, 58, 60, 62, 64, 66, 68, 70, 72, 74, 76, 78, 80, 84, 86, 88, 92, 96, 100,
];

const HARNESS_C: &str = r#"
#include <stdint.h>
#include "panel/port/avh811/light.h"

uint32_t w_ready(void) { return (uint32_t)avh_light_ready(); }
uint32_t w_cap(void) { return avh_light_thermal_cap(); }
uint32_t w_illum(void) { return avh_light_illumination(); }
uint32_t w_readback(void) { return avh_light_readback(); }
uint32_t w_limit(void) {
    uint32_t limit;
    avh_light_report(&limit);
    return limit;
}
void w_reset(struct avh_light_state *st) { avh_light_reset(st); }
int32_t w_apply_step(struct avh_light_state *st, uint32_t step) {
    return avh_light_apply_step(st, step);
}
int32_t w_apply_duty(struct avh_light_state *st, uint32_t duty) {
    return avh_light_apply_duty(st, duty);
}
int32_t w_sync(struct avh_light_state *st, uint32_t duty) {
    return avh_light_sync(st, duty);
}
int32_t w_restore(struct avh_light_state *st) {
    return avh_light_restore_stock(st);
}
uint32_t w_step_for_duty(uint32_t duty) { return avh_light_step_for_duty(duty); }
uint32_t w_duty_for_step(uint32_t step) { return avh_light_duty_for_step(step); }

__attribute__((section(".entry"), used))
const uintptr_t ENTRY_TABLE[12] = {
    (uintptr_t)w_ready,
    (uintptr_t)w_cap,
    (uintptr_t)w_illum,
    (uintptr_t)w_readback,
    (uintptr_t)w_reset,
    (uintptr_t)w_apply_step,
    (uintptr_t)w_apply_duty,
    (uintptr_t)w_sync,
    (uintptr_t)w_restore,
    (uintptr_t)w_step_for_duty,
    (uintptr_t)w_duty_for_step,
    (uintptr_t)w_limit,
};
"#;

const HARNESS_LD: &str = r#"
OUTPUT_FORMAT(elf32-littlearm)
OUTPUT_ARCH(arm)
ENTRY(w_ready)
MEMORY {
    XIP (rx) : ORIGIN = 0x20e00000, LENGTH = 64K
}
stock_picture_adjust = 0x2031823c;
stock_backlight_duty = 0x20383444;
stock_dimmer_mode    = 0x2037266c;
SECTIONS {
    .entry : { KEEP(*(.entry)) } > XIP
    .text  : ALIGN(4) { *(.text .text.*) } > XIP
    .rodata : ALIGN(4) { *(.rodata .rodata.*) } > XIP
    /DISCARD/ : { *(.ARM.exidx* .ARM.extab* .comment .note* .llvm_addrsig) }
}
"#;

impl Cpu {
    fn call(&self, start: u32, args: &[u32]) -> u32 {
        self.set(SP, STACK);
        self.set(LR, STOP);
        for (i, &val) in args.iter().enumerate() {
            self.set(R0 + i as i32, val);
        }
        let rc = unsafe { uc_emu_start(self.0, start.into(), STOP.into(), 200_000, 10_000) };
        assert_eq!(
            (rc, self.reg(PC)),
            (0, STOP),
            "emulator stopped at unexpected address {:#x} (rc={rc}) for start={start:#x}",
            self.reg(PC)
        );
        self.reg(R0)
    }

    fn rd8(&self, addr: u32) -> u8 {
        let mut b = [0u8; 1];
        assert_eq!(unsafe { uc_mem_read(self.0, addr.into(), b.as_mut_ptr(), 1) }, 0);
        b[0]
    }

    fn rd16s(&self, addr: u32) -> i16 {
        let mut b = [0u8; 2];
        assert_eq!(unsafe { uc_mem_read(self.0, addr.into(), b.as_mut_ptr(), 2) }, 0);
        i16::from_le_bytes(b)
    }

    fn rd_bytes(&self, addr: u32, len: usize) -> Vec<u8> {
        let mut buf = vec![0u8; len];
        assert_eq!(unsafe { uc_mem_read(self.0, addr.into(), buf.as_mut_ptr(), len) }, 0);
        buf
    }

    fn wr16(&self, addr: u32, val: i16) {
        self.write(addr, &val.to_le_bytes());
    }

    fn wr32(&self, addr: u32, val: u32) {
        self.write(addr, &val.to_le_bytes());
    }
}

fn compile_harness(scratch: &Path) -> (Vec<u8>, Vec<u32>) {
    fs::create_dir_all(scratch).unwrap();
    let c_path = scratch.join("light_harness.c");
    let o_path = scratch.join("light_harness.o");
    let su_path = scratch.join("light_harness.su");
    let ld_path = scratch.join("light_harness.ld");
    let elf_path = scratch.join("light_harness.elf");
    let bin_path = scratch.join("light_harness.bin");
    fs::write(&c_path, HARNESS_C).unwrap();
    fs::write(&ld_path, HARNESS_LD).unwrap();

    let status = Command::new("clang")
        .args([
            "--target=armv7a-none-eabi",
            "-std=c11",
            "-marm",
            "-mfloat-abi=soft",
            "-ffreestanding",
            "-fno-builtin",
            "-fno-stack-protector",
            "-fno-strict-aliasing",
            "-Werror",
            "-Wall",
            "-Wextra",
            "-Wpedantic",
            "-Wshadow",
            "-O2",
            "-fdata-sections",
            "-ffunction-sections",
            "-fstack-usage",
            "-I.",
            "-c",
        ])
        .arg(&c_path)
        .arg("-o")
        .arg(&o_path)
        .status()
        .expect("clang failed to launch");
    assert!(status.success(), "clang failed compiling panel/port/avh811/light.h");

    let su = fs::read_to_string(&su_path).expect("missing stack usage report");
    let mut max_stack = 0u32;
    for line in su.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 2 {
            if let Ok(bytes) = parts[1].parse::<u32>() {
                max_stack = max_stack.max(bytes);
                assert!(bytes <= 64, "unexpectedly large stack frame in light.h: {line}");
            }
        }
    }
    println!("Compiled panel/port/avh811/light.h (ARMv7-A C11, -Werror -Wall -Wextra, max adapter stack {max_stack} B).");

    let status = Command::new("ld.lld")
        .args(["-m", "armelf", "-static", "--no-undefined", "--gc-sections", "-T"])
        .arg(&ld_path)
        .arg(&o_path)
        .arg("-o")
        .arg(&elf_path)
        .status()
        .expect("ld.lld failed to launch");
    assert!(status.success(), "ld.lld failed linking light.h harness");

    let status = Command::new("llvm-objcopy")
        .args(["-O", "binary"])
        .arg(&elf_path)
        .arg(&bin_path)
        .status()
        .expect("llvm-objcopy failed to launch");
    assert!(status.success(), "llvm-objcopy failed");

    let bin = fs::read(&bin_path).unwrap();
    assert!(bin.len() >= 48 && bin.len() <= 8192);
    let mut entries = Vec::with_capacity(12);
    for i in 0..12 {
        let v = u32::from_le_bytes(bin[i * 4..i * 4 + 4].try_into().unwrap());
        entries.push(v);
    }
    (bin, entries)
}

fn load_page(c: &Cpu, stock: &[u8], file_start: usize, file_end: usize, perms: u32) {
    let vma_start = BASE + file_start as u32;
    let vma_end = BASE + file_end as u32;
    let page_start = vma_start & !4095;
    let page_end = (vma_end + 4095) & !4095;
    c.map(page_start, (page_end - page_start) as usize, perms);
    let src_start = (page_start - BASE) as usize;
    let src_end = (page_end - BASE) as usize;
    c.write(page_start, &stock[src_start..src_end]);
}

/// Assemble a tiny ARM32 mock for stock 0x285238 (MCU dimmer up/down sender)
/// that counts UP (145) and DOWN (146) commands in LOG_ADDR and steps sts[0xd2].
fn install_mcu_mock(c: &Cpu) {
    // r0 = cmd (145=UP, 146=DOWN), r1 = 0
    // LOG_ADDR+0: up_count, LOG_ADDR+4: down_count, LOG_ADDR+8: last_cmd
    // Updates *(uint8_t*)(STS_BASE0 + 0xd2)
    let code: [u32; 22] = [
        0xe59f2048, // ldr r2, [pc, #0x48] -> LOG_ADDR (word 20)
        0xe5820008, // str r0, [r2, #8]
        0xe59f3044, // ldr r3, [pc, #0x44] -> STS_BASE0 + 0xd2 (word 21)
        0xe5d3c000, // ldrb r12, [r3]
        0xe3500091, // cmp r0, #145
        0x1a000004, // bne +4 (check 146)
        0xe5921000, // ldr r1, [r2, #0]
        0xe2811001, // add r1, r1, #1
        0xe5821000, // str r1, [r2, #0]
        0xe28cc001, // add r12, r12, #1
        0xea000005, // b store
        0xe3500092, // cmp r0, #146
        0x1a000004, // bne done
        0xe5921004, // ldr r1, [r2, #4]
        0xe2811001, // add r1, r1, #1
        0xe5821004, // str r1, [r2, #4]
        0xe24cc001, // sub r12, r12, #1
        0xe5c3c000, // store: strb r12, [r3]
        0xe3a00001, // done: mov r0, #1
        0xe12fff1e, // bx lr
        LOG_ADDR,
        STS_BASE0 + 0xd2,
    ];
    let mut bytes = Vec::with_capacity(code.len() * 4);
    for w in code {
        bytes.extend_from_slice(&w.to_le_bytes());
    }
    c.write(VMA_MCU_SEND, &bytes);
}

fn setup_cpu(stock: &[u8], harness_bin: &[u8]) -> Cpu {
    let c = Cpu::new(false);
    // Load our compiled ARM32 light.h harness at XIP 0x20e00000.
    c.load(XIP_HARNESS, harness_bin);

    // Load real 8.11 code and constant tables from CVJ2791-G.avh.
    load_page(&c, stock, 0xeb6b0, 0xeb6c0, 5); // no-op logger
    load_page(&c, stock, 0x211474, 0x211590, 5); // timer start
    load_page(&c, stock, 0x21984c, 0x21a3e4, 5); // dimmer service + thermal watch
    load_page(&c, stock, 0x27406c, 0x274090, 5); // stock_dimmer_mode
    load_page(&c, stock, 0x2750f8, 0x275110, 5); // thermal zone getter
    load_page(&c, stock, 0x284e44, 0x2852d8, 7); // stock_backlight_duty + mockable 0x285238
    load_page(&c, stock, 0x294d28, 0x294d34, 5); // 0xa0403abc base getter
    load_page(&c, stock, 0x29b704, 0x29b9d4, 5); // STSMNG struct pointer getter
    load_page(&c, stock, 0x55198c, 0x5519b0, 7); // RTOS dispatch lock/unlock stubs
    load_page(&c, stock, 0x562734, 0x562940, 5); // __aeabi_uidiv for 0x21a160
    load_page(&c, stock, 0x5b35ec, 0x5b3a90, 5); // 219c3c bounds table + 48-byte curve

    // Stub RTOS dis_dsp/ena_dsp as no-op bx lr inside CPU-only harness.
    let bx_lr = 0xe12f_ff1eu32.to_le_bytes();
    c.write(VMA_LOCK, &bx_lr);
    c.write(VMA_UNLOCK, &bx_lr);
    install_mcu_mock(&c);

    // Map stock RAM regions (RW, non-executable).
    c.map(TIMER_ID_CTR & !4095, 0x2000, 3); // covers 0xa01c2ecc and 0xa01c3950
    c.map(TIMER_TBL & !4095, 0x1000, 3);
    c.map(PIC_BOOT_DONE & !4095, 0x1000, 3);
    c.map(PIC_LAST_STEP & !4095, 0x1000, 3);
    c.map(MODE_BASE & !4095, 0x1000, 3);
    // Cover both STSMNG slots (0xa0415160..0xa0458000).
    c.map(STS_SEL & !4095, 0x45000, 3);

    // Select STSMNG slot 0 (STS_SEL & 0xf0 != 0 -> 0x29b704 returns 0 -> STS_BASE0).
    c.write(STS_SEL, &[0x10]);
    c
}

fn init_ready_stock_state(c: &Cpu, caps: [i16; 8], ramp_sec: [i16; 8], zone: u8, duty_now: u8) {
    // Zero timer table & dimmer CTX.
    c.write(TIMER_TBL, &[0u8; 30 * 12]);
    c.wr16(TIMER_ID_CTR, 1);
    c.write(CTX, &[0u8; 256]);
    c.wr16(CTX + 0x06, 255); // duty_old sentinel
    c.wr16(CTX + 0x08, 1); // step
    c.wr16(CTX + 0x0a, -1); // ramp timer idle
    c.wr16(CTX + 0x0c, 0x4001); // watch timer active (>= 0)
    c.wr16(CTX + 0x0e, 46); // initial stock user target (step 25)
    c.wr16(CTX + 0x02, 46); // initial clamped target
    c.write(CTX + 0x18, &[zone]);
    c.write(CTX + 0x19, &[1]); // boot_applied = 1
    for z in 0..8 {
        c.wr16(CTX + 0xc8 + (z as u32) * 4, caps[z]);
        c.wr16(CTX + 0xca + (z as u32) * 4, ramp_sec[z]);
    }
    c.write(PIC_BOOT_DONE, &[1]);
    c.write(PIC_LAST_STEP, &[25]); // stock cached step 25 -> duty 46
    c.write(STS_BASE0 + 0xd2, &[duty_now]);
    c.write(STS_BASE0 + 0x1c42c, &[zone + 1]); // thermal zone 1..8
    c.write(MODE_BASE + 0x219, &[0x00]); // Day (bit 6 clear)
    c.wr32(LOG_ADDR, 0);
    c.wr32(LOG_ADDR + 4, 0);
    c.wr32(LOG_ADDR + 8, 0);
}

fn verify_rom_defaults(stock: &[u8]) {
    // Verify 0x5b3a60 matches EXPECTED_CURVE and 0x5b35ec kind 4 bounds are [1..48].
    assert_eq!(&stock[0x5b3a60..0x5b3a60 + 48], &EXPECTED_CURVE);
    assert_eq!(&stock[0x5b35ec + 12..0x5b35ec + 15], &[1u8, 48u8, 255u8]);
    // Verify Z5190BT (class 4, variant 2) defaults at 0x5a6940 have 100% cap across 8 zones.
    for z in 0..8 {
        let w = u16::from_le_bytes(stock[0x5a6940 + z * 2..0x5a6940 + z * 2 + 2].try_into().unwrap());
        let reduction = (w & 0x0fe0) >> 5;
        let cap = 100 - reduction;
        assert_eq!(cap, 100, "Z5190BT ROM default zone {z} cap mismatch");
    }
    println!("Verified 8.11 ROM dimmer curve (48 steps -> 4..100), kind-4 bounds (1..48), and Z5190BT defaults (100% cap in zones 0..7).");
}

fn main() {
    let scratch = env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| env::temp_dir().join("avh811-light-check"));
    let mut stock = Vec::new();
    io::stdin().read_to_end(&mut stock).unwrap();
    assert_eq!(stock.len(), 56_409_088, "expected pinned CVJ2791-G.avh on stdin");

    assert_eq!(VMA_PIC_ADJUST, 0x2031_823c);
    assert_eq!(VMA_BACKLIGHT_DUTY, 0x2038_3444);
    assert_eq!(VMA_DIMMER_MODE, 0x2037_266c);
    verify_rom_defaults(&stock);
    let (harness_bin, fn_ptr) = compile_harness(&scratch);
    let (
        w_ready,
        w_cap,
        w_illum,
        w_readback,
        w_reset,
        w_apply_step,
        w_apply_duty,
        w_sync,
        w_restore,
        w_step_for_duty,
        w_duty_for_step,
    ) = (
        fn_ptr[0], fn_ptr[1], fn_ptr[2], fn_ptr[3], fn_ptr[4], fn_ptr[5], fn_ptr[6], fn_ptr[7],
        fn_ptr[8], fn_ptr[9], fn_ptr[10],
    );

    let w_limit = fn_ptr[11];
    let c = setup_cpu(&stock, &harness_bin);

    // 1. Check exact bijection for all 48 steps and rejection of out-of-range inputs,
    // including duties below the physical minimum (0..=3, e.g. 0 / Display Off).
    for step in 1..=48u32 {
        let duty = c.call(w_duty_for_step, &[step]);
        assert_eq!(duty, EXPECTED_CURVE[(step - 1) as usize] as u32);
        assert_eq!(c.call(w_step_for_duty, &[duty]), step);
    }
    assert_eq!(c.call(w_duty_for_step, &[0]), 0);
    assert_eq!(c.call(w_duty_for_step, &[49]), 0);
    for invalid in [0u32, 1, 2, 3, 101, 102, 255, u32::MAX] {
        assert_eq!(
            c.call(w_step_for_duty, &[invalid]),
            0,
            "avh_light_step_for_duty({invalid}) must reject out-of-bounds duty"
        );
    }
    // Intermediate duty values in 4..=100 never exceed the requested duty.
    for d in 4..=100u32 {
        let s = c.call(w_step_for_duty, &[d]);
        assert!((1..=48).contains(&s));
        let mapped = c.call(w_duty_for_step, &[s]);
        assert!(mapped <= d, "step {s} mapped {mapped} exceeded requested {d}");
    }

    // Dynamic single-snapshot TOCTOU test on avh_light_thermal_cap():
    // Hook reads of CTX + 0x18 (zone), count reads, and poison zone -> 255 after the first read.
    // A single-snapshot implementation reads CTX + 0x18 once and returns zone 2's cap (80).
    let tiered_caps = [100, 90, 80, 70, 60, 50, 40, 30];
    let ramps = [6; 8];
    init_ready_stock_state(&c, tiered_caps, ramps, 2, 50);
    c.wr16(CTX + 0xc8 + 8 * 4, 55);
    {
        let mut zone_reads = 0u32;
        let mut hh = 0usize;
        let rc = unsafe {
            uc_hook_add(
                c.0,
                &mut hh,
                UC_HOOK_MEM_READ_AFTER,
                count_zone_read_and_poison as *mut c_void,
                (&mut zone_reads as *mut u32).cast(),
                (CTX + 0x18).into(),
                (CTX + 0x18).into(),
            )
        };
        assert_eq!(rc, 0);
        let cap = c.call(w_cap, &[]);
        assert_eq!(unsafe { uc_hook_del(c.0, hh) }, 0);
        assert_eq!(zone_reads, 1, "avh_light_thermal_cap must sample CTX + 0x18 exactly once");
        assert_eq!(cap, 80, "avh_light_thermal_cap must return the single sampled zone's cap");
        assert_eq!(c.rd8(CTX + 0x18), 255);
        // Subsequent call sees the poisoned out-of-bounds zone and rejects it.
        assert_eq!(c.call(w_cap, &[]), u32::MAX);
    }

    // 2. Readiness guard tests: every unready condition blocks calls and returns UNKNOWN readback.
    let full_caps = [100; 8];
    init_ready_stock_state(&c, full_caps, ramps, 0, 50);
    c.call(w_reset, &[STATE_ADDR]);
    assert_eq!(c.call(w_ready, &[]), 1);

    // Helper to assert zero writes to CTX and TIMER_TBL during a closure.
    let assert_zero_stock_writes = |c: &Cpu, label: &str, f: &dyn Fn()| {
        let mut writes = 0u32;
        let mut hh_ctx = 0usize;
        let mut hh_tmr = 0usize;
        assert_eq!(
            unsafe {
                uc_hook_add(
                    c.0,
                    &mut hh_ctx,
                    UC_HOOK_MEM_WRITE,
                    count_mem_write as *mut c_void,
                    (&mut writes as *mut u32).cast(),
                    CTX.into(),
                    (CTX + 255).into(),
                )
            },
            0
        );
        assert_eq!(
            unsafe {
                uc_hook_add(
                    c.0,
                    &mut hh_tmr,
                    UC_HOOK_MEM_WRITE,
                    count_mem_write as *mut c_void,
                    (&mut writes as *mut u32).cast(),
                    TIMER_TBL.into(),
                    (TIMER_TBL + 30 * 12 - 1).into(),
                )
            },
            0
        );
        f();
        assert_eq!(unsafe { uc_hook_del(c.0, hh_ctx) }, 0);
        assert_eq!(unsafe { uc_hook_del(c.0, hh_tmr) }, 0);
        assert_eq!(writes, 0, "unexpected stock memory writes during: {label}");
    };

    // Read-only entry polling (readback + illumination) and inactive restore issue zero writes.
    assert_zero_stock_writes(&c, "read-only entry polling and inactive restore", &|| {
        assert_eq!(c.call(w_readback, &[]), 50);
        assert_eq!(c.call(w_illum, &[]), 1);
        assert_eq!(c.call(w_restore, &[STATE_ADDR]) as i32, 1);
    });

    // Unready case A: PIC_BOOT_DONE == 0
    c.write(PIC_BOOT_DONE, &[0]);
    let ctx_before = c.rd_bytes(CTX, 256);
    assert_eq!(c.call(w_ready, &[]), 0);
    assert_eq!(c.call(w_cap, &[]), u32::MAX);
    assert_eq!(c.call(w_apply_duty, &[STATE_ADDR, 100]) as i32, -1);
    assert_eq!(c.call(w_readback, &[]), u32::MAX);
    assert_eq!(c.call(w_illum, &[]), 0);
    assert_eq!(c.rd_bytes(CTX, 256), ctx_before);

    // Unready case B: watch timer == -1
    init_ready_stock_state(&c, full_caps, ramps, 0, 50);
    c.wr16(CTX + 0x0c, -1);
    assert_eq!(c.call(w_ready, &[]), 0);
    assert_eq!(c.call(w_cap, &[]), u32::MAX);
    assert_eq!(c.call(w_apply_step, &[STATE_ADDR, 48]) as i32, -1);

    // Unready case C: invalid thermal zone >= 8 must fail bounds check before indexing cap table.
    init_ready_stock_state(&c, full_caps, ramps, 0, 50);
    c.wr16(CTX + 0xc8 + 8 * 4, 55); // poison out-of-bounds slot 8 with a plausible cap
    for bad_zone in [8u8, 9, 15, 255] {
        c.write(CTX + 0x18, &[bad_zone]);
        assert_eq!(c.call(w_ready, &[]), 0);
        assert_eq!(c.call(w_cap, &[]), u32::MAX);
    }

    // Unready case D: invalid cap (0 or >100)
    init_ready_stock_state(&c, full_caps, ramps, 0, 50);
    c.wr16(CTX + 0xc8, 101);
    assert_eq!(c.call(w_ready, &[]), 0);
    assert_eq!(c.call(w_cap, &[]), u32::MAX);
    c.wr16(CTX + 0xc8, 0);
    assert_eq!(c.call(w_ready, &[]), 0);
    assert_eq!(c.call(w_cap, &[]), u32::MAX);

    // 3. Apply all 48 steps through compiled light.h -> real 8.11 0x219c3c -> 0x21993c -> 0x211474.
    init_ready_stock_state(&c, full_caps, ramps, 0, 10);
    c.call(w_reset, &[STATE_ADDR]);
    for step in 1..=48u32 {
        c.write(TIMER_TBL, &[0u8; 30 * 12]);
        c.wr16(CTX + 0x0a, -1);
        c.wr16(CTX + 0x02, 0);
        let duty = EXPECTED_CURVE[(step - 1) as usize] as u32;
        assert_eq!(c.call(w_apply_duty, &[STATE_ADDR, duty]) as i32, 0);
        assert_eq!(c.rd16s(CTX + 0x0e), duty as i16);
        assert_eq!(c.rd16s(CTX + 0x02), duty as i16);
        assert!(c.rd16s(CTX + 0x0a) >= 0, "20 ms timer not armed for step {step}");
        assert_eq!(c.get(TIMER_TBL + 4), VMA_CYCLE_DUTY);
        // Second identical request is a fast-path no-op (AVH_LIGHT_UNCHANGED == 1) with zero writes.
        assert_zero_stock_writes(&c, "duplicate sync fast-path", &|| {
            assert_eq!(c.call(w_sync, &[STATE_ADDR, duty]) as i32, 1);
        });
    }
    // Invalid requests (below minimum 0..=3, above maximum >100, invalid steps) must return
    // AVH_LIGHT_INVALID (-2) with zero writes to CTX, TIMER_TBL, or adapter state.
    let st_snap = c.rd_bytes(STATE_ADDR, 12);
    assert_zero_stock_writes(&c, "invalid duty/step requests", &|| {
        for invalid_duty in [0u32, 1, 2, 3, 101, 255, u32::MAX] {
            assert_eq!(c.call(w_apply_duty, &[STATE_ADDR, invalid_duty]) as i32, -2);
        }
        for invalid_step in [0u32, 49, 255] {
            assert_eq!(c.call(w_apply_step, &[STATE_ADDR, invalid_step]) as i32, -2);
        }
        assert_eq!(c.call(VMA_PIC_ADJUST, &[4, 0, 2]), 0);
        assert_eq!(c.call(VMA_PIC_ADJUST, &[4, 49, 2]), 0);
    });
    assert_eq!(c.rd_bytes(STATE_ADDR, 12), st_snap);

    // Valid stock return when target already equals CTX[0x02] does not arm a timer or change target.
    init_ready_stock_state(&c, full_caps, ramps, 0, 46);
    c.call(w_reset, &[STATE_ADDR]);
    let tmr_zero = c.rd_bytes(TIMER_TBL, 30 * 12);
    assert_eq!(c.call(w_apply_duty, &[STATE_ADDR, 46]) as i32, 0); // stock returns 1 (valid)
    assert_eq!(c.rd16s(CTX + 0x0e), 46);
    assert_eq!(c.rd16s(CTX + 0x02), 46);
    assert_eq!(c.rd16s(CTX + 0x0a), -1); // no timer armed
    assert_eq!(c.rd8(CTX + 0x00), 0); // dimmer_kind cleared by 0x21993c
    assert_eq!(c.rd_bytes(TIMER_TBL, 30 * 12), tmr_zero);
    // Restore when CTX[0x0e] already equals stock's PIC_LAST_STEP issues zero stock writes.
    assert_zero_stock_writes(&c, "restore already at stock step", &|| {
        assert_eq!(c.call(w_restore, &[STATE_ADDR]) as i32, 1);
    });
    println!("Verified all 48 dimmer steps, below-floor/above-ceiling zero-write rejections, single-snapshot zone cap, and no-op valid returns.");

    // 4. Thermal clamp preservation across all 8 zones + real 0x21a160 thermal watch interaction.
    for zone in 0..8u8 {
        init_ready_stock_state(&c, tiered_caps, ramps, zone, 20);
        c.call(w_reset, &[STATE_ADDR]);
        assert_eq!(c.call(w_cap, &[]), tiered_caps[zone as usize] as u32);
        // Request Sunlight max (duty 100 -> step 48).
        assert_eq!(c.call(w_apply_duty, &[STATE_ADDR, 100]) as i32, 0);
        // Unclamped user target is 100, clamped target MUST NOT exceed cap.
        assert_eq!(c.rd16s(CTX + 0x0e), 100);
        assert_eq!(c.rd16s(CTX + 0x02), tiered_caps[zone as usize]);
        // Subsequent sync MUST NOT poke stock again while thermally clamped.
        c.write(CTX + 0x00, &[0]); // simulate ramp settled
        assert_eq!(c.call(w_sync, &[STATE_ADDR, 100]) as i32, 1);
        assert_eq!(c.rd8(CTX + 0x00), 0);
    }
    // Live thermal zone transition via real 8.11 0x21a160: cool (zone 0 -> 100%) -> hot (zone 4 -> 60%) -> cool (zone 1 -> 90%).
    init_ready_stock_state(&c, tiered_caps, ramps, 0, 100);
    c.call(w_reset, &[STATE_ADDR]);
    assert_eq!(c.call(w_apply_duty, &[STATE_ADDR, 100]) as i32, 0);
    c.write(CTX + 0x00, &[0]); // ramp done so thermal watch runs
    c.wr16(CTX + 0x0a, -1);
    c.write(STS_BASE0 + 0x1c42c, &[5]); // zone 4 (1-based 5 -> 60% cap)
    c.call(VMA_THERMAL_WATCH, &[]);
    assert_eq!(c.rd8(CTX + 0x18), 4);
    assert_eq!(c.rd16s(CTX + 0x0e), 100); // user target preserved
    assert_eq!(c.rd16s(CTX + 0x02), 60); // clamped down to 60%
    assert_eq!(c.call(w_sync, &[STATE_ADDR, 100]) as i32, 1); // adapter respects thermal cap
    assert_eq!(c.call(w_limit, &[]), 0); // still ramping
    // Cool back down to zone 1 (1-based 2 -> 90% cap).
    c.write(CTX + 0x00, &[0]);
    c.wr16(CTX + 0x0a, -1);
    assert_eq!(c.call(w_limit, &[]), 0); // readback still lags the target
    c.write(STS_BASE0 + 0xd2, &[60]);
    let check_limit = |expected| {
        assert_zero_stock_writes(&c, "thermal status", &|| {
            assert_eq!(c.call(w_limit, &[]), expected);
        });
    };
    check_limit(60);
    // A change between two otherwise valid clamped requests tears the sample.
    c.with_code_hook(
        VMA_BACKLIGHT_DUTY,
        VMA_BACKLIGHT_DUTY,
        |_| c.wr16(CTX + 0x0e, 96),
        || check_limit(0),
    );
    assert_eq!(c.rd16s(CTX + 0x0e), 96);
    c.wr16(CTX + 0x0e, 100);
    for (offset, bad) in [(0x0a, 1), (0x0c, -1), (0x0e, 60), (0x0e, 101), (0x02, 59)] {
        let saved = c.rd16s(CTX + offset);
        c.wr16(CTX + offset, bad);
        check_limit(0);
        c.wr16(CTX + offset, saved);
    }
    c.write(CTX, &[1]);
    check_limit(0);
    c.write(CTX, &[0]);
    c.write(PIC_BOOT_DONE, &[0]);
    check_limit(0);
    c.write(PIC_BOOT_DONE, &[1]);
    check_limit(60);
    c.write(STS_BASE0 + 0x1c42c, &[2]);
    c.call(VMA_THERMAL_WATCH, &[]);
    assert_eq!(c.rd8(CTX + 0x18), 1);
    assert_eq!(c.rd16s(CTX + 0x02), 90);
    println!("Verified thermal clamps across all 8 zones and live derate/recovery through real 8.11 0x21a160.");

    // 5. Full 20 ms MCU ramp loop (0x219a04) + live readback (0x284e44) UP and DOWN.
    init_ready_stock_state(&c, tiered_caps, ramps, 2, 10); // zone 2 cap = 80%, live duty = 10%
    c.call(w_reset, &[STATE_ADDR]);
    assert_eq!(c.call(w_readback, &[]), 10);
    assert_eq!(c.call(w_apply_duty, &[STATE_ADDR, 100]) as i32, 0); // clamped to 80
    assert_eq!(c.rd16s(CTX + 0x02), 80);
    for _ in 0..80 {
        c.write(TIMER_TBL, &[0u8; 30 * 12]);
        c.call(VMA_CYCLE_DUTY, &[]);
        if c.rd16s(CTX + 0x0a) < 0 {
            break;
        }
    }
    assert_eq!(c.call(w_readback, &[]), 80);
    check_limit(80);
    assert_eq!(c.get(LOG_ADDR), 70); // 70 UP commands (10 -> 80)
    assert_eq!(c.get(LOG_ADDR + 4), 0); // 0 DOWN commands
    assert_eq!(c.rd16s(CTX + 0x0a), -1);
    assert_eq!(c.rd8(CTX + 0x00), 0);
    // Ramp back down to step 7 (duty 10).
    assert_eq!(c.call(w_apply_duty, &[STATE_ADDR, 10]) as i32, 0);
    for _ in 0..80 {
        c.write(TIMER_TBL, &[0u8; 30 * 12]);
        c.call(VMA_CYCLE_DUTY, &[]);
        if c.rd16s(CTX + 0x0a) < 0 {
            break;
        }
    }
    assert_eq!(c.call(w_readback, &[]), 10);
    assert_eq!(c.get(LOG_ADDR + 4), 70); // 70 DOWN commands (80 -> 10)
    check_limit(0);
    // Zero (Display Off / black) and 100 are valid in readback; > 100 returns UINT32_MAX.
    c.write(STS_BASE0 + 0xd2, &[0]);
    assert_eq!(c.call(w_readback, &[]), 0);
    c.write(STS_BASE0 + 0xd2, &[100]);
    assert_eq!(c.call(w_readback, &[]), 100);
    c.write(STS_BASE0 + 0xd2, &[101]);
    assert_eq!(c.call(w_readback, &[]), u32::MAX);
    // Verify STSMNG slot 1 selection (STS_SEL & 0xf0 == 0 -> STS_BASE0 + STS_STRIDE).
    c.write(STS_SEL, &[0x00]);
    c.write(STS_BASE0 + STS_STRIDE + 0xd2, &[76]);
    assert_eq!(c.call(w_readback, &[]), 76);
    c.write(STS_SEL, &[0x10]);
    println!("Verified 20 ms MCU ramp loop (70 UP / 70 DOWN steps) and dual-slot STSMNG readback (0x284e44).");

    // 6. Illumination readback (0x27406c) + recovery after stock 0x364160 Day/Night edge overwrite.
    init_ready_stock_state(&c, full_caps, ramps, 0, 50);
    c.call(w_reset, &[STATE_ADDR]);
    assert_eq!(c.call(w_illum, &[]), 1); // MATERIAL_DAY
    c.write(MODE_BASE + 0x219, &[0x40]);
    assert_eq!(c.call(w_illum, &[]), 2); // MATERIAL_NIGHT
    assert_eq!(c.call(w_sync, &[STATE_ADDR, 32]) as i32, 0); // step 18
    assert_eq!(c.rd16s(CTX + 0x0e), 32);
    // Simulate stock 0x364160 applying stock Night bank step 7 (duty 10) on Night edge.
    assert_eq!(c.call(VMA_PIC_ADJUST, &[4, 7, 2]), 1);
    assert_eq!(c.rd16s(CTX + 0x0e), 10);
    // Next avh_light_sync detects CTX[14] != 32 and re-applies once.
    assert_eq!(c.call(w_sync, &[STATE_ADDR, 32]) as i32, 0);
    assert_eq!(c.rd16s(CTX + 0x0e), 32);
    assert_eq!(c.call(w_sync, &[STATE_ADDR, 32]) as i32, 1);

    // 7. Restore stock dimmer step on retirement back to Pioneer Home.
    assert_eq!(c.call(w_apply_duty, &[STATE_ADDR, 100]) as i32, 0); // Sunlight 48/48
    assert_eq!(c.rd16s(CTX + 0x0e), 100);
    assert_eq!(c.call(w_restore, &[STATE_ADDR]) as i32, 0); // restores PIC_LAST_STEP (25 -> 46)
    assert_eq!(c.rd16s(CTX + 0x0e), 46);
    assert_eq!(c.rd16s(CTX + 0x02), 46);
    assert_eq!(c.call(w_restore, &[STATE_ADDR]) as i32, 1); // idempotent after inactive
    println!("Verified illumination Day/Night readback (0x27406c), Day/Night edge reconciliation, and clean stock restore.");
}
