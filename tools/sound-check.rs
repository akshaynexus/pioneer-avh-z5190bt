//! Isolated CPU-only verification for Pioneer AVH-Z5190BT India 8.11 native
//! EQ, Subwoofer, Stage and Tone routing (`panel/port/avh811/sound.h`,
//! `panel/src/home/native_sound.rs`) and stock audio service entry points in
//! `firmware/CVJ2791-G.avh`.
//!
//! Reproducible from source.zip with zero dependency on `analysis/`.
//! No receiver hardware, no peripheral I/O, no firmware patches, no writes to
//! `target/`, `Builds/`, or `out/`.
//!
//! Usage:
//!   rustc --edition=2021 -O -D warnings -L tools/lib tools/sound-check.rs -o <bin>
//!   LD_LIBRARY_PATH=tools/lib <bin> <ABSENT_SCRATCH_PATH>
use std::{
    convert::TryInto,
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

include!("arm_cpu.rs");

const BASE: u32 = 0x200f_e600;
const STACK: u32 = 0x00e0_0f00;
const R4: i32 = R0 + 4;
const R6: i32 = R0 + 6;
const ROOTFS_OFFSET: usize = 0x0225_f400;
const ROOTFS_END: usize = 0x0354_b400;

/* Synthetic RAM windows matching stock 8.11 addresses (CPU-only Unicorn RAM). */
const STSMNG_HDR: u32 = 0xa041_5160;
const STSMNG_BASE: u32 = 0xa041_5164;
const STSMNG_STRIDE: u32 = 0x0002_1c78;
const RING_BASE: u32 = 0xa0cb_f3e8;
const RING_IDX: u32 = 0xa046_9430;
const STAGE_BUF: u32 = 0xa036_d500;
const WIRE_BUF: u32 = 0xa047_1f50;
const PKT_BUF: u32 = 0x00d1_0000;

const EQ_BAND_GETTERS: [u32; 13] = [
    BASE + 0x285bbc,
    BASE + 0x285ba4,
    BASE + 0x285b8c,
    BASE + 0x285b74,
    BASE + 0x285b5c,
    BASE + 0x285b44,
    BASE + 0x285b2c,
    BASE + 0x285b14,
    BASE + 0x285afc,
    BASE + 0x285ae4,
    BASE + 0x285acc,
    BASE + 0x285ab4,
    BASE + 0x285a9c,
];

fn encode_mov_r0_bx_lr(imm8: u32) -> [u8; 8] {
    let mut out = [0u8; 8];
    out[0..4].copy_from_slice(&(0xe3a0_0000u32 | (imm8 & 0xff)).to_le_bytes());
    out[4..8].copy_from_slice(&0xe12f_ff1eu32.to_le_bytes());
    out
}

fn encode_bx_lr() -> [u8; 4] {
    0xe12f_ff1eu32.to_le_bytes()
}

fn map_aligned(cpu: &Cpu, start: u32, len: usize, perms: u32) {
    let page = start & !4095;
    let end = (start as usize + len + 4095) & !4095;
    cpu.map(page, end - page as usize, perms);
}

fn load_stock_slice(cpu: &Cpu, stock: &[u8], avh_start: usize, avh_end: usize) {
    let vma = BASE + avh_start as u32;
    cpu.load(vma, &stock[avh_start..avh_end]);
}

fn call_arm(cpu: &Cpu, start_vma: u32, stop_vma: u32, args: &[u32]) {
    cpu.set(SP, STACK);
    cpu.set(LR, STOP);
    for (i, &val) in args.iter().enumerate() {
        cpu.set(R0 + i as i32, val);
    }
    let rc = unsafe { uc_emu_start(cpu.0, start_vma.into(), stop_vma.into(), 500_000, 50_000) };
    assert_eq!(
        (rc, cpu.reg(PC)),
        (0, stop_vma),
        "ARM emulation stopped at unexpected PC {:#x} (expected {:#x}, rc={rc})",
        cpu.reg(PC),
        stop_vma
    );
}

fn read_bytes(cpu: &Cpu, addr: u32, len: usize) -> Vec<u8> {
    let mut buf = vec![0u8; len];
    assert_eq!(
        unsafe { uc_mem_read(cpu.0, addr.into(), buf.as_mut_ptr(), len) },
        0
    );
    buf
}

fn enable_neon(cpu: &Cpu) {
    let code: [u32; 7] = [
        0xee11_0f50,
        0xe380_060f,
        0xee01_0f50,
        0xf57f_f06f,
        0xe3a0_0101,
        0xeee8_0a10,
        0xe12f_ff1e,
    ];
    let addr = 0x00d0_0000u32;
    cpu.map(addr, 4096, 5);
    for (i, w) in code.iter().enumerate() {
        cpu.write(addr + (i as u32) * 4, &w.to_le_bytes());
    }
    call_arm(cpu, addr, STOP, &[]);
}

fn verify_stock_dispatch_and_serializers(stock: &[u8]) {
    let cpu = Cpu::new(false);
    enable_neon(&cpu);

    load_stock_slice(&cpu, stock, 0x19b000, 0x19c400);
    map_aligned(&cpu, BASE + 0x225000, 0x2000, 5);
    load_stock_slice(&cpu, stock, 0x26c000, 0x26d000);
    map_aligned(&cpu, BASE + 0x27a000, 0x2000, 7);
    load_stock_slice(&cpu, stock, 0x280000, 0x281000); // 280434/2804c0/2804ec/280720
    load_stock_slice(&cpu, stock, 0x285000, 0x288000);
    load_stock_slice(&cpu, stock, 0x29b000, 0x29d000);
    load_stock_slice(&cpu, stock, 0x2df000, 0x2e0000);
    load_stock_slice(&cpu, stock, 0x2f2000, 0x2f6000);
    map_aligned(&cpu, BASE + 0x538000, 0x4000, 7);
    map_aligned(&cpu, BASE + 0x552000, 0x1000, 7);
    load_stock_slice(&cpu, stock, 0x579000, 0x57b000);
    load_stock_slice(&cpu, stock, 0x5d5000, 0x5d7000);

    map_aligned(&cpu, STSMNG_HDR, (STSMNG_STRIDE as usize) * 2 + 0x1000, 3);
    map_aligned(&cpu, RING_BASE, 34 * 292 + 64, 3);
    map_aligned(&cpu, RING_IDX, 64, 3);
    map_aligned(&cpu, STAGE_BUF, 512, 3);
    map_aligned(&cpu, WIRE_BUF, 512, 3);

    cpu.write(BASE + 0x5526dc, &encode_mov_r0_bx_lr(1));
    cpu.write(BASE + 0x5526cc, &encode_mov_r0_bx_lr(0));
    cpu.write(BASE + 0x27ae4c, &encode_mov_r0_bx_lr(0));
    cpu.write(BASE + 0x287068, &encode_mov_r0_bx_lr(0));
    cpu.write(BASE + 0x53aff0, &encode_mov_r0_bx_lr(0));
    let ref_tsk_stub: [u32; 4] = [0xe3a0_2001, 0xe1c1_20b0, 0xe3a0_0000, 0xe12f_ff1e];
    for (i, w) in ref_tsk_stub.iter().enumerate() {
        cpu.write(BASE + 0x53807c + (i as u32) * 4, &w.to_le_bytes());
    }
    let set_flg_stub: [u32; 6] = [
        0xe300_2080,
        0xe340_20e0,
        0xe582_0000,
        0xe582_1004,
        0xe3a0_0000,
        0xe12f_ff1e,
    ];
    for (i, w) in set_flg_stub.iter().enumerate() {
        cpu.write(BASE + 0x19b1b8 + (i as u32) * 4, &w.to_le_bytes());
    }
    cpu.write(BASE + 0x225f08, &encode_bx_lr());

    let run_value = |slot_idx: u8, sub_id: u32, payload: &[u8], expected_wire: &[u8]| {
        cpu.write(RING_IDX, &[slot_idx]);
        let slot_addr = RING_BASE + (slot_idx as u32) * 292;
        cpu.write(slot_addr, &[0u8; 292]);
        cpu.write(OUT + 0x80, &[0u8; 8]);
        cpu.write(OUT + 0x100, payload);
        call_arm(
            &cpu,
            BASE + 0x285fe8,
            STOP,
            &[sub_id, payload.len() as u32, OUT + 0x100, 0],
        );
        assert_eq!(cpu.reg(R0), 1, "stock_audio_value({sub_id}) returned 0");
        assert_eq!(cpu.get(OUT + 0x80), 5);
        assert_eq!(cpu.get(OUT + 0x84), 0x2000);
        assert_eq!(read_bytes(&cpu, RING_IDX, 1)[0], (slot_idx + 1) % 34);
        assert_eq!(read_bytes(&cpu, slot_addr, 1)[0], 8);

        cpu.write(WIRE_BUF, &[0u8; 64]);
        call_arm(&cpu, BASE + 0x2f56f4, BASE + 0x225f08, &[slot_addr + 4]);
        assert_eq!(cpu.reg(R0), 0x8000);
        assert_eq!(cpu.reg(R0 + 1), 2);
        let desc_ptr = cpu.reg(R0 + 2);
        let wire_ptr = cpu.get(desc_ptr);
        let wire_len = (cpu.get(desc_ptr + 4) & 0xffff) as usize;
        assert_eq!(wire_ptr, WIRE_BUF + 16);
        assert_eq!(wire_len, expected_wire.len());
        assert_eq!(read_bytes(&cpu, wire_ptr, wire_len), expected_wire);
    };

    let geq: [u8; 14] = [
        12,
        10,
        8,
        6,
        4,
        2,
        0,
        (-2i8) as u8,
        (-4i8) as u8,
        (-6i8) as u8,
        (-8i8) as u8,
        (-10i8) as u8,
        (-12i8) as u8,
        5,
    ];
    // Stage sub_id 0: paired absolute {wire_fader (+F/-R), wire_balance (-L/+R)}.
    run_value(0, 0, &[10u8, (-12i8) as u8], &[0x90, 0x00, 0x0a, 0xf4]);
    run_value(1, 0, &[(-15i8) as u8, 15u8], &[0x90, 0x00, 0xf1, 0x0f]);
    run_value(2, 0, &[20u8, (-8i8) as u8], &[0x90, 0x00, 0x14, 0xf8]);
    run_value(3, 0, &[0u8, 0u8], &[0x90, 0x00, 0x00, 0x00]);

    let mut exp_geq = vec![0x90, 0x01];
    exp_geq.extend_from_slice(&geq);
    run_value(4, 1, &geq, &exp_geq);
    // Cutoff + selected slopes (-12, -18, -24, -36 dB/oct) in Std (ch=2) & Net (ch=5).
    run_value(1, 2, &[2, 0, 5 | (4 << 5)], &[0x90, 0x02, 2, 0, 0x85]);
    run_value(2, 2, &[5, 0, 0 | (2 << 5)], &[0x90, 0x02, 5, 0, 0x40]);
    run_value(3, 2, &[2, 0, 7 | (3 << 5)], &[0x90, 0x02, 2, 0, 0x67]); // -18 dB/oct
    run_value(4, 2, &[5, 0, 8 | (6 << 5)], &[0x90, 0x02, 5, 0, 0xc8]); // -36 dB/oct
    run_value(5, 2, &[2, 3, 0], &[0x90, 0x02, 2, 3, 0]);
    run_value(6, 2, &[5, 3, 1], &[0x90, 0x02, 5, 3, 1]);
    run_value(7, 3, &[1, 0, 9], &[0x90, 0x03, 1, 0, 9]);
    run_value(8, 3, &[1, 1, 8], &[0x90, 0x03, 1, 1, 8]);
    run_value(33, 2, &[2, 3, 1], &[0x90, 0x02, 2, 3, 1]);

    // Out-of-range sub_id rejected with return value 0.
    cpu.write(RING_IDX, &[0]);
    cpu.write(OUT + 0x80, &[0u8; 8]);
    call_arm(&cpu, BASE + 0x285fe8, STOP, &[15, 1, OUT + 0x100, 0]);
    assert_eq!(cpu.reg(R0), 0);
    assert_eq!(cpu.get(OUT + 0x80), 0);

    let run_cmd = |slot_idx: u8, cmd_id: u32, expected_byte: u8| {
        cpu.write(RING_IDX, &[slot_idx]);
        let slot_addr = RING_BASE + (slot_idx as u32) * 292;
        cpu.write(slot_addr, &[0u8; 292]);
        cpu.write(OUT + 0x80, &[0u8; 8]);
        call_arm(&cpu, BASE + 0x286060, STOP, &[cmd_id, 0]);
        assert_eq!(cpu.reg(R0), 1, "stock_audio_cmd({cmd_id}) returned 0");
        assert_eq!(cpu.get(OUT + 0x80), 5);
        assert_eq!(cpu.get(OUT + 0x84), 0x2000);
        assert_eq!(read_bytes(&cpu, slot_addr, 1)[0], 8);

        cpu.write(WIRE_BUF, &[0u8; 64]);
        call_arm(&cpu, BASE + 0x2f56f4, BASE + 0x225f08, &[slot_addr + 4]);
        assert_eq!(cpu.reg(R0), 0x8000);
        assert_eq!(cpu.reg(R0 + 1), 1);
        let desc_ptr = cpu.reg(R0 + 2);
        let wire_ptr = cpu.get(desc_ptr);
        let wire_len = (cpu.get(desc_ptr + 4) & 0xffff) as usize;
        assert_eq!(wire_len, 2);
        assert_eq!(read_bytes(&cpu, wire_ptr, 2), &[0x90, expected_byte]);
    };

    run_cmd(8, 31, 0xb2); // Subwoofer ON
    run_cmd(9, 32, 0xb3); // Subwoofer OFF
    run_cmd(10, 46, 0xcd); // EQ Custom1
    run_cmd(11, 47, 0xce); // EQ Custom2

    cpu.write(OUT + 0x80, &[0u8; 8]);
    call_arm(&cpu, BASE + 0x286060, STOP, &[101, 0]);
    assert_eq!(cpu.reg(R0), 0);
    assert_eq!(cpu.get(OUT + 0x80), 0);

    println!("Unicorn stock 8.11 dispatch + serializer checks passed (Stage balance/fader, GEQ, sub on/off, cutoff, slopes, phase, sub level, wrap, bounds).");
    verify_stock_tone(stock, &cpu);
}

// Reuse the synthetic Task 31 ring and RTOS setup above. Exercise the
// original parser, getters, menu rows, action switches and serializers.
// Keep external context synthetic and stop before the link function.
fn verify_stock_tone(stock: &[u8], cpu: &Cpu) {
    let call_u32 = |addr| {
        call_arm(cpu, addr, STOP, &[]);
        cpu.reg(R0)
    };
    cpu.write(RING_IDX, &[0]);
    cpu.write(OUT + 0x80, &[0; 8]);
    map_aligned(cpu, PKT_BUF, 4096, 3);
    map_aligned(cpu, BASE + 0x275000, 0x1000, 7);
    cpu.write(BASE + 0x275bf0, &encode_bx_lr());
    cpu.write(BASE + 0x5526cc, &stock[0x5526cc..0x552f2c]);
    cpu.flush_tb();

    const UI: u32 = 0xa054ff40;
    const MEN: u32 = 0xa008a204;
    const SEL: u32 = 0xa0094de6;
    for (a, b) in [
        (0x2c7000, 0x2c8000),
        (0x2da000, 0x2db000),
        (0x5d3000, 0x5d4000),
        (0xc0a154, 0xc0a498),
        (0x4161ec, 0x416204),
        (0x419008, 0x4191a8),
        (0x3da900, 0x3da954),
        (0x3e96fc, 0x3e9988),
        (0x3ee308, 0x3ee43c),
        (0x409fec, 0x40a1f4),
        (0x40c4e8, 0x40c640),
        (0x412d90, 0x4131b8),
        (0xbcc580, 0xbcca00),
        (0xbcf510, 0xbcf810),
        (0xbd6040, 0xbd6050),
    ] {
        load_stock_slice(cpu, stock, a, b);
    }
    for a in [0x273fa0, 0x1d1c68, 0x1d8aa0, 0x30823c, 0x31688c, 0x325ce4] {
        map_aligned(cpu, BASE + a, 8, 7);
    }
    // UI context and external gate dependencies are synthetic. Run actual gate and status getters.
    for a in [
        0x273fa0, 0x1d1c68, 0x1d8aa0, 0x274e08, 0x418b7c, 0x418bf8, 0x418cdc, 0x418dec, 0x418e48,
        0x30823c, 0x31688c, 0x27402c, 0x285120, 0x325ce4, 0x275ef4, 0x276038,
    ] {
        cpu.write(BASE + a, &encode_mov_r0_bx_lr(0));
    }
    map_aligned(cpu, UI, 0x400, 3);
    map_aligned(cpu, SEL, 16, 3);
    map_aligned(cpu, MEN - 0x400, 0x600, 3);
    let word = |off: usize| u32::from_le_bytes(stock[off..off + 4].try_into().unwrap());
    const MODEL: u32 = 0xa05bbca0;
    map_aligned(cpu, MODEL, 64, 3);
    assert_eq!(word(0xc0a1cc), 0x204);
    call_arm(cpu, BASE + 0x552714, BASE + 0x552f10, &[4, 2]);
    assert_eq!(cpu.get(MODEL + 36), word(0xc0a1d0));
    assert_eq!(read_bytes(cpu, cpu.get(MODEL + 36), 12), b"AVH-Z5190BT\0");
    call_arm(cpu, BASE + 0x4161ec, BASE + 0x416204, &[]);
    assert_eq!((cpu.get(UI + 4), cpu.get(UI)), (4, 2));
    println!("PASS stock model lookup and menu initialization AVH-Z5190BT class 4 variant 2");
    let string = |id: usize| {
        let off = (word(0xc37b54 + (id - 0x1da) * 4) - BASE) as usize;
        std::str::from_utf8(stock[off..].split(|&b| b == 0).next().unwrap()).unwrap()
    };
    // Record index, English title ID, action key, callback, value table, labels.
    let rows = [
        (
            0usize,
            0x1da,
            12,
            0x40a1a0,
            0xbcf540,
            vec!["Bass Boost", "0", "+1", "+2", "+3", "+4", "+5", "+6"],
        ),
        (
            3,
            0x1eb,
            15,
            0x3ee3c8,
            0xbcf800,
            vec!["Loudness", "Off", "Low", "Mid", "High"],
        ),
        (
            4,
            0x1f0,
            16,
            0x3ee368,
            0xbcf520,
            vec!["Automatic Level Control", "Off", "Mode1", "Mode2"],
        ),
        (
            5,
            0x1f4,
            17,
            0x3ee308,
            0xbcf510,
            vec!["Sound Retriever", "Off", "Mode1", "Mode2"],
        ),
    ];
    for (idx, title, key, handler, table, labels) in &rows {
        let row = 0xcaf960 + 36 * idx;
        assert_eq!(word(row + 12) & 65535, *title as u32);
        assert_eq!(word(row + 28) & 65535, *key);
        assert_eq!(word(row + 32), BASE + handler);
        assert_eq!(string(*title), labels[0]);
        for (i, &label) in labels[1..].iter().enumerate() {
            let id = word(table + i * 2) & 65535;
            assert_eq!(id as usize, title + 1 + i);
            assert_eq!(string(id as usize), label);
        }
        println!("row {row:x} key {key} -> {handler:x} {:?}", labels);
    }
    const GET: [u32; 5] = [0x285e2c, 0x285e5c, 0x285e44, 0x2859c8, 0x285a28];
    let get = || GET.map(|off| call_u32(BASE + off));
    let show = |profile: u32| {
        cpu.write(UI, &profile.to_le_bytes());
        for (i, ..) in &rows {
            cpu.write(MEN + 36 * (*i as u32) + 14, &0xffffu16.to_le_bytes());
        }
        call_arm(cpu, BASE + 0x412d90, BASE + 0x4131b8, &[]);
        [0u32, 3, 4, 5].map(|i| cpu.get(MEN + 36 * i + 14) & 65535)
    };
    let parse = |active: u32, b: u8, on: u8, l: u8, a: u8, r: u8| {
        let mut f = [0u8; 32];
        f[0x18] = 0x8f | (b << 4);
        f[0x17] = 0xf1 | (on << 3) | (l << 1);
        f[0x19] = 0xf9 | (a << 1);
        f[0x10] = 0x8f | (r << 4);
        cpu.write(PKT_BUF, &f);
        cpu.set(R4, PKT_BUF);
        cpu.set(R6, active);
        call_arm(cpu, BASE + 0x2da3dc, BASE + 0x2da678, &[PKT_BUF, active]);
    };
    for (hdr, slot) in [(0x10u8, 0), (0u8, 1)] {
        cpu.write(STSMNG_HDR, &[hdr]);
        let active = call_u32(BASE + 0x29b9b4);
        assert_eq!(active, STSMNG_BASE + slot * STSMNG_STRIDE);
        assert_eq!(get(), [0; 5]);
        // Exhaust the ten input bits, including reserved codes. The UI
        // displays fallback labels for invalid values. The bridge rejects them.
        for i in 0u32..1024 {
            let [b, on, l, a, r] = [
                i % 8,
                (i / 8) % 2,
                (i / 16) % 4,
                (i / 64) % 4,
                (i / 256) % 4,
            ]
            .map(|v| v as u8);
            parse(active, b, on, l, a, r);
            let enumval = |v: u8| u32::from((v + 1) % 4);
            assert_eq!(
                get(),
                [
                    b.into(),
                    u32::from(on + 1),
                    enumval(l),
                    enumval(a),
                    enumval(r)
                ]
            );
            assert_eq!(
                show(2),
                [
                    0x1db + u32::from(b % 7),
                    0x1ec + u32::from(on) * enumval(l),
                    0x1f1 + u32::from(if a == 3 { 0 } else { a }),
                    0x1f5 + u32::from(if r == 3 { 0 } else { r })
                ]
            );
        }
        parse(active, 6, 1, 2, 2, 1);
        assert_eq!(show(0), [0x1e1, 65535, 65535, 65535]);
        for profile in 1..=9 {
            assert_eq!(show(profile), [0x1e1, 0x1ef, 0x1f3, 0x1f6]);
        }
        println!("PASS slot {slot}, zero boot, 1024 frames with nonzero neighbor bits, valid + reserved codes, menu labels and profile flags");
    }
    assert_eq!(show(2), [0x1e1, 0x1ef, 0x1f3, 0x1f6]);
    for (source, gate, mode) in [(1u8, 0u32, 1u8), (2, 1, 1), (1, 0, 2), (2, 1, 2)] {
        let active = call_u32(BASE + 0x29b9b4);
        cpu.write(active, &[source]);
        cpu.write(active + 0x1c543, &[mode]);
        call_arm(cpu, BASE + 0x3e96fc, BASE + 0x3e9988, &[]);
        for i in [0, 3, 4, 5] {
            assert_eq!(cpu.get(MEN + 36 * i), gate);
        }
    }
    assert_eq!(cpu.get(RING_IDX), 0);
    assert_eq!(cpu.get(OUT + 0x80), 0);
    println!("PASS stock UI 3e96fc through 419008 with synthetic context, allowed 0/1 in both speaker modes, no readback or gate sends");
    let live = read_bytes(cpu, STSMNG_BASE, 2 * STSMNG_STRIDE as usize);
    for (_, _, key, _, _, labels) in &rows {
        let bass = *key == 12;
        let max = labels.len() - 2;
        for i in (0..=max + 1).chain([65535]) {
            cpu.write(SEL, &key.to_le_bytes()[..2]);
            cpu.write(UI + 0x86, &(i as u16).to_le_bytes());
            cpu.write(UI + 0xdc, &3u16.to_le_bytes());
            cpu.write(UI + 0x84, &[(i as u8).wrapping_add(3)]);
            cpu.write(RING_IDX, &[33]);
            cpu.write(RING_BASE, &[0; 34 * 292]);
            cpu.write(OUT + 0x80, &[0; 8]);
            let slot = RING_BASE + 33 * 292;
            let mut args = Vec::new();
            cpu.with_code_hook(
                BASE + 0x285fe8,
                BASE + 0x286060,
                |pc| {
                    if pc == BASE + 0x285fe8 || pc == BASE + 0x286060 {
                        args.push([
                            pc - BASE,
                            cpu.reg(R0),
                            cpu.reg(R0 + 1),
                            if bass {
                                cpu.get(cpu.reg(R0 + 2)) & 255
                            } else {
                                0
                            },
                            if bass { cpu.reg(R0 + 3) } else { 0 },
                        ]);
                    }
                },
                || {
                    call_arm(
                        cpu,
                        BASE + if bass { 0x40c4e8 } else { 0x409fec },
                        STOP,
                        &[],
                    )
                },
            );
            if i > max {
                assert_eq!(cpu.get(RING_IDX), 33);
                assert_eq!(cpu.get(OUT + 0x80), 0);
                assert!(args.is_empty());
                continue;
            }
            let (id, wire) = match key {
                12 => (7, vec![0x90, 7, i as u8]),
                15 => (17 + i, vec![0x90, 0x35 + i as u8]),
                16 => (69 + i, vec![0x90, 0xea + i as u8]),
                17 => (60 - i, vec![0x90, [0xdb, 0xe3, 0xda][i]]),
                _ => unreachable!(),
            };
            assert_eq!(
                args,
                vec![if bass {
                    [0x285fe8, 7, 1, i as u32, 0]
                } else {
                    [0x286060, id as u32, 0, 0, 0]
                }]
            );
            assert_eq!(cpu.get(RING_IDX), 0);
            assert_eq!(cpu.get(slot) & 255, 8);
            assert_eq!(cpu.get(OUT + 0x80), 5);
            assert_eq!(cpu.get(OUT + 0x84), 0x2000);
            cpu.write(WIRE_BUF, &[0; 64]);
            cpu.write(STACK - 256, &[0xa5; 256]);
            call_arm(cpu, BASE + 0x2f56f4, BASE + 0x225f08, &[slot + 4]);
            assert_eq!(cpu.reg(R0), 0x8000);
            assert_eq!(cpu.reg(R0 + 1), if bass { 2 } else { 1 });
            let desc = cpu.reg(R0 + 2);
            let packet = read_bytes(cpu, cpu.get(desc), (cpu.get(desc + 4) & 65535) as usize);
            assert_eq!(packet, wire);
            assert_eq!(read_bytes(cpu, STSMNG_BASE, live.len()), live);
        }
    }
    println!("PASS 17 selections, 8 out-of-range rejections, one bounded command per valid selection, ring wrap, no live-state mutations, stop before 225f08.");
}
fn verify_stock_readback_parsers_and_getters(stock: &[u8]) {
    let cpu = Cpu::new(false);
    enable_neon(&cpu);

    load_stock_slice(&cpu, stock, 0x19b000, 0x19c400);
    map_aligned(&cpu, BASE + 0x275000, 0x1000, 7);
    map_aligned(&cpu, BASE + 0x27a000, 0x2000, 7);
    load_stock_slice(&cpu, stock, 0x280000, 0x281000); // 280434/2804c0/2804ec
    load_stock_slice(&cpu, stock, 0x285000, 0x288000);
    load_stock_slice(&cpu, stock, 0x29b000, 0x29d000); // real 29b704 + 29b9b4
    load_stock_slice(&cpu, stock, 0x2c7000, 0x2ca000); // real 2c77bc + 2c77cc + 2c8cf4
    load_stock_slice(&cpu, stock, 0x2da000, 0x2dc000); // real 2da3dc, 2da678, 2dab1c..2dac3c
    map_aligned(&cpu, BASE + 0x552000, 0x1000, 7);
    load_stock_slice(&cpu, stock, 0x5d3000, 0x5d7000); // real lookup tables

    map_aligned(&cpu, STSMNG_HDR, (STSMNG_STRIDE as usize) * 2 + 0x1000, 3);
    map_aligned(&cpu, PKT_BUF, 4096, 3);

    cpu.write(BASE + 0x5526dc, &encode_mov_r0_bx_lr(1));
    cpu.write(BASE + 0x5526cc, &encode_mov_r0_bx_lr(0));
    cpu.write(BASE + 0x27ae4c, &encode_mov_r0_bx_lr(0));
    cpu.write(BASE + 0x287068, &encode_mov_r0_bx_lr(0));
    cpu.write(BASE + 0x275b44, &encode_bx_lr());
    cpu.write(BASE + 0x275bf0, &encode_bx_lr());

    let call_u32 = |vma: u32| -> u32 {
        call_arm(&cpu, vma, STOP, &[]);
        cpu.reg(R0)
    };
    let read_eq = || -> [i32; 13] {
        let mut out = [0i32; 13];
        for (i, &vma) in EQ_BAND_GETTERS.iter().enumerate() {
            out[i] = call_u32(vma) as i32;
        }
        out
    };

    // 1. Uninitialized boot state (29c818 zeroes 0x1c482..0x1c54e) on both double-buffer slots.
    for &(hdr, exp_slot) in &[(0x10u8, 0u32), (0x00u8, 1u32)] {
        cpu.write(STSMNG_HDR, &[hdr]);
        assert_eq!(call_u32(BASE + 0x29b704), exp_slot);
        let active = call_u32(BASE + 0x29b9b4);
        assert_eq!(active, STSMNG_BASE + exp_slot * STSMNG_STRIDE);
        cpu.write(active + 0x1c482, &[0u8; 204]);

        assert_eq!(call_u32(BASE + 0x285bec), 0);
        assert_eq!(read_eq(), [0; 13]);
        assert_eq!(call_u32(BASE + 0x285c04), 0);
        assert_eq!(call_u32(BASE + 0x285740), 0);
        assert_eq!(call_u32(BASE + 0x285758) as i32, 0);
        assert_eq!(call_u32(BASE + 0x2857d0), 0);
        assert_eq!(call_u32(BASE + 0x285860), 0);
        assert_eq!(call_u32(BASE + 0x2858f0), 0);
        assert_eq!(call_u32(BASE + 0x2859b0), 0);
        assert_eq!(call_u32(BASE + 0x285e5c), 0);
        assert_eq!(call_u32(BASE + 0x286104) as i32, 0);
        assert_eq!(call_u32(BASE + 0x286138) as i32, 0);
    }

    // 2. Real 2dab1c..2dac3c EQ status parser + all 13 ldrsb band getters across
    //    non-flat Custom1 (11), Custom2 (12), non-Custom (2), and invalid (0x0f -> 0).
    let eq_cases: &[(u8, u8, u32, [i8; 13])] = &[
        (
            0x10,
            0x0a,
            11,
            [-12, -10, -8, -6, -4, -2, 0, 2, 4, 6, 8, 10, 12],
        ),
        (
            0x00,
            0x0b,
            12,
            [12, 8, 4, 0, -4, -8, -12, -6, -2, 2, 6, 10, -10],
        ),
        (
            0x10,
            0x01,
            2,
            [6, 6, 4, 2, 0, -2, -2, 0, 2, 4, 4, 2, 0],
        ),
        (0x00, 0x0f, 0, [0; 13]),
    ];
    for &(hdr, wire_preset, exp_preset, gains) in eq_cases {
        cpu.write(STSMNG_HDR, &[hdr]);
        let active = call_u32(BASE + 0x29b9b4);
        let mut frame = [0u8; 32];
        frame[0x0e] = (wire_preset << 4) | 0x03;
        for i in 0..13 {
            frame[0x0f + i] = gains[i] as u8;
        }
        cpu.write(PKT_BUF, &frame);
        cpu.set(R4, PKT_BUF);
        cpu.set(R6, active);
        call_arm(&cpu, BASE + 0x2dab1c, BASE + 0x2dac3c, &[PKT_BUF]);
        assert_eq!(call_u32(BASE + 0x285bec), exp_preset);
        assert_eq!(read_eq(), gains.map(i32::from));
    }

    // 3. Real 2c8cf4 Sub/Crossover parser for Standard (1) & Network (2) modes,
    //    both double-buffer slots, all slopes (-6..-36 + wire0), cutoffs, phase, signed level.
    for &(hdr, mode_wire, exp_mode, phase_bit) in &[
        (0x10u8, 0u8, 1u32, 4u8),
        (0x00u8, 1u8, 2u32, 6u8),
    ] {
        cpu.write(STSMNG_HDR, &[hdr]);
        let active = call_u32(BASE + 0x29b9b4);
        for wire_slope in 0u8..=6u8 {
            let wire_cutoff = (wire_slope + 3) % 11;
            let phase_w = wire_slope & 1;
            let level_db: i8 = match wire_slope {
                0 => -24,
                1 => -18,
                2 => -1,
                3 => 0,
                4 => 4,
                5 => 7,
                _ => 10,
            };
            let mut pkt = [0u8; 16];
            pkt[0] = mode_wire;
            pkt[1] = phase_w << phase_bit;
            pkt[6] = (wire_slope << 5) | wire_cutoff;
            pkt[0xb] = level_db as u8;
            cpu.write(PKT_BUF, &pkt);
            call_arm(&cpu, BASE + 0x2c8cf4, STOP, &[PKT_BUF, active]);

            assert_eq!(call_u32(BASE + 0x285740), exp_mode);
            assert_eq!(call_u32(BASE + 0x285860), u32::from(wire_slope) + 1);
            assert_eq!(call_u32(BASE + 0x2857d0), u32::from(wire_cutoff) + 1);
            assert_eq!(call_u32(BASE + 0x2858f0), u32::from(phase_w) + 1);
            assert_eq!(call_u32(BASE + 0x285758) as i32, i32::from(level_db));
        }
    }

    // 4. Real 2da3dc & 2da678 Stage + Rear-out parsers and signed -25..+25 getters.
    for &(hdr, fad, bal, rear_bit, exp_rear) in &[
        (0x10u8, 25i8, -25i8, 0u8, 1u32),
        (0x00u8, -25i8, 25i8, 1u8, 2u32),
        (0x10u8, 20i8, -22i8, 0u8, 1u32),
        (0x00u8, -15i8, 12i8, 0u8, 1u32),
        (0x10u8, 0i8, 0i8, 1u8, 2u32),
    ] {
        cpu.write(STSMNG_HDR, &[hdr]);
        let active = call_u32(BASE + 0x29b9b4);
        let mut frame = [0u8; 32];
        frame[0x13] = fad as u8;
        frame[0x14] = bal as u8;
        frame[0x16] = 0x04;
        frame[0x17] = 0x08;
        frame[0x19] = rear_bit;
        cpu.write(PKT_BUF, &frame);
        cpu.set(R4, PKT_BUF);
        cpu.set(R6, active);
        call_arm(&cpu, BASE + 0x2da3dc, BASE + 0x2da498, &[PKT_BUF, active]);
        cpu.set(R4, PKT_BUF);
        cpu.set(R6, active);
        call_arm(&cpu, BASE + 0x2da678, BASE + 0x2da6cc, &[PKT_BUF, active]);

        assert_eq!(call_u32(BASE + 0x286138) as i32, i32::from(fad));
        assert_eq!(call_u32(BASE + 0x286104) as i32, i32::from(bal));
        assert_eq!(call_u32(BASE + 0x2859b0), exp_rear);
        assert!(matches!(call_u32(BASE + 0x285e5c), 1 | 2));
    }

    println!("Unicorn stock 8.11 readback parsers + audio/stage getters passed (double-buffer, 13 ldrsb bands, Std/Net, slopes -6..-36, stage -25..+25). stock_sub_enabled checked only in uninitialized state.");
}

fn verify_linux_pcm_channel_ceiling(stock: &[u8]) {
    assert_eq!(
        &stock[ROOTFS_OFFSET..ROOTFS_OFFSET + 4],
        b"hsqs",
        "expected SquashFS magic at 0x225f400 in firmware/CVJ2791-G.avh"
    );
    assert!(ROOTFS_END <= stock.len());

    let out = Command::new("tools/bin/unsquashfs")
        .args([
            "-o",
            &ROOTFS_OFFSET.to_string(),
            "-cat",
            "firmware/CVJ2791-G.avh",
            "lib/modules/3.14.19/extra/gerda_pcm.ko",
        ])
        .output()
        .expect("run unsquashfs directly on firmware/CVJ2791-G.avh");
    assert!(
        out.status.success(),
        "failed to extract gerda_pcm.ko directly from CVJ2791-G.avh: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let ko = out.stdout;

    assert_eq!(&ko[0..4], b"\x7fELF");
    assert_eq!(ko[4], 1);
    let e_shoff = u32::from_le_bytes(ko[32..36].try_into().unwrap()) as usize;
    let e_shentsize = u16::from_le_bytes(ko[46..48].try_into().unwrap()) as usize;
    let e_shnum = u16::from_le_bytes(ko[48..50].try_into().unwrap()) as usize;
    let e_shstrndx = u16::from_le_bytes(ko[50..52].try_into().unwrap()) as usize;
    let strtab_hdr = e_shoff + e_shstrndx * e_shentsize;
    let strtab_off =
        u32::from_le_bytes(ko[strtab_hdr + 16..strtab_hdr + 20].try_into().unwrap()) as usize;

    let mut rodata = None;
    for i in 0..e_shnum {
        let h = e_shoff + i * e_shentsize;
        let name_off = u32::from_le_bytes(ko[h..h + 4].try_into().unwrap()) as usize;
        let name_bytes = &ko[strtab_off + name_off..];
        let name_end = name_bytes.iter().position(|&b| b == 0).unwrap();
        if &name_bytes[..name_end] == b".rodata" {
            let off = u32::from_le_bytes(ko[h + 16..h + 20].try_into().unwrap()) as usize;
            let sz = u32::from_le_bytes(ko[h + 20..h + 24].try_into().unwrap()) as usize;
            rodata = Some(&ko[off..off + sz]);
            break;
        }
    }
    let ro = rodata.expect("missing .rodata in gerda_pcm.ko");
    for (label, base, exp_max_rate) in [
        ("capture", 0x30usize, 48000u32),
        ("playback", 0x70usize, 192000u32),
    ] {
        let fmts = u64::from_le_bytes(ro[base + 0x08..base + 0x10].try_into().unwrap());
        let rmin = u32::from_le_bytes(ro[base + 0x14..base + 0x18].try_into().unwrap());
        let rmax = u32::from_le_bytes(ro[base + 0x18..base + 0x1c].try_into().unwrap());
        let cmin = u32::from_le_bytes(ro[base + 0x1c..base + 0x20].try_into().unwrap());
        let cmax = u32::from_le_bytes(ro[base + 0x20..base + 0x24].try_into().unwrap());
        // 0x44 = SNDRV_PCM_FMTBIT_S16_LE (1 << 2) | SNDRV_PCM_FMTBIT_S24_LE (1 << 6)
        assert_eq!(
            (fmts, rmin, rmax, cmin, cmax),
            (0x44, 8000, exp_max_rate, 1, 2),
            "unexpected gerda_pcm {label} snd_pcm_hardware"
        );
    }
    println!("Verified gerda_pcm.ko directly from CVJ2791-G.avh: capture and playback support 1..2 channels (S16_LE|S24_LE only).");
}

fn verify_native_sound_rust(work_dir: &Path) {
    let rs_abs = fs::canonicalize("panel/src/home/native_sound.rs")
        .expect("panel/src/home/native_sound.rs missing");
    let driver = work_dir.join("native_sound_test.rs");
    let bin = work_dir.join("native_sound_test");

    // Minimal standalone test harness mirroring panel/src/home/abi.rs & mod.rs types
    // so native_sound.rs compiles and runs all unit tests without touching target/.
    let code = format!(
        r#"
#![allow(dead_code)]
use std::sync::{{atomic::{{AtomicU32, Ordering}}, Mutex}};

mod menu {{
    pub const STAGE_UI_READY: u8 = 1 << 0;
    pub const STAGE_UI_EDITABLE: u8 = 1 << 1;
    pub const STAGE_UI_FADER_AVAIL: u8 = 1 << 2;
    pub const STAGE_UI_HAS_BALANCE: u8 = 1 << 3;
    pub const STAGE_UI_HAS_FADER: u8 = 1 << 4;
    pub const STAGE_UI_BAL_OOR: u8 = 1 << 5;
    pub const STAGE_UI_FAD_OOR: u8 = 1 << 6;
    pub const STAGE_UI_REAR_SUB: u8 = 1 << 7;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum Command {{
        Choose(&'static str, i16),
        Delta(&'static str, i16),
        Tap(&'static str),
        Confirm(&'static str),
    }}
}}

mod ui {{
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum Knob {{
        Equalize(usize, usize),
        Cutoff,
    }}
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum Act {{
        Preset(usize),
        Flat,
        Adjust(Knob, i32),
        Menu(crate::menu::Command),
    }}
}}

mod home {{
    use crate::{{menu::Command, ui::{{Act, Knob}}}};
    use super::{{AtomicU32, Ordering}};

    pub const FRAME: i32 = 1;
    pub const INVALID: i32 = -1;
    pub const STATE: i32 = -2;
    pub const BUSY: i32 = -3;
    pub const STALE: i32 = -5;
    pub type Reply<T> = Result<T, i32>;

    pub const INTENT_EQ_PARTIAL: u16 = 1 << 0;
    pub const INTENT_EQ_BULK: u16 = 1 << 1;
    pub const INTENT_SLOT_SWITCH: u16 = 1 << 2;
    pub const INTENT_SUB_CUTOFF: u16 = 1 << 4;
    pub const INTENT_SUB_SLOPE: u16 = 1 << 5;
    pub const STAGE_INTENT_BALANCE: u8 = 1 << 0;
    pub const STAGE_INTENT_FADER: u8 = 1 << 1;
    pub const STAGE_INTENT_CENTER: u8 = 1 << 2;

    static NEXT: AtomicU32 = AtomicU32::new(100);
    pub fn token() -> u32 {{
        NEXT.fetch_add(1, Ordering::Relaxed)
    }}

    #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
    pub struct SoundIntent {{
        pub eq_mask: u16,
        pub flags: u16,
    }}

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum Input {{
        Down(u16, u16),
    }}

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub struct Tuning {{
        pub gains: [i8; 13],
        pub sub_enabled: bool,
        pub cutoff: u8,
        pub sub_db: i8,
        pub reversed: bool,
    }}
    impl Tuning {{
        const FLAT: Self = Self {{
            gains: [0; 13],
            sub_enabled: false,
            cutoff: 5,
            sub_db: 0,
            reversed: false,
        }};
    }}

    #[derive(Clone, Debug, Eq, PartialEq)]
    pub struct Mixer {{
        presets: [Tuning; 2],
        previous: [Option<Tuning>; 2],
        slot: usize,
    }}
    impl Mixer {{
        pub fn new() -> Self {{
            Self {{
                presets: [Tuning::FLAT; 2],
                previous: [None; 2],
                slot: 0,
            }}
        }}
        pub fn tuning(&self) -> Tuning {{ self.presets[self.slot] }}
        pub fn apply(&mut self, next: Tuning) {{
            if self.presets[self.slot] != next {{
                self.previous[self.slot] = Some(self.presets[self.slot]);
                self.presets[self.slot] = next;
            }}
        }}
        pub fn clear_undo(&mut self) {{ self.previous[self.slot] = None; }}
        pub fn undo_ready(&self) -> bool {{ self.previous[self.slot].is_some() }}
        pub fn curve(&self) -> [i8; 13] {{ self.presets[self.slot].gains }}
        pub fn slot(&self) -> usize {{ self.slot }}
        pub fn sub(&self) -> bool {{ self.presets[self.slot].sub_enabled }}
        pub fn cutoff(&self) -> u8 {{ self.presets[self.slot].cutoff }}
        pub fn trim(&self) -> i8 {{ self.presets[self.slot].sub_db }}
        pub fn reversed(&self) -> bool {{ self.presets[self.slot].reversed }}
        pub fn select_slot(&mut self, s: usize) {{ if s < 2 {{ self.slot = s; }} }}
        pub fn change(&mut self, lo: usize, hi: usize, dir: i32) {{
            let mut t = self.tuning();
            for i in lo..=hi {{ t.gains[i] += (2 * dir) as i8; }}
            self.apply(t);
        }}
        pub fn flatten(&mut self) {{
            let mut t = self.tuning();
            t.gains = [0; 13];
            self.apply(t);
        }}
        pub fn set_sub(&mut self, v: i32) {{
            let mut t = self.tuning();
            t.sub_enabled = v != 0;
            self.apply(t);
        }}
        pub fn set_cutoff(&mut self, v: i32) {{
            let mut t = self.tuning();
            t.cutoff = v.clamp(0, 10) as u8;
            self.apply(t);
        }}
        pub fn set_trim(&mut self, v: i32) {{
            let mut t = self.tuning();
            t.sub_db = v.clamp(-24, 10) as i8;
            self.apply(t);
        }}
        pub fn set_reversed(&mut self, v: i32) {{
            let mut t = self.tuning();
            t.reversed = v != 0;
            self.apply(t);
        }}
    }}

    #[derive(Clone, Debug, Eq, PartialEq)]
    pub struct Settings {{
        pub mixer: Mixer,
        lp_order: i16,
        balance: i16,
        fader: i16,
    }}
    impl Settings {{
        pub fn value(&self, key: &str) -> i16 {{
            match key {{
                "lp_order" => self.lp_order,
                "balance" => self.balance,
                "fader" => self.fader,
                _ => panic!("unexpected key {{key}}"),
            }}
        }}
        pub fn set(&mut self, key: &str, v: i16) -> bool {{
            match key {{
                "lp_order" if matches!(v, 0 | 1) => {{ self.lp_order = v; true }}
                "balance" if (-15..=15).contains(&v) => {{ self.balance = v; true }}
                "fader" if (-15..=15).contains(&v) => {{ self.fader = v; true }}
                _ => false,
            }}
        }}
    }}

    pub struct Panel {{
        pub factory_home: bool,
        pub settings: Settings,
        pub native_stage: u8,
        pub native_slope_known: bool,
    }}

    pub struct Touch;
    impl Touch {{
        pub fn preview(&self) -> Option<()> {{ None }}
    }}

    pub struct Home {{
        pub panel: Panel,
        pub touch: Touch,
        pub pressed: Option<u32>,
        pub focus: u32,
        pub revision: u32,
        pub sound_revision: u32,
        pub sound_intent: SoundIntent,
        pub sound_captured_rev: u32,
        pub stage_intent: u8,
        pub stage_captured_rev: u32,
        pub dsp_base_eq: [Option<[i8; 13]>; 2],
    }}
    impl Home {{
        pub fn start(_: &[u8], _: u32, _: Option<bool>) -> Reply<Self> {{
            Ok(Self {{
                panel: Panel {{
                    factory_home: false,
                    settings: Settings {{ mixer: Mixer::new(), lp_order: 1, balance: 0, fader: 0 }},
                    native_stage: 0,
                    native_slope_known: false,
                }},
                touch: Touch,
                pressed: None,
                focus: 0,
                revision: 7,
                sound_revision: 11,
                sound_intent: SoundIntent::default(),
                sound_captured_rev: 0,
                stage_intent: 0,
                stage_captured_rev: 0,
                dsp_base_eq: [None; 2],
            }})
        }}
        pub fn acquire(&mut self) -> Reply<i32> {{
            self.focus = token();
            Ok(FRAME)
        }}
        pub fn paint(&mut self) -> i32 {{
            if self.focus == 0 {{ 0 }} else {{ FRAME }}
        }}
        pub fn input(&mut self, focus: u32, ev: Input, ms: u32) -> Reply<i32> {{
            assert_eq!(focus, self.focus);
            let Input::Down(_, _) = ev;
            self.pressed = Some(ms);
            Ok(0)
        }}
        pub fn apply(&mut self, act: Act, _: i32, _: i32) -> i32 {{
            let before = self.panel.settings.clone();
            let intent = match act {{
                Act::Preset(i) => {{
                    self.panel.settings.mixer.select_slot(i);
                    SoundIntent {{ eq_mask: 0, flags: INTENT_SLOT_SWITCH }}
                }}
                Act::Flat => {{
                    self.panel.settings.mixer.flatten();
                    SoundIntent {{ eq_mask: 0x1fff, flags: INTENT_EQ_BULK }}
                }}
                Act::Adjust(Knob::Equalize(a, b), d) => {{
                    self.panel.settings.mixer.change(a, b, d);
                    let mut mask = 0u16;
                    for i in a..=b.min(12) {{ mask |= 1u16 << i; }}
                    SoundIntent {{ eq_mask: mask, flags: INTENT_EQ_PARTIAL }}
                }}
                Act::Adjust(Knob::Cutoff, d) => {{
                    let c = i32::from(self.panel.settings.mixer.cutoff()) + d;
                    self.panel.settings.mixer.set_cutoff(c);
                    let cur = self.panel.settings.mixer.tuning();
                    let slot = self.panel.settings.mixer.slot();
                    self.panel.settings.mixer.select_slot(slot ^ 1);
                    let mut t = self.panel.settings.mixer.tuning();
                    t.cutoff = cur.cutoff;
                    self.panel.settings.mixer.apply(t);
                    self.panel.settings.mixer.clear_undo();
                    self.panel.settings.mixer.select_slot(slot);
                    SoundIntent {{ eq_mask: 0, flags: INTENT_SUB_CUTOFF }}
                }}
                Act::Menu(Command::Choose("lp_order", v)) => {{
                    self.panel.settings.set("lp_order", v);
                    SoundIntent {{ eq_mask: 0, flags: INTENT_SUB_SLOPE }}
                }}
                Act::Menu(Command::Delta("balance", d)) => {{
                    let st = self.panel.native_stage;
                    if (st & (crate::menu::STAGE_UI_READY | crate::menu::STAGE_UI_EDITABLE))
                        == (crate::menu::STAGE_UI_READY | crate::menu::STAGE_UI_EDITABLE)
                        && (st & crate::menu::STAGE_UI_BAL_OOR) == 0
                    {{
                        let v = self.panel.settings.value("balance") + d;
                        self.panel.settings.set("balance", v);
                        self.stage_intent = STAGE_INTENT_BALANCE;
                    }}
                    SoundIntent::default()
                }}
                Act::Menu(Command::Delta("fader", d)) => {{
                    let st = self.panel.native_stage;
                    if (st & (crate::menu::STAGE_UI_READY | crate::menu::STAGE_UI_EDITABLE | crate::menu::STAGE_UI_FADER_AVAIL))
                        == (crate::menu::STAGE_UI_READY | crate::menu::STAGE_UI_EDITABLE | crate::menu::STAGE_UI_FADER_AVAIL)
                        && (st & crate::menu::STAGE_UI_FAD_OOR) == 0
                    {{
                        let v = self.panel.settings.value("fader") + d;
                        self.panel.settings.set("fader", v);
                        self.stage_intent = STAGE_INTENT_FADER;
                    }}
                    SoundIntent::default()
                }}
                Act::Menu(Command::Tap("center")) => {{
                    let st = self.panel.native_stage;
                    if (st & (crate::menu::STAGE_UI_READY | crate::menu::STAGE_UI_EDITABLE))
                        == (crate::menu::STAGE_UI_READY | crate::menu::STAGE_UI_EDITABLE)
                    {{
                        self.panel.settings.set("balance", 0);
                        self.panel.native_stage = (st & !crate::menu::STAGE_UI_BAL_OOR) | crate::menu::STAGE_UI_HAS_BALANCE;
                        if (st & crate::menu::STAGE_UI_FADER_AVAIL) != 0 {{
                            self.panel.settings.set("fader", 0);
                            self.panel.native_stage = (self.panel.native_stage & !crate::menu::STAGE_UI_FAD_OOR) | crate::menu::STAGE_UI_HAS_FADER;
                        }}
                        self.stage_intent = STAGE_INTENT_CENTER;
                        self.revision = token();
                        self.sound_revision = token();
                    }}
                    SoundIntent::default()
                }}
                Act::Menu(Command::Confirm("reset_audio")) => {{
                    // Profile actions preserve the receiver's live Stage axes.
                    self.panel.settings.mixer = Mixer::new();
                    self.stage_intent = 0;
                    SoundIntent {{ eq_mask: 0x1fff, flags: INTENT_EQ_BULK }}
                }}
                _ => SoundIntent::default(),
            }};
            if self.panel.settings != before || matches!(act, Act::Flat | Act::Menu(Command::Choose("lp_order", _))) {{
                self.revision = token();
                self.sound_revision = token();
                self.sound_intent = intent;
            }}
            self.paint()
        }}
    }}

    pub mod abi {{
        use super::{{token, Home, Reply, SoundIntent, BUSY, INVALID, STALE, STATE}};
        use crate::Mutex;

        pub struct SpinLike(Mutex<Option<Box<Home>>>);
        impl SpinLike {{
            pub const fn new() -> Self {{ Self(Mutex::new(None)) }}
            pub fn try_lock(&self) -> Option<std::sync::MutexGuard<'_, Option<Box<Home>>>> {{
                self.0.try_lock().ok()
            }}
            pub fn lock(&self) -> std::sync::MutexGuard<'_, Option<Box<Home>>> {{
                self.0.lock().unwrap()
            }}
        }}
        pub static APP: SpinLike = SpinLike::new();
        pub static TEST_APP_LOCK: Mutex<()> = Mutex::new(());

        pub fn with(f: impl FnOnce(&mut Home) -> Reply<i32>) -> i32 {{
            let Some(mut guard) = APP.try_lock() else {{ return BUSY; }};
            let Some(home) = guard.as_deref_mut() else {{ return STATE; }};
            f(home).unwrap_or_else(|e| e)
        }}

        #[path = {:?}]
        pub mod native_sound;
    }}
}}
"#,
        rs_abs.display()
    );
    fs::write(&driver, code).unwrap();

    let build = Command::new("rustc")
        .args(["--edition=2021", "--test", "-D", "warnings"])
        .arg(&driver)
        .arg("-o")
        .arg(&bin)
        .status()
        .expect("compile native_sound.rs unit tests");
    assert!(build.success(), "native_sound.rs unit test compile failed");

    let run = Command::new(&bin)
        .args(["--test-threads=1"])
        .status()
        .expect("run native_sound.rs unit tests");
    assert!(run.success(), "native_sound.rs unit tests failed");
}

fn verify_sound_header_arm_and_host(work_dir: &Path) {
    let header_abs = fs::canonicalize("panel/port/avh811/sound.h").expect("sound.h missing");

    // 1. Check the freestanding ARMv7A object's exact undefined symbol set and section sizes.
    let arm_c = work_dir.join("arm_check.c");
    let arm_o = work_dir.join("arm_check.o");
    fs::write(
        &arm_c,
        format!(
            "#include \"{}\"\n\
             #if !defined(AVH_SOUND_SEED_API) || AVH_SOUND_SEED_API != 1\n\
             #error \"AVH_SOUND_SEED_API must be 1\"\n\
             #endif\n\
             #if !defined(AVH_SOUND_STAGE_API) || AVH_SOUND_STAGE_API != 1\n\
             #error \"AVH_SOUND_STAGE_API must be 1\"\n\
             #endif\n\
             #if !defined(AVH_SOUND_TONE_API) || AVH_SOUND_TONE_API != 1\n\
             #error \"AVH_SOUND_TONE_API must be 1\"\n\
             #endif\n\
             void c_req(void) {{ avh_sound_request_seed(); }}\n\
             int c_read(struct avh_sound_seed *o) {{ return avh_sound_read_stock(o); }}\n\
             int32_t c_seed(const struct avh_sound_seed *s) {{ return avh_sound_seed(s); }}\n\
             int c_cap(uint32_t r, uint32_t sr) {{ return avh_sound_capture(r, sr); }}\n\
             int c_sync(uint32_t ms) {{ return avh_sound_sync(ms); }}\n\
             void c_cancel(void) {{ avh_sound_cancel(); }}\n\
             int c_pend(void) {{ return avh_sound_pending(); }}\n",
            header_abs.display()
        ),
    )
    .unwrap();
    let status = Command::new("clang")
        .args([
            "--target=armv7a-none-eabi",
            "-std=c11",
            "-marm",
            "-mfloat-abi=soft",
            "-mno-unaligned-access",
            "-ffreestanding",
            "-fno-builtin",
            "-Werror",
            "-Wall",
            "-Wextra",
            "-O2",
            "-c",
        ])
        .arg(&arm_c)
        .arg("-o")
        .arg(&arm_o)
        .status()
        .expect("clang armv7a compile");
    assert!(status.success(), "sound.h ARMv7A compile failed");

    let readelf = Command::new("llvm-readelf")
        .args(["-A"])
        .arg(&arm_o)
        .output()
        .expect("llvm-readelf -A");
    assert!(readelf.status.success(), "llvm-readelf -A failed");
    let attrs = String::from_utf8(readelf.stdout).unwrap();
    let mut lines = attrs.lines();
    let mut strict_align = false;
    while let Some(line) = lines.next() {
        if line.contains("TagName: CPU_unaligned_access") {
            assert!(
                lines
                    .next()
                    .is_some_and(|next| next.contains("Description: Not Permitted")),
                "expected strict alignment (CPU_unaligned_access: Not Permitted)"
            );
            strict_align = true;
        }
    }
    assert!(
        strict_align,
        "missing CPU_unaligned_access attribute in ARMv7A sound.h object"
    );

    let nm = Command::new("llvm-nm")
        .args(["--undefined-only"])
        .arg(&arm_o)
        .output()
        .expect("llvm-nm");
    assert!(nm.status.success());
    let mut syms: Vec<String> = String::from_utf8(nm.stdout)
        .unwrap()
        .lines()
        .filter_map(|l| l.split_whitespace().last().map(str::to_owned))
        .collect();
    syms.sort();
    let mut expected = vec![
        "material_native_seed",
        "material_native_sound",
        "material_native_stage",
        "material_native_stage_seed",
        "material_native_tone",
        "material_native_tone_seed",
        "material_status",
        "stock_bass_boost",
        "stock_loudness_level",
        "stock_auto_level",
        "stock_retriever",
        "stock_audio_can_eq",
        "stock_audio_can_stage",
        "stock_audio_cmd",
        "stock_audio_level_blocked",
        "stock_audio_value",
        "stock_balance",
        "stock_eq_band_0",
        "stock_eq_band_1",
        "stock_eq_band_10",
        "stock_eq_band_11",
        "stock_eq_band_12",
        "stock_eq_band_2",
        "stock_eq_band_3",
        "stock_eq_band_4",
        "stock_eq_band_5",
        "stock_eq_band_6",
        "stock_eq_band_7",
        "stock_eq_band_8",
        "stock_eq_band_9",
        "stock_eq_preset",
        "stock_fader",
        "stock_rear_out",
        "stock_speaker_mode",
        "stock_stage_ready",
        "stock_sub_cutoff",
        "stock_sub_enabled",
        "stock_sub_level",
        "stock_sub_phase",
        "stock_sub_slope",
    ];
    expected.sort();
    assert_eq!(syms, expected, "unexpected undefined symbols in sound.h");

    let sz = Command::new("llvm-size").arg(&arm_o).output().expect("llvm-size");
    assert!(sz.status.success());
    let sz_line = String::from_utf8(sz.stdout)
        .unwrap()
        .lines()
        .nth(1)
        .unwrap()
        .to_owned();
    let nums: Vec<usize> = sz_line
        .split_whitespace()
        .take(3)
        .map(|s| s.parse().unwrap())
        .collect();
    let (text, data, bss) = (nums[0], nums[1], nums[2]);
    assert!(text > 0 && text < 10240, "unexpected sound.h text size {text}");
    assert_eq!(data, 0, "unexpected non-zero .data in sound.h");
    assert!(bss > 0 && bss <= 128, "unexpected sound.h bss size {bss}");
    println!("ARMv7A freestanding sound.h verified: text={text} B, data={data} B, bss={bss} B, 40 exact symbols (33 stock + 7 Material).");

    // 2. Comprehensive host C behavioral tests for readback, seed, merge, and safety guards.
    let host_c = work_dir.join("host_sound_test.c");
    let host_bin = work_dir.join("host_sound_test");
    let harness = r#"
#include <assert.h>
#include <stdio.h>
#include <string.h>

static int mock_queue_ready = 1;
#define AVH_SOUND_QUEUE_READY() (mock_queue_ready)
#include "SOUND_HEADER_PATH"

struct log_entry {
    int is_value;
    uint8_t id;
    uint8_t len;
    uint8_t data[16];
    uint8_t flag;
};
static struct log_entry logs[128];
static unsigned log_count = 0;

/* Mock stock state (separate Custom1 & Custom2 backing stores just like real DSP). */
static uint32_t m_can_eq = 1;
static uint32_t m_level_blocked = 0;
static unsigned m_level_checks, m_block_on_check;
static uint32_t m_mode = 1;
static uint32_t m_preset = 11;
static uint32_t m_sub_en = 1;
static int32_t m_sub_db = 0;
static uint32_t m_sub_cutoff = 6; /* 80 Hz */
static uint32_t m_sub_slope = 5;  /* -24 dB/oct */
static uint32_t m_sub_phase = 1;  /* Normal */
static uint32_t m_rear_out = 1;   /* 1=Full 2=Sub */
static uint32_t m_stage_ready = 1;
static uint32_t m_can_stage = 1;
static int32_t m_stock_bal = 0;
static int32_t m_stock_fad = 0;
static int32_t m_c1[13];
static int32_t m_c2[13];
static int32_t m_factory[13];
static int m_auto_apply = 1;
static uint32_t m_cmd_ret = 1;
static uint32_t m_val_ret = 1;

/* Mid-read tear injection counters. */
static int m_tear_band_calls = 0;
static int m_tear_sub_calls = 0;
static int m_tear_stage_calls = 0;

/* Mock Rust side state (mirrors Controls + Settings + Panel::native_stage). */
static int32_t m_snap_ret = 0;
static int32_t m_seed_ret_override = 0;
static uint32_t m_rev = 1;
static uint32_t m_srev = 1;
static struct avh_sound_snap m_slots[2];
static uint8_t m_active_slot = 0;
static uint8_t m_lp_order = 1;
static uint16_t m_intent = 0;
static uint16_t m_eq_mask = 0;
static int8_t m_rust_bal = 0;
static int8_t m_rust_fad = 0;
static uint8_t m_stage_intent = 0;
static uint8_t m_rust_stage_ui = 0;
static struct avh_tone m_tone;
static uint32_t m_boost, m_loud, m_alc, m_retriever;
static int m_tear_tone, m_tear_mode, m_tone_error;
static unsigned m_tone_seeds, m_stage_seeds;

static struct avh_sound_snap current_rust_snap(void) {
    struct avh_sound_snap s = m_slots[m_active_slot];
    s.slot = m_active_slot;
    s.lp_order = m_lp_order;
    s._pad = 0;
    s.eq_mask = m_eq_mask;
    s.intent = m_intent;
    return s;
}

int32_t material_status(struct material_info *dst, size_t bytes) {
    assert(bytes == sizeof(struct material_info));
    memset(dst, 0, bytes);
    dst->revision = m_rev;
    dst->sound_revision = m_srev;
    return 0;
}

int32_t material_native_sound(uint32_t rev, uint32_t srev, struct avh_sound_snap *dst,
                              size_t bytes) {
    assert(bytes == sizeof(struct avh_sound_snap));
    assert(dst != NULL);
    (void)rev;
    (void)srev;
    if (m_snap_ret != 0)
        return m_snap_ret;
    *dst = current_rust_snap();
    return 0;
}

int32_t material_native_seed(const struct avh_sound_seed *src, size_t bytes) {
    assert(bytes == sizeof(struct avh_sound_seed));
    assert(src != NULL);
    if (m_seed_ret_override != 0)
        return m_seed_ret_override;
    int changed = 0;
    if (src->flags & AVH_SEED_HAS_EQ) {
        assert(src->eq_slot < 2);
        for (unsigned i = 0; i < 13u; ++i) {
            if (m_slots[src->eq_slot].gains[i] != src->gains[i]) {
                m_slots[src->eq_slot].gains[i] = src->gains[i];
                changed = 1;
            }
        }
        if ((src->flags & AVH_SEED_SELECT_SLOT) && m_active_slot != src->eq_slot) {
            m_active_slot = src->eq_slot;
            changed = 1;
        }
    }
    if (!(src->flags & AVH_SEED_EQ_ONLY)) {
        for (unsigned s = 0; s < 2u; ++s) {
            if ((src->flags & AVH_SEED_HAS_SUB_EN) && m_slots[s].sub_enabled != src->sub_enabled) {
                m_slots[s].sub_enabled = src->sub_enabled;
                changed = 1;
            }
            if ((src->flags & AVH_SEED_HAS_CUTOFF) && m_slots[s].cutoff != src->cutoff) {
                m_slots[s].cutoff = src->cutoff;
                changed = 1;
            }
            if ((src->flags & AVH_SEED_HAS_PHASE) && m_slots[s].reversed != src->reversed) {
                m_slots[s].reversed = src->reversed;
                changed = 1;
            }
            if ((src->flags & AVH_SEED_HAS_LEVEL) && m_slots[s].sub_db != src->sub_db) {
                m_slots[s].sub_db = src->sub_db;
                changed = 1;
            }
        }
        if ((src->flags & AVH_SEED_HAS_SLOPE) && m_lp_order != src->lp_order) {
            m_lp_order = src->lp_order;
            changed = 1;
        }
    }
    if (changed) {
        ++m_rev;
        ++m_srev;
        m_intent = 0;
        m_eq_mask = 0;
        return MATERIAL_FRAME;
    }
    return 0;
}

int32_t material_native_stage(uint32_t rev, uint32_t srev, struct avh_stage_snap *dst,
                              size_t bytes) {
    assert(bytes == sizeof(struct avh_stage_snap));
    assert(dst != NULL);
    (void)rev;
    (void)srev;
    if (m_snap_ret != 0)
        return m_snap_ret;
    dst->balance = m_rust_bal;
    dst->fader = m_rust_fad;
    dst->intent = m_stage_intent;
    dst->_pad = 0;
    return 0;
}

int32_t material_native_stage_seed(const struct avh_stage_seed *src, size_t bytes) {
    ++m_stage_seeds;
    assert(bytes == sizeof(struct avh_stage_seed));
    assert(src != NULL);
    assert(src->_pad == 0 && (src->flags & AVH_STAGE_SEED_READY) != 0);
    if (m_seed_ret_override != 0)
        return m_seed_ret_override;
    int changed = (m_rust_stage_ui != src->flags);
    int settings_changed = 0;
    if ((src->flags & AVH_STAGE_SEED_HAS_BALANCE) && m_rust_bal != src->balance) {
        m_rust_bal = src->balance;
        settings_changed = 1;
    }
    if ((src->flags & AVH_STAGE_SEED_HAS_FADER) && m_rust_fad != src->fader) {
        m_rust_fad = src->fader;
        settings_changed = 1;
    }
    m_rust_stage_ui = src->flags;
    if (settings_changed) {
        ++m_rev;
        ++m_srev;
        changed = 1;
    }
    m_stage_intent = 0;
    return changed ? MATERIAL_FRAME : 0;
}

int32_t material_native_tone(uint32_t rev, uint32_t srev, struct avh_tone *dst, size_t n) {
    assert(n == 8 && dst && rev == m_rev && srev == m_srev);
    if (m_tone_error)
        return MATERIAL_STALE;
    *dst = m_tone;
    return 0;
}

int32_t material_native_tone_seed(const struct avh_tone *src, size_t n) {
    assert(n == 8 && src && !src->intent && !src->reserved);
    assert(src->valid <= 15 && !(src->editable & ~src->valid));
    const uint8_t max[] = {6, 3, 2, 2};
    for (unsigned i = 0; i < 4; ++i)
        assert(((const unsigned char *)src)[i] <= ((src->valid & (1u<<i)) ? max[i] : 0));
    ++m_tone_seeds;
    if (m_tone_error)
        return MATERIAL_BUSY;
    m_tone.intent = 0;
    if (!memcmp(src, &m_tone, n))
        return 0;
    m_tone = *src;
    ++m_rev;
    ++m_srev;
    return MATERIAL_FRAME;
}

uint32_t stock_bass_boost(void) { return m_boost; }
uint32_t stock_loudness_level(void) { return m_loud; }
uint32_t stock_auto_level(void) { return m_alc; }
uint32_t stock_retriever(void) {
    return (m_tear_tone && !--m_tear_tone) ? m_retriever ^ 1u : m_retriever;
}

int32_t stock_balance(void) {
    if (m_tear_stage_calls > 0) {
        --m_tear_stage_calls;
        return m_tear_stage_calls == 0 ? (m_stock_bal == 0 ? 1 : 0) : m_stock_bal;
    }
    return m_stock_bal;
}
int32_t stock_fader(void) { return m_stock_fad; }
uint32_t stock_rear_out(void) { return m_rear_out; }
uint32_t stock_stage_ready(void) { return m_stage_ready; }
int32_t stock_audio_can_stage(uint32_t *allowed) {
    assert(allowed != NULL);
    *allowed = m_can_stage;
    return 0;
}

uint32_t stock_audio_can_eq(void) { return m_can_eq; }
uint32_t stock_audio_level_blocked(void) {
    return ++m_level_checks == m_block_on_check ? 1u : m_level_blocked;
}
uint32_t stock_speaker_mode(void) {
    return (m_tear_mode && !--m_tear_mode) ? 3u - m_mode : m_mode;
}
uint32_t stock_eq_preset(void) { return m_preset; }
uint32_t stock_sub_enabled(void) { return m_sub_en; }
int32_t stock_sub_level(void) { return m_sub_db; }
uint32_t stock_sub_cutoff(void) {
    if (m_tear_sub_calls > 0) {
        --m_tear_sub_calls;
        return m_tear_sub_calls == 0 ? (m_sub_cutoff == 1 ? 2 : 1) : m_sub_cutoff;
    }
    return m_sub_cutoff;
}
uint32_t stock_sub_slope(void) { return m_sub_slope; }
uint32_t stock_sub_phase(void) { return m_sub_phase; }

static int32_t read_band(unsigned idx) {
    int32_t v = (m_preset == 11) ? m_c1[idx] : (m_preset == 12 ? m_c2[idx] : m_factory[idx]);
    if (idx == 6 && m_tear_band_calls > 0) {
        --m_tear_band_calls;
        if (m_tear_band_calls == 0)
            return v == 0 ? 2 : 0;
    }
    return v;
}
int32_t stock_eq_band_0(void) { return read_band(0); }
int32_t stock_eq_band_1(void) { return read_band(1); }
int32_t stock_eq_band_2(void) { return read_band(2); }
int32_t stock_eq_band_3(void) { return read_band(3); }
int32_t stock_eq_band_4(void) { return read_band(4); }
int32_t stock_eq_band_5(void) { return read_band(5); }
int32_t stock_eq_band_6(void) { return read_band(6); }
int32_t stock_eq_band_7(void) { return read_band(7); }
int32_t stock_eq_band_8(void) { return read_band(8); }
int32_t stock_eq_band_9(void) { return read_band(9); }
int32_t stock_eq_band_10(void) { return read_band(10); }
int32_t stock_eq_band_11(void) { return read_band(11); }
int32_t stock_eq_band_12(void) { return read_band(12); }

uint32_t stock_audio_cmd(uint8_t cmd_id, uint8_t flag) {
    /* Strict safety invariant: NEVER emit volume, mute, attenuation, or default IDs. */
    assert(cmd_id == 31 || cmd_id == 32 || cmd_id == 46 || cmd_id == 47 ||
           (cmd_id >= 17 && cmd_id <= 20) || (cmd_id >= 69 && cmd_id <= 71) ||
           (cmd_id >= 58 && cmd_id <= 60));
    assert(flag == 0);
    assert(log_count < 128);
    logs[log_count].is_value = 0;
    logs[log_count].id = cmd_id;
    logs[log_count].len = 0;
    logs[log_count].flag = flag;
    ++log_count;
    if (m_cmd_ret == 1 && m_auto_apply) {
        if (cmd_id == 31) m_sub_en = 2;
        if (cmd_id == 32) m_sub_en = 1;
        if (cmd_id == 46) m_preset = 11;
        if (cmd_id == 47) m_preset = 12;
        if (cmd_id == 17) m_stage_ready = 1;
        if (cmd_id >= 18 && cmd_id <= 20) { m_stage_ready = 2; m_loud = cmd_id - 17; }
        if (cmd_id >= 69 && cmd_id <= 71) m_alc = cmd_id - 68;
        if (cmd_id >= 58 && cmd_id <= 60) m_retriever = 61 - cmd_id;
    }
    return m_cmd_ret;
}

uint32_t stock_audio_value(uint8_t sub_id, uint8_t len, const uint8_t *payload, uint8_t flag) {
    assert(sub_id <= 3 || (sub_id == 7 && len == 1 && payload[0] <= 6));
    assert(flag == 0);
    assert(len <= 16);
    assert(log_count < 128);
    logs[log_count].is_value = 1;
    logs[log_count].id = sub_id;
    logs[log_count].len = len;
    memcpy(logs[log_count].data, payload, len);
    logs[log_count].flag = flag;
    ++log_count;
    if (m_val_ret == 1 && m_auto_apply) {
        if (sub_id == 7) m_boost = payload[0];
        if (sub_id == 0 && len == 2) {
            m_stock_fad = (int8_t)payload[0];
            m_stock_bal = (int8_t)payload[1];
        } else if (sub_id == 1 && len == 14) {
            int32_t *dst = (m_preset == 12) ? m_c2 : m_c1;
            for (unsigned i = 0; i < 13u; ++i)
                dst[i] = (int8_t)payload[i];
        } else if (sub_id == 2 && len == 3 && payload[1] == 0) {
            m_sub_cutoff = (uint32_t)(payload[2] & 0x1fu) + 1u;
            m_sub_slope = (uint32_t)((payload[2] >> 5) & 0x07u) + 1u;
        } else if (sub_id == 2 && len == 3 && payload[1] == 3) {
            m_sub_phase = payload[2] ? 2u : 1u;
        } else if (sub_id == 3 && len == 3 && payload[0] == 1) {
            if (payload[2] == 9 && m_sub_db < 10) ++m_sub_db;
            if (payload[2] == 8 && m_sub_db > -24) --m_sub_db;
        }
    }
    return m_val_ret;
}

static void reset_all(void) {
    memset(&avh_sound_state, 0, sizeof avh_sound_state);
    memset(m_slots, 0, sizeof m_slots);
    m_slots[0].cutoff = 5;
    m_slots[1].cutoff = 5;
    m_active_slot = 0;
    m_lp_order = 1;
    m_intent = 0;
    m_eq_mask = 0;
    m_rev = 1;
    m_srev = 1;
    log_count = 0;
    mock_queue_ready = 1;
    m_can_eq = 1;
    m_level_blocked = 0;
    m_level_checks = m_block_on_check = 0;
    m_mode = 1;
    m_preset = 11;
    m_sub_en = 1;
    m_sub_db = 0;
    m_sub_cutoff = 6;
    m_sub_slope = 5;
    m_sub_phase = 1;
    m_rear_out = 1;
    m_stage_ready = 1;
    m_can_stage = 1;
    m_stock_bal = 0;
    m_stock_fad = 0;
    m_rust_bal = 0;
    m_rust_fad = 0;
    m_stage_intent = 0;
    m_rust_stage_ui = 0;
    memset(m_c1, 0, sizeof m_c1);
    memset(m_c2, 0, sizeof m_c2);
    memset(m_factory, 0, sizeof m_factory);
    m_auto_apply = 1;
    m_cmd_ret = 1;
    m_val_ret = 1;
    m_snap_ret = 0;
    m_seed_ret_override = 0;
    m_tear_band_calls = 0;
    m_tear_sub_calls = 0;
    m_tear_stage_calls = 0;
    m_tear_tone = m_tear_mode = m_tone_error = 0;
    m_boost = 4; m_loud = 3; m_alc = 2; m_retriever = 3;
    m_tone = (struct avh_tone){0};
    m_tone_seeds = m_stage_seeds = 0;
}

static void bump_sub_both(uint8_t en, uint8_t cut, uint8_t rev, int8_t db) {
    for (unsigned s = 0; s < 2u; ++s) {
        m_slots[s].sub_enabled = en;
        m_slots[s].cutoff = cut;
        m_slots[s].reversed = rev;
        m_slots[s].sub_db = db;
    }
}

static int refresh_sound(void) {
    struct avh_sound_seed seed;
    if (!avh_sound_read_stock(&seed))
        return 0;
    assert(!avh_sound_pending());
    int32_t rc = avh_sound_seed(&seed);
    assert(rc == 0 || rc == MATERIAL_FRAME);
    assert(avh_sound_capture(m_rev, m_srev) == 0 && !avh_sound_pending());
    return 1;
}

static void open_sound(void) {
    assert(avh_sound_capture(m_rev, m_srev) == 0);
    avh_sound_request_seed();
    assert(refresh_sound() && !refresh_sound());
    assert(avh_sound_sync(0) == 0 && log_count == 0);
}

static int capture_tone(uint8_t intent) {
    m_tone.intent = intent;
    ++m_rev;
    ++m_srev;
    return avh_sound_capture(m_rev, m_srev);
}

/* Regression for the task-31 call interruption after Center. A rejected
 * edit must disappear immediately, and the first post-call tick unlocks
 * Stage without resending the rejected +1 or painting on every tick. */
static void stage_recovery(void) {
    reset_all();
    m_stock_fad = 20;
    m_stock_bal = -3;
    open_sound();
    m_rust_bal = m_rust_fad = 0;
    m_stage_intent = AVH_STAGE_INTENT_CENTER;
    ++m_rev; ++m_srev;
    assert(avh_sound_capture(m_rev, m_srev) == 1);
    assert(avh_sound_sync(11660) == 1 && log_count == 1);
    assert(m_stock_bal == 0 && m_stock_fad == 0);
    m_can_stage = 0;
    m_rust_bal = 1;
    m_stage_intent = AVH_STAGE_INTENT_BALANCE;
    ++m_rev; ++m_srev;
    assert(avh_sound_capture(m_rev, m_srev) == 1);
    assert(!avh_sound_sync(11860) && !avh_sound_pending());
    assert(refresh_sound() && m_rust_bal == 0 && m_rust_fad == 0);
    assert(!(m_rust_stage_ui & AVH_STAGE_SEED_EDITABLE) && !m_tone.editable);
    for (unsigned i = 0; i < 50; ++i) assert(!refresh_sound());
    assert(m_stage_seeds == 2 && m_tone_seeds == 2);
    m_can_stage = 1;
    assert(refresh_sound() && !refresh_sound());
    assert(m_stage_seeds == 3 && m_tone_seeds == 3);
    assert((m_rust_stage_ui & AVH_STAGE_SEED_EDITABLE) &&
           (m_rust_stage_ui & AVH_STAGE_SEED_HAS_FADER) && m_tone.editable == 15);
    assert(!avh_sound_sync(12100) && log_count == 1);
    m_stock_bal = -20;
    m_rust_fad = 10;
    m_stage_intent = AVH_STAGE_INTENT_FADER;
    ++m_rev; ++m_srev;
    assert(avh_sound_capture(m_rev, m_srev) == 1);
    assert(avh_sound_sync(12360) == 1 && log_count == 2);
    assert(logs[1].is_value && logs[1].id == 0 && logs[1].len == 2);
    assert(logs[1].data[0] == 0xf6 && logs[1].data[1] == 0xec);
}

static void tone_tests(void) {
    /* Both speaker modes, every choice, one absolute, exact command per
     * edit, no hidden changes to orthogonal tone fields or stage/slot. */
    static const uint8_t ids[4][7] = {
        {7,7,7,7,7,7,7}, {17,18,19,20}, {69,70,71}, {60,59,58}
    };
    for (unsigned mode = 1; mode <= 2; ++mode) {
        for (unsigned i = 0; i < 4; ++i) {
            for (unsigned v = 0; v < 7 && ids[i][v]; ++v) {
                reset_all();
                m_mode = mode;
                m_boost = v ? 0 : 6;
                m_stage_ready = v ? 1 : 2;
                m_alc = m_retriever = v ? 1 : 3;
                open_sound();
                assert(m_tone.valid == 15 && m_tone.editable == 15 && !m_tone.intent);
                struct avh_tone expected = m_tone;
                ((unsigned char *)&expected)[i] = (uint8_t)v;
                m_tone = expected;
                assert(capture_tone(1u << i) == 1);
                assert(avh_sound_capture(m_rev, m_srev) == 0);
                assert(avh_sound_sync(100) && log_count == 1);
                assert(logs[0].is_value == (i == 0) && logs[0].id == ids[i][v]);
                if (!i) assert(logs[0].len == 1 && logs[0].data[0] == v);
                assert(avh_sound_pending() && !refresh_sound());
                assert(!avh_sound_sync(180) && !avh_sound_pending());
                assert(!refresh_sound() && m_tone_seeds == 1);
                expected.intent = (uint8_t)(1u << i); /* No redundant seed to clear this revision. */
                assert(!memcmp(&expected, &m_tone, sizeof expected));
                assert(m_stock_bal == 0 && m_stock_fad == 0 && m_preset == 11 && m_sub_en == 1);
                assert(capture_tone(1u << i) == 1);
                assert(!avh_sound_sync(260) && !avh_sound_pending() && log_count == 1);
            }
        }
    }

    /* Stock Off with remembered High, invalid enum sentinels, no wrapping,
     * independent validity bits and editable gate changes at idle. */
    reset_all();
    open_sound();
    assert(m_tone.boost == 4 && m_tone.loudness == 0 &&
           m_tone.leveler == 1 && m_tone.retriever == 2);
    m_stage_ready = 2; m_loud = 0; m_boost = 7; m_retriever = 0; m_alc = 0x101;
    assert(refresh_sound() && !memcmp(&m_tone, &(struct avh_tone){0}, 8));
    m_boost = 0; m_loud = 4; m_retriever = 4; m_alc = 3;
    assert(refresh_sound() && m_tone.valid == 5 && m_tone.editable == 5 && m_tone.leveler == 2);
    m_stage_ready = 0;
    assert(refresh_sound() && !m_tone.valid && !refresh_sound());
    m_stage_ready = 1; m_can_stage = 0; m_retriever = 1;
    assert(refresh_sound() && m_tone.valid == 15 && !m_tone.editable);
    m_can_stage = 1; m_tear_tone = 2;
    assert(!refresh_sound());
    m_tear_mode = 2;
    assert(!refresh_sound());
    assert(refresh_sound() && m_tone.editable == 15 && !refresh_sound() && !log_count);

    /* No intent, invalid masks, invalid placeholders, malformed snapshots
     * and input without a live, editable seed cannot send anything. */
    const struct avh_tone bad[] = {
        {6,3,2,2,15,15,0,0}, {7,0,0,0,15,15,1,0}, {0,4,0,0,15,15,2,0},
        {0,0,3,0,15,15,4,0}, {0,0,0,3,15,15,8,0}, {0,0,0,0,15,15,8,1},
        {0,0,0,0,16,16,16,0}, {0,0,0,0,7,15,1,0}, {0,0,0,0,15,7,8,0},
        {6,0,0,0,14,14,2,0}
    };
    for (unsigned i = 0; i < sizeof bad / sizeof bad[0]; ++i) {
        reset_all(); open_sound();
        m_tone = bad[i];
        assert(!capture_tone(m_tone.intent) && !avh_sound_pending());
        assert(!avh_sound_sync(100) && !log_count);
    }
    reset_all();
    assert(!avh_sound_capture(m_rev, m_srev));
    m_tone = (struct avh_tone){6,3,2,2,15,15,0,0};
    assert(!capture_tone(1) && !avh_sound_pending() && !log_count);
    reset_all(); open_sound();
    m_tone_error = 1;
    assert(!capture_tone(1) && !avh_sound_pending() && !log_count);
    struct avh_sound_seed seed;
    assert(avh_sound_read_stock(&seed) && avh_sound_seed(&seed) == MATERIAL_BUSY);
    assert(!avh_sound_pending() && !log_count);
    m_tone_error = 0;
    assert(refresh_sound() && !refresh_sound());
    m_tone.boost = 6; m_tone.loudness = 2;
    assert(!capture_tone(0) && refresh_sound());
    assert(m_tone.boost == 4 && !m_tone.loudness && !log_count);

    /* A lock at OPEN, invalidation, and re-opening with the same live
     * values must each work independently of EQ/sub readback. */
    reset_all();
    m_preset = m_sub_en = 0;
    m_can_stage = 0;
    open_sound();
    assert(!m_tone.editable && m_tone.valid == 15);
    m_tone.editable = 15;
    assert(!capture_tone(1) && !avh_sound_pending());
    m_can_stage = 1;
    assert(refresh_sound() && m_tone.editable == 15);
    avh_sound_cancel();
    m_tone = (struct avh_tone){0};
    avh_sound_request_seed();
    assert(refresh_sound() && m_tone.boost == 4 && !log_count);

    /* Stale, torn, denied, missing and externally modified live data,
     * busy ring deadline, profile update and teardown all discard work. */
    for (unsigned k = 0; k < 11; ++k) {
        reset_all(); open_sound();
        m_tone.boost = 6;
        assert(capture_tone(1) && avh_sound_pending());
        switch (k) {
        case 0: m_tear_mode = 2; break;
        case 1: m_tear_tone = 2; break;
        case 2: m_mode = 2; break;
        case 3: m_stage_ready = 0; break;
        case 4: m_boost = 7; break;
        case 5: m_boost = 3; break;
        case 6: m_can_stage = 0; mock_queue_ready = 0; break;
        case 7: avh_sound_cancel(); break;
        case 8: m_tone.boost = 0; assert(!capture_tone(0)); break;
        case 9: mock_queue_ready = 0; assert(!avh_sound_sync(100)); break;
        case 10: m_mode = 0x101; break;
        }
        assert(!avh_sound_sync(4100) && !log_count && !avh_sound_pending());
        assert(refresh_sound() && !refresh_sound());
        if (k == 6) assert(m_tone.valid == 15 && !m_tone.editable && m_tone.boost == 4);
        m_can_stage = mock_queue_ready = m_mode = m_stage_ready = 1; m_boost = 4;
        (void)refresh_sound();
        assert(!avh_sound_sync(5000) && !log_count && m_tone.editable == 15 && m_tone.boost == 4);
    }

    /* Fresh feedback gates newer edits. Acknowledge only the sent value,
     * preserve coalesced targets, and respect the 80 ms gate across wrap. */
    reset_all(); open_sound(); m_auto_apply = 0;
    m_tone.boost = 5; assert(capture_tone(1));
    uint32_t start = UINT32_MAX - 50;
    assert(avh_sound_sync(start) && avh_sound_pending());
    m_tone.boost = 6; assert(capture_tone(1));
    assert(!avh_sound_sync(start + 70) && avh_sound_pending());
    m_boost = 5;
    assert(!avh_sound_sync(start + 79) && log_count == 1);
    assert(avh_sound_sync(start + 80) && log_count == 2 && logs[1].data[0] == 6);
    assert(!avh_sound_sync(start + 180) && avh_sound_pending());
    m_boost = 1;
    assert(!avh_sound_sync(start + 190) && !avh_sound_pending());
    assert(refresh_sound() && m_tone.boost == 1 && log_count == 2);

    reset_all(); open_sound(); m_auto_apply = 0;
    m_tone.retriever = 0; assert(capture_tone(8));
    assert(avh_sound_sync(100));
    assert(!avh_sound_sync(4099) && avh_sound_pending());
    assert(!avh_sound_sync(4100) && !avh_sound_pending());
    assert(refresh_sound() && m_tone.retriever == 2 && log_count == 1);

    /* Coalesced edits keep their original fields. Changing a different
     * value without its intent bit cannot publish that value. */
    reset_all(); open_sound();
    m_tone.boost = 5; m_tone.retriever = 0;
    assert(capture_tone(1));
    m_tone.boost = 6; m_tone.leveler = 0;
    assert(capture_tone(4));
    assert(avh_sound_sync(20) && log_count == 1 && m_boost == 5);
    assert(!avh_sound_sync(99) && avh_sound_pending() && log_count == 1);
    assert(avh_sound_sync(100) && log_count == 2 && logs[1].id == 69);
    assert(!avh_sound_sync(200) && !avh_sound_pending());
    assert(refresh_sound() && m_tone.boost == 5 && m_tone.retriever == 2);
    assert(m_retriever == 3 && log_count == 2);

    for (unsigned k = 0; k < 2; ++k) {
        reset_all(); open_sound();
        m_cmd_ret = m_val_ret = 0;
        m_tone.boost = 6; m_tone.retriever = 1;
        assert(capture_tone(k ? 8 : 1));
        assert(!avh_sound_sync(100) && !avh_sound_pending() && log_count == 1);
        assert(refresh_sound() && m_tone.boost == 4 && m_tone.retriever == 2);
        assert(!avh_sound_sync(200) && log_count == 1);
    }
    puts("Tone host checks passed: all 17 selections in both modes, masks, pacing, feedback, denial, cancellation and recovery.");
}

static void held_boost_feedback(void) {
    reset_all(); m_boost = 3; open_sound(); m_auto_apply = 0;
    m_tone.boost = 4; assert(capture_tone(1));
    assert(avh_sound_sync(100) && logs[0].data[0] == 4);
    /* Second press is down. No idle seed is possible until release. */
    m_boost = 4;
    assert(!avh_sound_sync(140) && !avh_sound_pending());
    m_tone.boost = 5; assert(capture_tone(1));
    assert(!avh_sound_sync(179) && avh_sound_sync(180));
    assert(log_count == 2 && logs[1].id == 7 && logs[1].data[0] == 5);
    m_boost = 5;
    assert(!avh_sound_sync(240) && !avh_sound_pending() && !refresh_sound());
    assert(m_tone_seeds == 1 && m_tone.boost == 5);

    /* An unrelated change still needs a seed, even on an exact Boost ACK. */
    m_tone.boost = 6; assert(capture_tone(1) && avh_sound_sync(300));
    m_boost = 6; m_alc = 3;
    assert(!avh_sound_sync(340) && !avh_sound_pending());
    assert(refresh_sound() && m_tone.leveler == 2 && log_count == 3);
}

static void edit_band(unsigned band, int8_t gain, uint16_t intent) {
    m_slots[m_active_slot].gains[band] = gain;
    m_intent = intent;
    m_eq_mask = intent == AVH_INTENT_EQ_PARTIAL ? (uint16_t)(1u << band) : 0;
    ++m_rev; ++m_srev;
    assert(avh_sound_capture(m_rev, m_srev) == 1);
}

static void delayed_eq_feedback(void) {
    reset_all(); open_sound(); m_auto_apply = 0;
    edit_band(2, 4, AVH_INTENT_EQ_PARTIAL);
    assert(avh_sound_sync(100) && logs[0].data[2] == 4);
    edit_band(5, 6, AVH_INTENT_EQ_PARTIAL);
    assert(!avh_sound_sync(200) && log_count == 1 && avh_sound_pending());
    m_c1[2] = 4; m_c1[8] = -8;
    assert(avh_sound_sync(240) && log_count == 2);
    assert(logs[1].data[2] == 4 && logs[1].data[5] == 6 &&
           (int8_t)logs[1].data[8] == -8 && logs[1].data[13] == 5);
    edit_band(5, 0, AVH_INTENT_UNDO);
    assert(!avh_sound_sync(340) && log_count == 2 && avh_sound_pending());
    m_c1[5] = 6; m_c1[8] = -10;
    assert(avh_sound_sync(360) && log_count == 3);
    assert(logs[2].data[2] == 4 && !logs[2].data[5] && (int8_t)logs[2].data[8] == -10);
    m_c1[5] = 0;
    assert(!avh_sound_sync(440) && !avh_sound_pending());

    /* A partial bulk reply, torn reads and a busy ring must each defer
     * the next edit. Exercise both ends of the signed gain range. */
    reset_all(); m_preset = 12; m_c2[0] = -12; open_sound(); m_auto_apply = 0;
    m_slots[1].gains[0] = 12;
    edit_band(12, -12, AVH_INTENT_EQ_BULK);
    assert(avh_sound_sync(100));
    edit_band(4, -2, AVH_INTENT_EQ_PARTIAL);
    m_c2[12] = -12;
    assert(!avh_sound_sync(200) && avh_sound_pending());
    m_c2[0] = 12; m_tear_band_calls = 2;
    assert(!avh_sound_sync(210) && avh_sound_pending());
    mock_queue_ready = 0;
    assert(!avh_sound_sync(220) && avh_sound_pending());
    m_c2[1] = 10; mock_queue_ready = 1;
    assert(avh_sound_sync(230) && log_count == 2);
    assert(logs[1].data[0] == 12 && logs[1].data[1] == 10 &&
           (int8_t)logs[1].data[4] == -2 && (int8_t)logs[1].data[12] == -12);
}

static void eq_feedback_rejection(void) {
    const uint32_t start = UINT32_MAX - 200;
    for (unsigned k = 0; k < 7; ++k) {
        reset_all(); open_sound(); m_auto_apply = 0;
        edit_band(0, 4, AVH_INTENT_EQ_PARTIAL);
        assert(avh_sound_sync(start));
        edit_band(1, 6, AVH_INTENT_EQ_PARTIAL);
        assert(!avh_sound_sync(start + 100) && avh_sound_pending());
        switch (k) {
        case 0: m_c1[0] = -2; break; /* conflicting reply */
        case 1: m_can_eq = mock_queue_ready = 0; break;
        case 2: m_preset = 12; break; /* external slot change */
        case 3: avh_sound_cancel(); break;
        case 4: /* A new edit cannot extend the first packet's lifetime. */
            edit_band(2, 8, AVH_INTENT_EQ_PARTIAL);
            assert(!avh_sound_sync(start + 3999) && avh_sound_pending());
            m_c1[0] = 4;
            break;
        case 5: m_c1[0] = 4; m_val_ret = 0; break;
        case 6: /* Slot intent replaces all old work, even before ACK. */
            m_active_slot = 1; m_intent = AVH_INTENT_SLOT_SWITCH; m_eq_mask = 0;
            ++m_rev; ++m_srev;
            assert(avh_sound_capture(m_rev, m_srev) == 1);
            assert(avh_sound_sync(start + 180) && !logs[1].is_value && logs[1].id == 47);
            m_preset = 12; m_c2[1] = -4;
            break;
        }
        assert(!avh_sound_sync(start + (k == 4 ? 4000 : 280)) && !avh_sound_pending());
        m_can_eq = mock_queue_ready = m_val_ret = 1;
        assert(log_count == (k >= 5 ? 2u : 1u));
        if (k != 2 && k != 3) {
            assert(refresh_sound() && !refresh_sound());
            assert(m_slots[m_active_slot].gains[1] == (k == 6 ? -4 : 0));
            if (k != 6) assert(m_slots[0].gains[0] == m_c1[0]);
        }
        m_preset = 11; m_c1[0] = 4;
        assert(!avh_sound_sync(start + 5000) && log_count == (k >= 5 ? 2u : 1u));
    }
}

static void edit_level(int8_t db, uint16_t intent) {
    bump_sub_both(1, m_slots[0].cutoff, 0, db);
    m_intent = intent;
    ++m_rev; ++m_srev;
    assert(avh_sound_capture(m_rev, m_srev) == 1);
}

static void undo_level_feedback(void) {
    reset_all(); m_sub_en = 2; m_sub_db = -4; open_sound(); m_auto_apply = 0;
    edit_level(-3, AVH_INTENT_SUB_LEVEL);
    assert(avh_sound_sync(100) && logs[0].data[2] == 9);
    edit_level(-4, AVH_INTENT_UNDO);
    assert(!avh_sound_sync(180) && log_count == 1 && avh_sound_pending());
    m_sub_db = -3;
    assert(avh_sound_sync(220) && log_count == 2 && logs[1].data[2] == 8);
    assert(!avh_sound_sync(300) && avh_sound_pending());
    m_sub_db = -4;
    assert(!avh_sound_sync(380) && !avh_sound_pending() && log_count == 2);

    for (unsigned k = 0; k < 4; ++k) {
        reset_all(); m_sub_en = 2; m_sub_db = -4; open_sound(); m_auto_apply = 0;
        edit_level(-3, AVH_INTENT_SUB_LEVEL);
        assert(avh_sound_sync(100));
        edit_level(-4, AVH_INTENT_UNDO);
        m_sub_db = k == 0 ? -2 : k == 1 ? -5 : -3;
        if (k == 2) {
            mock_queue_ready = 0;
            assert(!avh_sound_sync(4099) && avh_sound_pending());
            mock_queue_ready = 1;
        }
        if (k == 3) m_level_blocked = 1;
        assert(!avh_sound_sync(k == 2 ? 4100 : 200) && !avh_sound_pending());
        m_sub_db = -3; m_level_blocked = 0;
        assert(!avh_sound_sync(5000) && log_count == 1);
    }

    /* Retargeting every step still consumes the same bounded sequence. */
    reset_all(); m_sub_en = 2; m_sub_db = -4; open_sound();
    for (unsigned i = 0; i <= AVH_SOUND_MAX_LEVEL_STEPS; ++i) {
        edit_level(i & 1 ? -4 : -3, AVH_INTENT_SUB_LEVEL);
        assert(avh_sound_sync(100 + 80 * i) == (i < AVH_SOUND_MAX_LEVEL_STEPS));
    }
    assert(!avh_sound_pending() && log_count == 34);
}

static void blocked_level_feedback(void) {
    /* Exercise the original edit and a reversal queued behind an unconfirmed
     * step. Loss of permission lasts exactly one tick in each scenario. */
    enum { PACED, RING_BUSY, TONE_SEND, NORMAL, AT_DISPATCH };
    for (unsigned undo = 0; undo < 2; ++undo) {
        for (unsigned gate = PACED; gate <= AT_DISPATCH; ++gate) {
            reset_all(); m_sub_en = 2; m_sub_db = -4; open_sound(); m_auto_apply = 0;
            if (undo) {
                edit_level(-3, AVH_INTENT_SUB_LEVEL);
                assert(avh_sound_sync(100) && logs[0].id == 3 && logs[0].data[2] == 9);
                edit_level(-4, AVH_INTENT_UNDO);
            } else {
                if (gate == PACED) {
                    m_tone.boost = 5; assert(capture_tone(1) && avh_sound_sync(100));
                    m_boost = 5;
                    assert(!avh_sound_sync(120) && !avh_sound_pending());
                    m_tone.intent = 0;
                }
                edit_level(-3, AVH_INTENT_SUB_LEVEL);
            }
            if (gate == TONE_SEND) {
                m_intent = 0;
                m_tone.boost = 5; assert(capture_tone(1));
            }
            unsigned before = log_count;
            m_level_checks = 0;
            if (gate == AT_DISPATCH) m_block_on_check = 2;
            else m_level_blocked = 0x100;
            mock_queue_ready = gate != RING_BUSY;
            assert(avh_sound_sync(gate == PACED ? 140 : 180) == (gate == TONE_SEND));
            assert(m_level_checks == (gate == AT_DISPATCH ? 2u : 1u));
            assert(log_count == before + (gate == TONE_SEND));
            if (gate == TONE_SEND) {
                assert(logs[before].id == 7 && logs[before].data[0] == 5);
                m_boost = 5;
            } else {
                assert(!avh_sound_pending());
                if (undo) assert(!refresh_sound()); /* Still seeing the old -4. */
            }

            /* The accepted step arrives after the denied Undo. No further
             * command is legal until the user makes another edit. */
            mock_queue_ready = 1;
            m_level_blocked = m_block_on_check = 0;
            if (undo) m_sub_db = -3;
            assert(!avh_sound_sync(280) && !avh_sound_pending());
            assert(refresh_sound() && !refresh_sound());
            assert(m_slots[0].sub_db == m_sub_db && m_slots[1].sub_db == m_sub_db);
            assert(!avh_sound_sync(5000) && log_count == before + (gate == TONE_SEND));
            m_tone.intent = 0;
            edit_level((int8_t)(m_sub_db + 1), AVH_INTENT_SUB_LEVEL);
            assert(avh_sound_sync(5100));
            assert(logs[log_count - 1].id == 3 && logs[log_count - 1].data[2] == 9);
            ++m_sub_db;
            assert(!avh_sound_sync(5180) && !avh_sound_pending());
        }
    }

    /* Legitimate delays still defer. A later denial cancels only the level
     * and leaves the pending phase request intact. */
    reset_all(); m_sub_en = 2; m_sub_db = -4; open_sound(); m_auto_apply = 0;
    edit_level(-3, AVH_INTENT_SUB_LEVEL);
    mock_queue_ready = 0;
    assert(!avh_sound_sync(100) && avh_sound_pending() && !log_count);
    mock_queue_ready = 1;
    assert(avh_sound_sync(140) && log_count == 1);
    edit_level(-4, AVH_INTENT_UNDO);
    m_sub_db = -3;
    assert(!avh_sound_sync(219) && avh_sound_pending() && log_count == 1);
    assert(avh_sound_sync(220) && logs[1].data[2] == 8);
    m_sub_db = -4;
    assert(!avh_sound_sync(300) && !avh_sound_pending());
    bump_sub_both(1, 5, 1, -3);
    m_intent = AVH_INTENT_SUB_PHASE | AVH_INTENT_SUB_LEVEL;
    ++m_rev; ++m_srev;
    assert(avh_sound_capture(m_rev, m_srev) == 1);
    m_level_blocked = 1;
    assert(avh_sound_sync(400) && log_count == 3 && !avh_sound_pending());
    assert(logs[2].id == 2 && logs[2].data[1] == 3 && logs[2].data[2] == 1);
    m_tear_sub_calls = 2;
    assert(!refresh_sound());
    m_sub_db = 252; /* Invalid full-width level must not narrow to -4. */
    assert(!refresh_sound());
    m_sub_db = -4;
    struct avh_sound_seed seed;
    assert(avh_sound_read_stock(&seed));
    assert(seed.flags == (AVH_SEED_HAS_LEVEL | AVH_SEED_HAS_SLOPE) && seed.lp_order == 1);
    m_seed_ret_override = MATERIAL_BUSY;
    assert(avh_sound_seed(&seed) == MATERIAL_BUSY);
    m_seed_ret_override = 0;
    assert(refresh_sound() && !refresh_sound());
    assert(m_slots[0].reversed == 1 && m_slots[0].sub_db == -4);
    m_level_blocked = 0;
    assert(!avh_sound_sync(500) && log_count == 3);

    /* An earlier accepted step can be reported after a denied continuation.
     * Restore the visible stock baseline, then accept readback only. */
    reset_all(); m_sub_en = 2; m_sub_db = -4; m_sub_slope = 4; open_sound(); m_auto_apply = 0;
    edit_level(-2, AVH_INTENT_SUB_LEVEL);
    assert(avh_sound_sync(100));
    m_level_blocked = 1;
    assert(!avh_sound_sync(140) && !avh_sound_pending());
    assert(avh_sound_read_stock(&seed) && seed.flags == AVH_SEED_HAS_LEVEL);
    assert(avh_sound_seed(&seed) == MATERIAL_FRAME && m_slots[0].sub_db == -4);
    m_level_blocked = 0;
    assert(!refresh_sound() && !avh_sound_sync(180));
    m_sub_db = -3;
    assert(refresh_sound() && m_slots[0].sub_db == -3 && !refresh_sound());
    m_sub_db = -5; /* Observation ends once the accepted step has appeared. */
    assert(!refresh_sound() && !avh_sound_sync(5000) && log_count == 1);
    puts("Blocked Sub level checks passed for pacing, busy ring, tone, phase, dispatch and late feedback.");
}

int main(void) {
    blocked_level_feedback();
    held_boost_feedback();
    delayed_eq_feedback();
    eq_feedback_rejection();
    undo_level_feedback();
    puts("Delayed feedback passed for held Boost, EQ merge/Undo/slot changes and bounded Sub Undo.");
    struct avh_sound_seed seed;

    /* 1. Startup baseline never pushes defaults (no unsolicited sends). */
    reset_all();
    assert(avh_sound_capture(m_rev, m_srev) == 0);
    assert(avh_sound_pending() == 0);
    assert(avh_sound_sync(1000) == 0 && log_count == 0);

    /* 2. Empty (all-zero) & contradictory boot readback rejected safely; seed stays requested. */
    avh_sound_request_seed();
    m_mode = 0; m_preset = 0; m_sub_en = 0; m_sub_cutoff = 0; m_sub_slope = 0; m_sub_phase = 0;
    m_stage_ready = 0; m_rear_out = 0;
    assert(avh_sound_read_stock(&seed) == 0);
    /* Contradictory: mode=1 but sub_en=0 -> no sub seeded; odd gain on Custom1 -> EQ rejected. */
    m_mode = 1; m_preset = 11; m_c1[3] = 5; /* odd gain! */
    assert(avh_sound_read_stock(&seed) == 0);
    /* Mid-read tear on EQ band and on sub cutoff -> both return 0 safely. */
    m_c1[3] = 4; m_sub_en = 2; m_sub_cutoff = 7; m_sub_slope = 4; m_sub_phase = 2; m_sub_db = -6;
    m_tear_band_calls = 2;
    assert(avh_sound_read_stock(&seed) == 0);
    m_tear_sub_calls = 2;
    assert(avh_sound_read_stock(&seed) == 0);
    assert(log_count == 0);
    m_stage_ready = 1; m_rear_out = 1;

    /* 3. Valid readback of non-flat Custom2 + unsupported slope (-18 dB/oct = 4):
     * seeds Custom2 gains, selects slot B, seeds global sub across A & B, leaves lp_order
     * untouched, updates baseline so next avh_sound_capture is harmless (zero sends). */
    const int8_t c1_real[13] = {-10, -8, -6, -4, -2, 0, 2, 4, 6, 8, 10, 12, -12};
    const int8_t c2_real[13] = {12, 8, 4, 0, -4, -8, -12, -6, -2, 2, 6, 10, -10};
    for (unsigned i = 0; i < 13u; ++i) { m_c1[i] = c1_real[i]; m_c2[i] = c2_real[i]; }
    m_preset = 12; /* Custom2 */
    m_mode = 1; m_sub_en = 2; m_sub_cutoff = 8; /* 125 Hz -> idx 7 */
    m_sub_slope = 4; /* -18 dB/oct (unsupported by lp_order!) */
    m_sub_phase = 2; /* Reverse */
    m_sub_db = -6;
    assert(avh_sound_read_stock(&seed) == 1);
    assert((seed.flags & AVH_SEED_HAS_EQ) && (seed.flags & AVH_SEED_SELECT_SLOT));
    assert(seed.eq_slot == 1);
    assert((seed.flags & AVH_SEED_HAS_SLOPE) == 0); /* -18 dB/oct NOT mapped to lp_order! */
    assert(avh_sound_seed(&seed) == MATERIAL_FRAME);
    assert(m_active_slot == 1);
    assert(m_lp_order == 1); /* preserved untouched */
    for (unsigned i = 0; i < 13u; ++i) assert(m_slots[1].gains[i] == c2_real[i]);
    for (unsigned s = 0; s < 2u; ++s) {
        assert(m_slots[s].sub_enabled == 1 && m_slots[s].cutoff == 7 &&
               m_slots[s].reversed == 1 && m_slots[s].sub_db == -6);
    }
    /* Next capture & read_stock must both be harmless no-ops with zero outbound commands. */
    assert(avh_sound_capture(m_rev, m_srev) == 0);
    assert(avh_sound_read_stock(&seed) == 0);
    assert(avh_sound_pending() == 0 && log_count == 0);

    /* 4. Pure slot switch B -> A: sends ONLY cmd 46 (no 13-band EQ write, no phantom sub writes),
     * then confirms and re-seeds Preset A with Custom1's real non-flat curve before next tap! */
    m_auto_apply = 0; /* hold stock at 12 until we simulate reply */
    m_active_slot = 0;
    m_intent = AVH_INTENT_SLOT_SWITCH;
    m_eq_mask = 0;
    ++m_rev; ++m_srev;
    assert(avh_sound_capture(m_rev, m_srev) == 1);
    assert(avh_sound_sync(2000) == 1);
    assert(log_count == 1 && !logs[0].is_value && logs[0].id == 46);
    /* Still unconfirmed -> read_stock returns 0; sync does not spam 46. */
    assert(avh_sound_read_stock(&seed) == 0);
    assert(avh_sound_sync(2080) == 0 && log_count == 1);
    /* Stock confirms Custom1 (11) -> avh_sound_read_stock immediately triggers EQ-only re-seed! */
    m_preset = 11;
    assert(avh_sound_read_stock(&seed) == 1);
    assert(seed.flags == (AVH_SEED_HAS_EQ | AVH_SEED_EQ_ONLY) && seed.eq_slot == 0);
    assert(avh_sound_seed(&seed) == MATERIAL_FRAME);
    for (unsigned i = 0; i < 13u; ++i) assert(m_slots[0].gains[i] == c1_real[i]);
    assert(avh_sound_capture(m_rev, m_srev) == 0);
    assert(avh_sound_pending() == 0 && log_count == 1);

    /* 5. Partial single-band EQ edit on non-flat Custom1: ONLY edited band 2 changes on wire,
     * all 12 other bands (including external stock drift!) preserved verbatim + payload[13]==2. */
    m_auto_apply = 1;
    log_count = 0;
    m_c1[9] = -4; /* simulate external drift on unedited band 9 */
    m_slots[0].gains[2] = 6;
    m_intent = AVH_INTENT_EQ_PARTIAL;
    m_eq_mask = (uint16_t)(1u << 2);
    ++m_rev; ++m_srev;
    assert(avh_sound_capture(m_rev, m_srev) == 1);
    /* Mid-read tear during sync defers safely with zero send. */
    m_tear_band_calls = 2;
    assert(avh_sound_sync(3000) == 0 && log_count == 0 && avh_sound_pending() == 1);
    /* Stable readback merges band 2 (+6) onto live stock bands (preserving -4 at band 9!). */
    assert(avh_sound_sync(3080) == 1);
    assert(log_count == 1 && logs[0].is_value && logs[0].id == 1 && logs[0].len == 14);
    for (unsigned i = 0; i < 13u; ++i) {
        int8_t exp = (i == 2) ? 6 : (i == 9 ? -4 : c1_real[i]);
        assert((int8_t)logs[0].data[i] == exp);
    }
    assert(logs[0].data[13] == 2);
    assert(avh_sound_pending() && !avh_sound_sync(3081) && log_count == 1);
    assert(avh_sound_pending() == 0);

    /* 6. Editing 1 band while stock is on a NON-CUSTOM preset (preset=2, factory=[8;13]):
     * switches to Custom1 (46) FIRST, waits for 11, then merges ONLY band 5 onto Custom1's
     * real stored curve (never copying factory [8;13] over Custom1!). */
    log_count = 0;
    m_auto_apply = 0;
    m_preset = 2;
    for (unsigned i = 0; i < 13u; ++i) m_factory[i] = 8;
    m_slots[0].gains[5] = -6;
    m_intent = AVH_INTENT_EQ_PARTIAL;
    m_eq_mask = (uint16_t)(1u << 5);
    ++m_rev; ++m_srev;
    assert(avh_sound_capture(m_rev, m_srev) == 1);
    assert(avh_sound_sync(4000) == 1);
    assert(log_count == 1 && !logs[0].is_value && logs[0].id == 46);
    assert(avh_sound_sync(4080) == 0 && log_count == 1); /* waits for Custom1 confirmation */
    m_preset = 11; /* stock exposes real Custom1 curve */
    assert(avh_sound_sync(4160) == 1);
    assert(log_count == 2 && logs[1].is_value && logs[1].id == 1 && logs[1].len == 14);
    assert((int8_t)logs[1].data[5] == -6);
    assert((int8_t)logs[1].data[0] == c1_real[0]); /* real Custom1, NOT factory 8! */
    assert((int8_t)logs[1].data[2] == 6);          /* preserved prior Custom1 edit! */
    assert(logs[1].data[13] == 5);
    assert(avh_sound_pending() && !avh_sound_sync(4240) && log_count == 2);
    m_c1[5] = -6;
    assert(!avh_sound_sync(4320) && log_count == 2);
    assert(avh_sound_pending() == 0);

    /* 7. Explicit bulk action (Flatten / Recipe / Copy): writes all 13 target bands directly. */
    m_auto_apply = 1;
    log_count = 0;
    memset(m_slots[0].gains, 0, 13);
    m_intent = AVH_INTENT_EQ_BULK;
    m_eq_mask = 0x1fff;
    ++m_rev; ++m_srev;
    assert(avh_sound_capture(m_rev, m_srev) == 1);
    assert(avh_sound_sync(5000) == 1);
    assert(log_count == 1 && logs[0].is_value && logs[0].id == 1 && logs[0].len == 14);
    for (unsigned i = 0; i < 13u; ++i) assert((int8_t)logs[0].data[i] == 0);
    assert(logs[0].data[13] == 0);
    assert(avh_sound_pending() && !avh_sound_sync(5080) && !avh_sound_pending() && log_count == 1);

    /* 8. Cutoff-only edit preserves ALL unsupported stock slopes (-6, -18, -30, -36 dB/oct)
     * in Standard (ch=2) and Network (ch=5), and defers safely when slope is 0 or 1 (Pass). */
    const uint32_t slopes[4] = {2, 4, 6, 7}; /* -6, -18, -30, -36 dB/oct -> wire 1, 3, 5, 6 */
    uint32_t ts = 6000;
    for (unsigned k = 0; k < 4u; ++k) {
        log_count = 0;
        m_mode = (k < 2u) ? 1u : 2u;
        m_sub_slope = slopes[k];
        uint8_t new_cut = (uint8_t)(2u + k);
        bump_sub_both(1, new_cut, 1, -6);
        m_intent = AVH_INTENT_SUB_CUTOFF;
        m_eq_mask = 0;
        ++m_rev; ++m_srev;
        assert(avh_sound_capture(m_rev, m_srev) == 1);
        assert(avh_sound_sync(ts) == 1);
        ts += 100;
        uint8_t exp_ch = (m_mode == 1u) ? 2u : 5u;
        uint8_t exp_wire = (uint8_t)(new_cut | ((slopes[k] - 1u) << 5));
        assert(log_count == 1 && logs[0].is_value && logs[0].id == 2 && logs[0].len == 3);
        assert(logs[0].data[0] == exp_ch && logs[0].data[1] == 0 && logs[0].data[2] == exp_wire);
    }
    /* Invalid/Pass live slope (1 or 0) on cutoff-only edit -> defers safely without guessing! */
    log_count = 0;
    m_mode = 1;
    m_sub_slope = 1; /* wire 0 / Pass */
    bump_sub_both(1, 9, 1, -6);
    m_intent = AVH_INTENT_SUB_CUTOFF;
    ++m_rev; ++m_srev;
    assert(avh_sound_capture(m_rev, m_srev) == 1);
    assert(avh_sound_sync(7000) == 0 && log_count == 0);
    m_sub_slope = 0; /* uninit */
    assert(avh_sound_sync(7100) == 0 && log_count == 0);
    m_sub_slope = 6; /* valid -30 dB/oct arrives */
    assert(avh_sound_sync(7200) == 1);
    assert(log_count == 1 && logs[0].data[2] == (uint8_t)(9u | (5u << 5)));

    /* 9. Slope-only edit (lp_order = 0 -> -12 dB/oct = wire 2) preserves live stock cutoff (160 Hz=9->8). */
    log_count = 0;
    m_sub_cutoff = 9; /* 160 Hz (differs from Material's cutoff=9->200Hz!) */
    m_lp_order = 0;
    m_intent = AVH_INTENT_SUB_SLOPE;
    ++m_rev; ++m_srev;
    assert(avh_sound_capture(m_rev, m_srev) == 1);
    assert(avh_sound_sync(8000) == 1);
    assert(log_count == 1 && logs[0].id == 2 && logs[0].data[0] == 2 && logs[0].data[1] == 0 &&
           logs[0].data[2] == (uint8_t)(8u | (2u << 5)));

    /* 10. Late initial readback: OPEN with uninit stock (0); user edits Cutoff while uninit;
     * read_stock returns 0 while pending; after stock boots & edit dispatches, late seed populates
     * unedited EQ/phase/level WITHOUT clobbering the user's Cutoff edit or publishing defaults! */
    reset_all();
    assert(avh_sound_capture(m_rev, m_srev) == 0);
    avh_sound_request_seed();
    m_mode = 0; m_preset = 0; m_sub_en = 0; m_sub_cutoff = 0; m_sub_slope = 0; m_sub_phase = 0;
    m_stage_ready = 0; m_rear_out = 0;
    assert(avh_sound_read_stock(&seed) == 0);
    /* User turns Sub ON and sets Cutoff = 2 (40 Hz) before stock reports valid status. */
    bump_sub_both(1, 2, 0, 0);
    m_intent = AVH_INTENT_SUB_EN | AVH_INTENT_SUB_CUTOFF;
    ++m_rev; ++m_srev;
    assert(avh_sound_capture(m_rev, m_srev) == 1);
    assert(avh_sound_read_stock(&seed) == 0); /* pending -> never interrupts ongoing edit */
    assert(avh_sound_sync(9000) == 0 && log_count == 0); /* still uninit -> waits safely */
    /* Stock finishes booting with non-flat Custom1, Sub=ON, Cutoff=100Hz(7), Slope=-18(4), Phase=Rev, Level=-4. */
    for (unsigned i = 0; i < 13u; ++i) m_c1[i] = c1_real[i];
    m_preset = 11; m_mode = 1; m_sub_en = 2; m_sub_cutoff = 7; m_sub_slope = 4; m_sub_phase = 2; m_sub_db = -4;
    assert(avh_sound_sync(9100) == 1); /* Sub already ON -> sends user Cutoff=2 preserving -18 dB/oct! */
    assert(log_count == 1 && logs[0].id == 2 && logs[0].data[2] == (uint8_t)(2u | (3u << 5)));
    assert(avh_sound_pending() == 0);
    /* Now late readback runs: seeds Custom1, phase=Rev, level=-4 WITHOUT overwriting user Cutoff=2! */
    assert(avh_sound_read_stock(&seed) == 1);
    assert((seed.flags & AVH_SEED_HAS_CUTOFF) == 0);
    assert((seed.flags & AVH_SEED_HAS_SUB_EN) == 0);
    assert((seed.flags & (AVH_SEED_HAS_EQ | AVH_SEED_HAS_PHASE | AVH_SEED_HAS_LEVEL)) ==
           (AVH_SEED_HAS_EQ | AVH_SEED_HAS_PHASE | AVH_SEED_HAS_LEVEL));
    assert(avh_sound_seed(&seed) == MATERIAL_FRAME);
    assert(m_slots[0].cutoff == 2);   /* user's cutoff edit preserved! */
    assert(m_slots[0].reversed == 1); /* late-seeded! */
    assert(m_slots[0].sub_db == -4);  /* late-seeded! */
    for (unsigned i = 0; i < 13u; ++i) assert(m_slots[0].gains[i] == c1_real[i]);
    assert(avh_sound_capture(m_rev, m_srev) == 0 && log_count == 1);

    /* 11. Negative snapshot & ABI guards. */
    m_snap_ret = MATERIAL_STALE;
    assert(avh_sound_capture(m_rev + 1, m_srev + 1) == -1);
    m_snap_ret = MATERIAL_BUSY;
    assert(avh_sound_capture(m_rev + 1, m_srev + 1) == -1);
    m_snap_ret = 0;
    assert(avh_sound_seed(NULL) == MATERIAL_INVALID);

    /* 12. CRITICAL: Fresh-feedback gate on relative sub level, overshoot/wrong-dir, mode change,
     * dispatch failure, lost focus, blocked guards, and sub OFF. */
    m_auto_apply = 0;
    log_count = 0;
    m_sub_db = -2;
    bump_sub_both(1, 2, 1, 2);
    m_intent = AVH_INTENT_SUB_LEVEL;
    ++m_rev; ++m_srev;
    assert(avh_sound_capture(m_rev, m_srev) == 1);
    assert(avh_sound_sync(10000) == 1 && log_count == 1 && logs[0].id == 3 && logs[0].data[2] == 9);
    assert(avh_sound_sync(10080) == 0 && log_count == 1); /* stale -> no 2nd step */
    bump_sub_both(1, 2, 1, 5);
    ++m_rev; ++m_srev;
    assert(avh_sound_capture(m_rev, m_srev) == 1);
    assert(avh_sound_sync(10500) == 0 && log_count == 1); /* still awaiting step 1 */
    m_sub_db = 6; /* external overshoot -> immediate cancel */
    assert(avh_sound_sync(10600) == 0 && avh_sound_pending() == 0 && log_count == 1);

    /* Unexpected speaker mode change mid-sequence cancels cleanly. */
    m_auto_apply = 1;
    log_count = 0;
    m_mode = 1; m_sub_db = 0; m_sub_slope = 4;
    bump_sub_both(1, 4, 0, 2);
    m_intent = AVH_INTENT_SUB_CUTOFF | AVH_INTENT_SUB_PHASE | AVH_INTENT_SUB_LEVEL;
    ++m_rev; ++m_srev;
    assert(avh_sound_capture(m_rev, m_srev) == 1);
    assert(avh_sound_sync(12000) == 1 && log_count == 1);
    m_mode = 2; /* unexpected switch mid-sequence */
    assert(avh_sound_sync(12080) == 0 && avh_sound_pending() == 0 && log_count == 1);

    /* Dispatch failure (return 0) cancels conservatively; lost focus clears pending. */
    log_count = 0; m_val_ret = 0; m_cmd_ret = 0; m_preset = 2;
    m_slots[0].gains[0] = 4;
    m_intent = AVH_INTENT_EQ_PARTIAL; m_eq_mask = 1;
    ++m_rev; ++m_srev;
    assert(avh_sound_capture(m_rev, m_srev) == 1);
    assert(avh_sound_sync(13000) == 0 && avh_sound_pending() == 0 && log_count == 1);

    m_val_ret = 1; m_cmd_ret = 1; m_preset = 11; log_count = 0;
    m_slots[0].gains[1] = 4;
    m_intent = AVH_INTENT_EQ_PARTIAL; m_eq_mask = 2;
    ++m_rev; ++m_srev;
    assert(avh_sound_capture(m_rev, m_srev) == 1 && avh_sound_pending() == 1);
    avh_sound_cancel();
    assert(avh_sound_pending() == 0 && avh_sound_sync(14000) == 0 && log_count == 0);

    /* Blocked guards emit nothing and expire cleanly; Sub OFF clears pending sub edits. */
    m_can_eq = 0; m_level_blocked = 1; log_count = 0;
    m_slots[0].gains[1] = 6;
    m_intent = AVH_INTENT_EQ_PARTIAL; m_eq_mask = 2;
    ++m_rev; ++m_srev;
    assert(avh_sound_capture(m_rev, m_srev) == 1);
    assert(avh_sound_sync(15000) == 0 && avh_sound_sync(19000) == 0);
    assert(avh_sound_pending() == 0 && log_count == 0);

    m_can_eq = 1; m_level_blocked = 0; m_sub_en = 2; log_count = 0;
    bump_sub_both(0, 1, 0, 8);
    m_intent = AVH_INTENT_SUB_EN;
    ++m_rev; ++m_srev;
    assert(avh_sound_capture(m_rev, m_srev) == 1);
    assert(avh_sound_sync(20000) == 1 && log_count == 1 && !logs[0].is_value && logs[0].id == 32);
    assert(avh_sound_sync(20080) == 0 && avh_sound_pending() == 0);

    /* 13. STAGE: Seeding with inverted fader polarity (+10 Front -> Material -10) + explicit edit. */
    reset_all();
    assert(avh_sound_capture(m_rev, m_srev) == 0);
    avh_sound_request_seed();
    m_mode = 1; m_rear_out = 1; m_stage_ready = 1; m_can_stage = 1;
    m_stock_fad = 10;   /* Pioneer +10 = Front 10 */
    m_stock_bal = -12;  /* Pioneer -12 = Left 12 */
    assert(avh_sound_read_stock(&seed) == 1);
    assert(avh_sound_seed(&seed) == MATERIAL_FRAME);
    assert(m_rust_fad == -10 && m_rust_bal == -12);
    assert((m_rust_stage_ui & (AVH_STAGE_SEED_READY | AVH_STAGE_SEED_EDITABLE |
                               AVH_STAGE_SEED_FADER_AVAIL | AVH_STAGE_SEED_HAS_BALANCE |
                               AVH_STAGE_SEED_HAS_FADER)) ==
           (AVH_STAGE_SEED_READY | AVH_STAGE_SEED_EDITABLE | AVH_STAGE_SEED_FADER_AVAIL |
            AVH_STAGE_SEED_HAS_BALANCE | AVH_STAGE_SEED_HAS_FADER));
    assert(avh_sound_capture(m_rev, m_srev) == 0 && log_count == 0);

    /* Explicit fader edit (+8 Rear in Material -> Pioneer -8) preserves live balance (-12). */
    m_rust_fad = 8;
    m_stage_intent = AVH_STAGE_INTENT_FADER;
    ++m_rev; ++m_srev;
    assert(avh_sound_capture(m_rev, m_srev) == 1);
    assert(avh_sound_sync(21000) == 1);
    assert(log_count == 1 && logs[0].is_value && logs[0].id == 0 && logs[0].len == 2);
    assert((int8_t)logs[0].data[0] == -8 && (int8_t)logs[0].data[1] == -12);
    assert(avh_sound_pending() == 0);

    /* 14. STAGE: Out-of-range (±16..±25) fader (+20) preserved verbatim on balance edit;
     * explicit center resets both permitted axes to (0, 0). */
    reset_all();
    assert(avh_sound_capture(m_rev, m_srev) == 0);
    avh_sound_request_seed();
    m_mode = 1; m_rear_out = 1; m_stage_ready = 1; m_can_stage = 1;
    m_stock_fad = 20;  /* outside ±15 */
    m_stock_bal = -6;
    assert(avh_sound_read_stock(&seed) == 1);
    assert(avh_sound_seed(&seed) == MATERIAL_FRAME);
    assert((m_rust_stage_ui & AVH_STAGE_SEED_FAD_OOR) != 0);
    assert((m_rust_stage_ui & AVH_STAGE_SEED_HAS_FADER) == 0);
    assert(m_rust_bal == -6 && m_rust_fad == 0);
    log_count = 0;
    m_rust_bal = 4;
    m_stage_intent = AVH_STAGE_INTENT_BALANCE;
    ++m_rev; ++m_srev;
    assert(avh_sound_capture(m_rev, m_srev) == 1);
    assert(avh_sound_sync(22000) == 1);
    assert(log_count == 1 && logs[0].id == 0 && (int8_t)logs[0].data[0] == 20 &&
           (int8_t)logs[0].data[1] == 4);
    /* Explicit Center in Standard+Full resets both axes to (0, 0). */
    m_rust_bal = 0; m_rust_fad = 0; m_stage_intent = AVH_STAGE_INTENT_CENTER;
    ++m_rev; ++m_srev;
    assert(avh_sound_capture(m_rev, m_srev) == 1);
    assert(avh_sound_sync(22100) == 1);
    assert(log_count == 2 && logs[1].id == 0 && (int8_t)logs[1].data[0] == 0 &&
           (int8_t)logs[1].data[1] == 0);

    /* 15. STAGE: Balance-only modes (Network mode=2 AND Standard+RearSub rear_out=2):
     * Fader edits dropped, Balance edit and Center preserve live fader (-18) verbatim! */
    for (unsigned k = 0; k < 2u; ++k) {
        reset_all();
        assert(avh_sound_capture(m_rev, m_srev) == 0);
        avh_sound_request_seed();
        m_mode = (k == 0u) ? 2u : 1u;
        m_rear_out = (k == 0u) ? 0u : 2u; /* Network ignores rear_out; Std+RearSub */
        m_stage_ready = 2; m_can_stage = 1;
        m_stock_fad = -18;
        m_stock_bal = 5;
        assert(avh_sound_read_stock(&seed) == 1);
        assert(avh_sound_seed(&seed) == MATERIAL_FRAME);
        assert((m_rust_stage_ui & AVH_STAGE_SEED_FADER_AVAIL) == 0);
        assert(((m_rust_stage_ui & AVH_STAGE_SEED_REAR_SUB) != 0) == (k == 1u));
        assert(m_rust_bal == 5);
        log_count = 0;
        /* Fader-only edit dropped without sending! */
        m_rust_fad = -4; m_stage_intent = AVH_STAGE_INTENT_FADER;
        ++m_rev; ++m_srev;
        assert(avh_sound_capture(m_rev, m_srev) == 1);
        assert(avh_sound_sync(23000) == 0 && log_count == 0 && avh_sound_pending() == 0);
        /* Balance edit preserves live fader (-18) verbatim. */
        m_rust_bal = -7; m_stage_intent = AVH_STAGE_INTENT_BALANCE;
        ++m_rev; ++m_srev;
        assert(avh_sound_capture(m_rev, m_srev) == 1);
        assert(avh_sound_sync(23100) == 1);
        assert(log_count == 1 && logs[0].id == 0 && (int8_t)logs[0].data[0] == -18 &&
               (int8_t)logs[0].data[1] == -7);
        /* Center in Balance-only centers ONLY balance, preserving live fader (-18)! */
        m_rust_bal = 0; m_stage_intent = AVH_STAGE_INTENT_CENTER;
        ++m_rev; ++m_srev;
        assert(avh_sound_capture(m_rev, m_srev) == 1);
        assert(avh_sound_sync(23200) == 1);
        assert(log_count == 2 && logs[1].id == 0 && (int8_t)logs[1].data[0] == -18 &&
               (int8_t)logs[1].data[1] == 0);
    }

    /* 16. STAGE: Denied (can_stage=0) drops immediately (never held to later context);
     * out-of-bounds live wire (±26) and mid-read tear handled safely; profile reset emits 0 stage writes. */
    reset_all();
    assert(avh_sound_capture(m_rev, m_srev) == 0);
    m_mode = 1; m_rear_out = 1; m_stage_ready = 1; m_can_stage = 0; /* denied */
    m_rust_bal = 3; m_stage_intent = AVH_STAGE_INTENT_BALANCE;
    ++m_rev; ++m_srev;
    assert(avh_sound_capture(m_rev, m_srev) == 1);
    assert(avh_sound_sync(24000) == 0 && log_count == 0 && avh_sound_pending() == 0);
    m_can_stage = 1; /* later becomes allowed -> denied write must NOT fire retroactively! */
    assert(avh_sound_sync(24100) == 0 && log_count == 0);

    /* Mid-read tear defers safely, then next stable tick sends; out-of-range live wire (+26) drops. */
    m_rust_bal = 6; m_stage_intent = AVH_STAGE_INTENT_BALANCE;
    ++m_rev; ++m_srev;
    assert(avh_sound_capture(m_rev, m_srev) == 1);
    m_tear_stage_calls = 2;
    assert(avh_sound_sync(25000) == 0 && log_count == 0 && avh_sound_pending() == 1);
    assert(avh_sound_sync(25100) == 1 && log_count == 1 && (int8_t)logs[0].data[1] == 6);

    log_count = 0;
    m_stock_fad = 26; /* corrupt > +25 wire readback -> dropped safely */
    m_rust_bal = 2; m_stage_intent = AVH_STAGE_INTENT_BALANCE;
    ++m_rev; ++m_srev;
    assert(avh_sound_capture(m_rev, m_srev) == 1);
    assert(avh_sound_sync(26000) == 0 && log_count == 0 && avh_sound_pending() == 0);

    /* Profile load/reset (stage_intent == 0) emits ZERO stage commands even when bal/fad change. */
    m_stock_fad = 0; log_count = 0;
    m_rust_bal = -9; m_rust_fad = 7; m_stage_intent = 0; m_intent = 0;
    ++m_rev; ++m_srev;
    assert(avh_sound_capture(m_rev, m_srev) == 0 && avh_sound_pending() == 0);
    assert(avh_sound_sync(27000) == 0 && log_count == 0);

    /* Teardown (avh_sound_cancel) clears pending stage edit cleanly. */
    m_rust_bal = -4; m_stage_intent = AVH_STAGE_INTENT_BALANCE;
    ++m_rev; ++m_srev;
    assert(avh_sound_capture(m_rev, m_srev) == 1 && avh_sound_pending() == 1);
    avh_sound_cancel();
    assert(avh_sound_pending() == 0 && avh_sound_sync(28000) == 0 && log_count == 0);

    printf("sound.h hybrid seed + merge + stage + safety tests passed (16/16 scenarios, zero clobbers, zero master volume/mute commands).\n");
    stage_recovery();
    puts("Stage call recovery passed: no replay, unlocked fader preserved live balance -20.");
    tone_tests();
    return 0;
}
"#
    .replace("SOUND_HEADER_PATH", &header_abs.to_string_lossy());
    fs::write(&host_c, harness).unwrap();

    let status = Command::new("clang")
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-O2"])
        .arg(&host_c)
        .arg("-o")
        .arg(&host_bin)
        .status()
        .expect("clang host test compile");
    assert!(status.success(), "host sound test compile failed");

    let run = Command::new(&host_bin).status().expect("run host_sound_test");
    assert!(run.success(), "host_sound_test failed");
}

fn main() {
    let stock = fs::read("firmware/CVJ2791-G.avh").expect("read firmware/CVJ2791-G.avh");
    assert_eq!(stock.len(), 56_409_088);

    let arg = env::args().nth(1);
    let (work_dir, cleanup) = match arg {
        Some(p) => {
            let pb = PathBuf::from(p);
            assert!(
                !pb.exists(),
                "scratch path already exists (supply a fresh absent directory path): {}",
                pb.display()
            );
            fs::create_dir(&pb).expect("create fresh scratch directory");
            (pb, false)
        }
        None => {
            let pb = env::temp_dir().join(format!("avh-sound-check-{}", std::process::id()));
            assert!(!pb.exists(), "temp scratch already exists: {}", pb.display());
            fs::create_dir(&pb).expect("create fresh temp scratch directory");
            (pb, true)
        }
    };

    verify_stock_dispatch_and_serializers(&stock);
    verify_stock_readback_parsers_and_getters(&stock);
    verify_linux_pcm_channel_ceiling(&stock);
    verify_native_sound_rust(&work_dir);
    verify_sound_header_arm_and_host(&work_dir);

    if cleanup {
        let _ = fs::remove_dir_all(&work_dir);
    }
    println!("ALL NATIVE-AUDIO CHECKS PASSED.");
}
