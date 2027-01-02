//! Integrated ARM32 service tests for the packaged CVJ2791-G 8.11 native Home
//! candidate (telemetry, action dispatch, brightness and sound).
//!
//! Submodule of `tools/native-check.rs`. Exercises normal stock Home acquisition,
//! queued physical-coordinate UI touches and Task 31 service dispatch.
//! The action tests intercept selected stock calls in guest memory.
use super::{
    Board, Cpu, Handle, B, DETAIL, DIRTY, DISABLED, FOCUS, LIGHT_CTX, LR, OUT, PAGE, PEAK, PIC_BOOT_DONE,
    R0, REVISION, ROOT, SOUND, SOUND_RING_BASE, SOUND_RING_IDX, SP, STOCK_EQ_PRESET,
    STOCK_SPEAKER_MODE, STOCK_SUB_ENABLED, STOP, SURFACE, TICK_MS, TOP, UI_TCB, VISIBLE, WM_DEPTH,
    WM_STACK_BASE,
};
use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
};

const UC_HOOK_MEM_WRITE: i32 = 1 << 11;

extern "C" {
    fn uc_mem_protect(uc: Handle, address: u64, size: usize, perms: u32) -> i32;
}

// Verified stock 8.11 RAM addresses (mapped RW by Board::boot_raw in 0xa000_0000..0xa180_0000).
const TIMER_ID_CTR: u32 = 0xa01c_2ecc;
const TIMER_TBL: u32 = 0xa0c1_e1cc;
const PIC_LAST_STEP: u32 = 0xa0d8_6c16;
const MODE_BASE: u32 = 0xa040_3abc;
const STS_SEL: u32 = 0xa041_5160;
const STS_BASE0: u32 = 0xa041_5164;
const BT_LIST: u32 = STS_BASE0 + 0x1ca1c;
const BT_GENERATION: usize = 147;
const AUDIO_WIRE_BUF: u32 = 0xa047_1f50;
// µITRON kernel RAM globals initialized by Board::finish_board_init:
//   0xa0d9_114c: ready-queue head slot pointer (inspected by 0x53a800 dispatcher)
//   0xa0d9_1250: FLGCB array base (24 B/entry; Event Flag 5 flgptn at base + 4*24 + 20)
const RTOS_RDQ_HEAD: u32 = 0xa0d9_114c;
const RTOS_FLGCB_PTR: u32 = 0xa0d9_1250;
const AUDIO_FLG_ID: u32 = 5;
const AUDIO_FLG_PATTERN: u32 = 0x2000;

// Verified stock 8.11 AVH file offsets (VMA = B + off).
const STOCK_PIC_ADJUST: u32 = 0x219c3c;
const STOCK_CYCLE_DUTY: u32 = 0x219a04;
const STOCK_THERMAL_WATCH: u32 = 0x21a160;
const STOCK_DIMMER_MODE: u32 = 0x27406c;
const STOCK_BACKLIGHT_DUTY: u32 = 0x284e44;
const STOCK_AUDIO_VALUE: u32 = 0x285fe8;
const STOCK_AUDIO_CMD: u32 = 0x286060;
const STOCK_AUDIO_CAN_EQ: u32 = 0x4c9784;
const STOCK_AUDIO_LEVEL_BLOCKED: u32 = 0x41eb18;
const STOCK_AUDIO_CAN_STAGE: u32 = 0x419008;
const STOCK_BALANCE: u32 = 0x286104;
const STOCK_FADER: u32 = 0x286138;
const STOCK_REAR_OUT: u32 = 0x2859b0;
const STOCK_STAGE_READY: u32 = 0x285e5c;
const STOCK_BASS_BOOST: u32 = 0x285e2c;
const STOCK_LOUDNESS_LEVEL: u32 = 0x285e44;
const STOCK_AUTO_LEVEL: u32 = 0x2859c8;
const STOCK_RETRIEVER: u32 = 0x285a28;
const STOCK_SUB_LEVEL: u32 = 0x285758;
const STOCK_SUB_CUTOFF: u32 = 0x2857d0;
const STOCK_SUB_SLOPE: u32 = 0x285860;
const STOCK_SUB_PHASE: u32 = 0x2858f0;
const STOCK_EQ_BANDS: [u32; 13] = [
    0x285bbc, // Band 0: 50 Hz   (+0x1c4c7)
    0x285ba4, // Band 1: 80 Hz   (+0x1c4c8)
    0x285b8c, // Band 2: 125 Hz  (+0x1c4c9)
    0x285b74, // Band 3: 200 Hz  (+0x1c4ca)
    0x285b5c, // Band 4: 315 Hz  (+0x1c4cb)
    0x285b44, // Band 5: 500 Hz  (+0x1c4cc)
    0x285b2c, // Band 6: 800 Hz  (+0x1c4cd)
    0x285b14, // Band 7: 1.25kHz (+0x1c4ce)
    0x285afc, // Band 8: 2 kHz   (+0x1c4cf)
    0x285ae4, // Band 9: 3.15kHz (+0x1c4d0)
    0x285acc, // Band 10: 5 kHz  (+0x1c4d1)
    0x285ab4, // Band 11: 8 kHz  (+0x1c4d2)
    0x285a9c, // Band 12: 12.5k  (+0x1c4d3)
];
const STOCK_AUDIO_SERIALIZE: u32 = 0x2f56f4;
const STOCK_SYSCON_SEND: u32 = 0x225f08;

const TIERED_CAPS: [i16; 8] = [100, 90, 80, 70, 60, 50, 40, 30];
const RAMPS: [i16; 8] = [6; 8];

const STOCK_C1: [i8; 13] = [-10, -8, -6, -4, -2, 0, 2, 4, 6, 8, 10, 12, -12];
const STOCK_C2: [i8; 13] = [8, 6, 4, 2, 0, -2, -4, -6, -8, -10, -12, -4, 4];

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

struct WriteWatch {
    uc: Handle,
    handles: Vec<usize>,
}

impl Drop for WriteWatch {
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
        // SAFETY: WriteWatch unregisters all hooks before `writes` leaves scope.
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
    let _guard = WriteWatch {
        uc: cpu.0,
        handles,
    };
    let out = body();
    drop(_guard);
    (out, writes)
}

fn rd8(cpu: &Cpu, addr: u32) -> u8 {
    cpu.bytes(addr, 1)[0]
}

fn rd16s(cpu: &Cpu, addr: u32) -> i16 {
    let b = cpu.bytes(addr, 2);
    i16::from_le_bytes([b[0], b[1]])
}

fn wr16(cpu: &Cpu, addr: u32, val: i16) {
    cpu.write(addr, &val.to_le_bytes());
}

/// The early bootloader copies stock µITRON kernel routines into RAM at
/// `0xa15f_0000..0xa160_56d8` (verified by `Board::boot_raw`). Mark that
/// existing RAM text window RX so stock dimmer/audio service calls execute the
/// real packaged RTOS dispatch/flag routines without stubbing them out.
pub(super) fn enable_rtos_ram_exec(cpu: &Cpu) {
    assert_eq!(unsafe { uc_mem_protect(cpu.0, 0xa15f_0000, 0x16000, 5) }, 0);
}

pub(super) fn enable_neon(cpu: &Cpu) {
    // Standard Cortex-A9 CPACR (CP10/CP11 full access) + FPEXC.EN enable snippet
    // needed when stock memcpy (0x19bf30) uses NEON transfers on the audio ring.
    let code: [u32; 7] = [
        0xee11_0f50, // mrc p15, 0, r0, c1, c0, 2
        0xe380_060f, // orr r0, r0, #0x00f00000
        0xee01_0f50, // mcr p15, 0, r0, c1, c0, 2
        0xf57f_f06f, // isb sy
        0xe3a0_0101, // mov r0, #0x40000000
        0xeee8_0a10, // vmsr fpexc, r0
        0xe12f_ff1e, // bx lr
    ];
    let addr = 0x00d0_0000u32;
    cpu.map(addr, 4096, 5);
    for (i, w) in code.iter().enumerate() {
        cpu.write(addr + (i as u32) * 4, &w.to_le_bytes());
    }
    cpu.set(SP, 0xa069_cdd0);
    cpu.set(LR, STOP);
    cpu.go(addr, STOP);
}

fn flg5_ptn_addr(cpu: &Cpu) -> u32 {
    let base = cpu.get(RTOS_FLGCB_PTR);
    assert!(
        (0xa000_0000..0xa180_0000).contains(&base),
        "RTOS FLGCB table base {base:#x} out of RAM"
    );
    let flgcb = base + (AUDIO_FLG_ID - 1) * 24;
    assert_ne!(
        rd16s(cpu, flgcb),
        0,
        "µITRON Event Flag 5 control block was not initialized"
    );
    flgcb + 20
}

fn write_stsmng_eq_curve(cpu: &Cpu, gains: &[i8; 13]) {
    let raw: [u8; 13] = gains.map(|g| g as u8);
    cpu.write(STS_BASE0 + 0x1c4c7, &raw);
}

fn init_ready_light_fixture(
    b: &Board,
    caps: [i16; 8],
    zone: u8,
    stock_step: u8,
    stock_duty: u8,
    actual_duty: u8,
) {
    let d = &b.d;
    d.write(STS_SEL, &[0x10]); // select STSMNG slot 0
    d.write(TIMER_TBL, &[0u8; 30 * 12]);
    wr16(d, TIMER_ID_CTR, 1);
    d.write(LIGHT_CTX, &[0u8; 256]);
    wr16(d, LIGHT_CTX + 0x06, 255); // duty_old sentinel
    wr16(d, LIGHT_CTX + 0x08, 1); // step
    wr16(d, LIGHT_CTX + 0x0a, -1); // 20 ms ramp timer idle
    wr16(d, LIGHT_CTX + 0x0c, 0x4001); // 1000 ms thermal watch armed
    wr16(d, LIGHT_CTX + 0x0e, i16::from(stock_duty)); // stock unclamped user target
    wr16(d, LIGHT_CTX + 0x02, i16::from(stock_duty)); // stock clamped target
    d.write(LIGHT_CTX + 0x18, &[zone]);
    d.write(LIGHT_CTX + 0x19, &[1]); // dimmer boot_done = 1
    for z in 0..8 {
        wr16(d, LIGHT_CTX + 0xc8 + (z as u32) * 4, caps[z]);
        wr16(d, LIGHT_CTX + 0xca + (z as u32) * 4, RAMPS[z]);
    }
    d.write(PIC_BOOT_DONE, &[1]);
    d.write(PIC_LAST_STEP, &[stock_step]);
    d.write(STS_BASE0 + 0xd2, &[actual_duty]);
    d.write(STS_BASE0 + 0x1c42c, &[zone + 1]); // thermal zone 1..8
    d.write(MODE_BASE + 0x219, &[0x00]); // Day (bit 6 clear)

    // Verify stock readback getters against our fixture before opening Material Home.
    assert_eq!(d.run(STOCK_DIMMER_MODE, 0, &[]), 1);
    assert_eq!(d.run(STOCK_BACKLIGHT_DUTY, 0, &[]), u32::from(actual_duty));
}

pub(super) fn telemetry(image: &[u8], state: u32, avh_call: u32) -> String {
    let b = Board::init(image, state);
    init_ready_light_fixture(&b, TIERED_CAPS, 2, 25, 46, 46);
    let d = &b.d;
    d.write(0xa045_8a54, &[0x10]); // firmware version bank zero
    d.put(LINUX_VERSION, 820);
    d.write(0xa046_1824 + 0x12, b"08.11");
    d.write(0xa046_1824 + 0x59, b"BT1.2\0");
    d.write(MODE_BASE + 0x486, &[1]);
    d.write(MODE_BASE + 0x4b5, &[2]);
    d.write(MODE_BASE + 0x8d5, &[3]);
    d.write(STS_BASE0, &[22]);
    d.write(STS_BASE0 + 0x1f6fc, &[3]);
    d.write(STS_BASE0 + 0x28, &[18]);
    d.write(STS_BASE0 + 0x1c492, &[1]);
    d.write(STS_BASE0 + 393, &[64, 10, 16, 0]);
    d.write(MODE_BASE + 0x175, &[1]);
    d.write(BT_LIST, &[1, 0]);
    d.write(BT_LIST + 0x80 + 0x0d, b"020000000001");
    d.write(BT_LIST + 0x80 + 0x2d, b"Test phone\0");
    d.write(BT_LIST + 0x80 + 6, &[0xc0]);
    let bank = d.run(0x2039_a004 - B, 0, &[]);
    assert!([STS_BASE0, STS_BASE0 + super::STSMNG_DISP_STRIDE].contains(&bank));
    d.write(bank + 0x1c5ad, b"a0b1c2d3e4f5");
    d.write(MODE_BASE + 0x4a5, &[1, 0, 1]); // auto-connect and visibility
    d.write(MODE_BASE + 0x4b3, &[2]); // HFP slot
    d.write(STS_BASE0 + 0x1c9b8, &[2]); // auto-answer
    d.write(STS_BASE0 + 0x1c4b0, &[3]); // TA mode
    d.write(STS_BASE0 + 0x1c4b2, &[0xfc]); // signed SLA
    d.write(STS_BASE0 + 0x1c4a5, &[4, 1, 2, 0, 2]); // status, mic, enabled, reserved, measured
    b.start();
    b.present(0, true);
    let t = b.sample_payload(avh_call, 108, super::TELEMETRY_BYTES, 3100);
    assert_eq!(&t[..6], b"08.11\0");
    assert_eq!(&t[16..22], b"BT1.2\0");
    assert_eq!(&t[48..59], b"Test phone\0");
    assert_ne!(t[BT_GENERATION], 0);
    assert_eq!(&t[172..183], b"Test phone\0");
    assert_eq!(
        (t[96], t[98], t[99], t[100], t[101], t[102]),
        (1, 3, 2, 1, 22, 3)
    );
    assert_eq!(&t[109..116], &[18, 1, 2, 80, 46, 43, 0]);
    assert_eq!(&t[116..120], &[64, 10, 16, 0]);
    assert_eq!((t[123], t[125]), (3, 2), "TA and Auto EQ enabled");
    assert_eq!(t[124] as i8, -4);
    assert_eq!(&t[268..286], b"A0:B1:C2:D3:E4:F5\0");
    assert_eq!(&t[286..289], &[1, 1, 2]);
    assert_eq!(&t[290..296], &[2, 0, 0xc0, 0, 0, 0]);
    assert_eq!(&t[299..302], &[1, 2, 4], "Auto EQ mic, measured, status");
    assert_eq!(t[126], 15, "unmodified Linux 820 lacks the wireless service");
    assert_eq!(
        super::read_u32(&t, 128),
        super::HEAP_LIMIT + 1 - d.get(super::HEAP_BRK)
    );
    assert!(super::read_u32(&t, 132) > 0);
    b.present(1, true);
    let navigate = |ms, x, y, detail| {
        b.tap(ms, x, y);
        assert_eq!((b.s(PAGE), b.s(DETAIL)), (4, detail));
        b.present(1, true)
    };
    navigate(3300, 44, 423, 0);
    navigate(3500, 284, 424, 0); // System
    let diag = navigate(3700, 461, 417, 63);
    d.write(MODE_BASE + 0x8d5, &[2]);
    d.put(LINUX_VERSION, 821);
    let changed = b.sample_payload(avh_call, 108, super::TELEMETRY_BYTES, 4200);
    assert_eq!(changed[126], 0, "a new version alone does not prove Wi-Fi");
    assert_eq!(changed[102], 2);
    assert_eq!(changed[BT_GENERATION], t[BT_GENERATION]);
    assert_eq!(b.s(DIRTY), 1);
    let refreshed = b.present(0, true);
    let row = 249 * 840 * 4..306 * 840 * 4;
    assert!(
        diag[row.clone()] != refreshed[row],
        "projection diagnostics stayed stale"
    );
    navigate(4400, 132, 39, 0);
    let log = navigate(4600, 644, 430, 64);
    let cleared = navigate(4800, 732, 392, 64);
    let body = 78 * 840 * 4..354 * 840 * 4;
    assert!(
        log[body.clone()] != cleared[body.clone()],
        "Clear log left entries visible"
    );
    d.write(MODE_BASE + 0x486, &[0]);
    b.tick(5300); // queue BT_EVENT from the next telemetry sample
    b.tick(5317); // flush on the following Task 31 pass
    assert_eq!(b.s(DIRTY), 1);
    let logged = b.present(0, true);
    assert!(
        logged[body.clone()] != cleared[body],
        "new Bluetooth event missing"
    );
    assert_eq!((b.s(DISABLED), b.s(VISIBLE), b.s(DETAIL)), (0, 1, 64));

    // v2 projection and media fields must be refreshed, including clearing
    // stale labels when the phone or front source changes.
    let sample = |ms| {
        let t = b.sample_payload(avh_call, 108, super::TELEMETRY_BYTES, ms);
        if b.s(DIRTY) != 0 {
            b.present(0, true);
        }
        t
    };
    d.write(MODE_BASE + 0x8d5, &[1]);
    d.write(MODE_BASE + 0x8d8, &[1]);
    d.write(MODE_BASE + 0x8e5, b"CP phone\0");
    let cp = sample(6400);
    assert_eq!(cp[298], 1);
    assert!(cp[308..344].starts_with(b"CP phone\0"));
    d.write(MODE_BASE + 0x8d5, &[0]);
    d.write(STS_BASE0 + 0x1c417, &[2]);
    d.write(STS_BASE0 + 0x1c41a, &[2, 0, 0, 1, 1]);
    d.write(STS_BASE0 + 0x1c354, b"AA track\0");
    // 0x204635d0 tests whether either HFP registration belongs to this
    // Android Auto phone. The AA address is colon-separated in STSMNG.
    d.write(STS_BASE0 + 0x1c3e4, b"02:00:00:00:00:01\0");
    let aa = sample(7500);
    assert_eq!(aa[298], 2 | 4 | 8 | 16); // media, navigation, video and call
    assert!(aa[308..344].starts_with(b"AA track\0"));
    d.write(STS_BASE0 + 0x1c417, &[0]);
    d.write(super::STSMNG_TEXT_SEL, &[0x10]);
    d.write(STS_BASE0, &[16, 0, 0, 3]);
    d.write(STS_BASE0 + 0x1f6ff, &[2, 4]);
    d.write(super::STSMNG_TEXT_BASE0 + 300, b"\x02\x09\x00USB folder\0");
    let usb = sample(8600);
    assert_eq!((usb[298], usb[308]), (0, 0));
    assert_eq!(usb[124] as i8, -4);
    assert_eq!(&usb[306..308], &[4, 2]);
    assert!(usb[344..].starts_with(b"USB folder\0"));
    d.write(STS_BASE0, &[6, 0, 3]);
    d.write(STS_BASE0 + 393, &[65]);
    d.write(STS_BASE0 + 0x1f6fc, &[6, 0, 0, 1, 5]);
    d.write(super::STSMNG_TEXT_BASE0, &[2]);
    d.write(super::STSMNG_TEXT_BASE0 + 300, &[0]); // data discs must not leak a stale USB folder
    d.write(super::STSMNG_TEXT_BASE0 + 4, b"\x02\x09\x00Disc album\0");
    let disc = sample(9700);
    assert_eq!(&disc[303..308], &[1, 3, 6, 5, 1]);
    assert_eq!(disc[344], 0, "absent folder must clear");
    d.write(super::STSMNG_TEXT_BASE0 + 300, b"\x02\x09\x00Disc folder\0");
    assert!(sample(10800)[344..384].starts_with(b"Disc folder\0"));
    assert_eq!(disc[124] as i8, -4);
    d.write(STS_BASE0, &[16, 0, 0, 8]); // media type 3
    assert_eq!(sample(10820)[124], 127);
    d.write(STS_BASE0, &[2]); // tuner
    assert_eq!(sample(10840)[124], 127);
    b.check_stack();
    "500-byte telemetry passed for firmware, Bluetooth, CarPlay, Android Auto, USB, Disc, Auto EQ, volume, thermal limits and heap. Diagnostics refresh and Debug Log clear and append passed.".into()
}

const PERSIST_OK: u32 = 0x202e_44b8;
const DIMMER_PROFILE: u32 = 0x205d_526c;
const DIMMER_PERSIST: u32 = 0x203e_79a4;
const WIN_OPEN: u32 = 0x2042_4fbc;
const ISC_SEND: u32 = 0x2013_eddc;
const LINUX_VERSION: u32 = 0xa01b_991c;

#[path = "native_diag.rs"]
pub(super) mod diag;

#[path = "native_ports.rs"]
pub(super) mod ports;
#[path = "native_prefs.rs"]
pub(super) mod prefs;

// Replace an external boundary only in this board's volatile guest image.
fn return_byte(d: &Cpu, vma: u32, value: u8) {
    d.put(vma, 0xe3a0_0000 | u32::from(value)); // mov r0, #value
    d.put(vma + 4, 0xe12f_ff1e); // bx lr
    d.flush_tb();
}

#[derive(Debug, PartialEq)]
enum NativeCall {
    Audio(u32, u32),
    Value(u32, u32, i8, u32),
    SelectDevice(u32, u32),
    Connect(u32, u32),
    Disconnect(u32, u32),
    Delete(u32),
    ClearMemory,
    Isc(u32, u32, u32, Vec<u8>, u32),
    Window(u32, u32, u32, u32),
    Persist(u32, u32, u32),
}

pub(super) fn native_actions(image: &[u8], state: u32, avh_call: u32) -> String {
    use NativeCall::*;
    let b = Board::init(image, state);
    let d = &b.d;
    init_ready_light_fixture(&b, TIERED_CAPS, 0, 25, 46, 46);
    d.write(STS_BASE0, &[1]); // Source OFF
    d.write(STS_BASE0 + 0x1c543, &[1]); // Standard speaker mode
    for vma in [B + STOCK_AUDIO_CMD, B + STOCK_AUDIO_VALUE, WIN_OPEN, DIMMER_PERSIST, PERSIST_OK] {
        return_byte(d, vma, 1);
    }
    return_byte(d, DIMMER_PROFILE, 0);
    b.start();
    b.present(0, true);

    // Substitute a single dequeue result after the private-stack call. The
    // real Task 31 dispatcher still performs every guard and argument check.
    let pending = Cell::new(None::<[u32; 3]>);
    let payload = Cell::new(0);
    let calls = RefCell::new(Vec::new());
    let check = |expected: &[NativeCall]| {
        let actual = calls.take();
        for call in &actual {
            assert!(
                !matches!(call, Audio(61 | 62 | 29 | 30 | 55 | 56, _)),
                "unsafe command during Rear Out, Auto EQ or TA: {call:?}"
            );
        }
        assert_eq!(actual, expected);
    };
    let ms = Cell::new(3100);
    let action = |op, a, arg: i32, expected: &[NativeCall]| {
        pending.set(Some([op, a, arg as u32]));
        b.tick(ms.get());
        ms.set(ms.get() + 20);
        assert!(pending.get().is_none(), "action {op} was not dequeued");
        check(expected);
    };

    let exercise = || {
        // A button can change mute or the active source while the touch
        // action is waiting for Task 31. Do not undo the hardware event.
        return_byte(d, 0x2038_4554, 2); // stock_main_mute, now muted
        action(3, 0, 0, &[]);
        action(3, 1, 0, &[]);
        action(3, 2, 0, &[Audio(5, 0)]);
        d.write(STS_BASE0, &[6]); // Disc has replaced USB
        d.with_code_hook(
            0x2045_fe90, 0x2045_fe90,
            |_| panic!("stale Pioneer shortcut tried to re-select USB"),
            || action(20, 4, 0, &[]),
        );
        d.write(STS_BASE0, &[1]);
        action(10, 0, 0, &[Audio(67, 0)]);
        action(10, 1, 0, &[Audio(68, 0)]);
        action(10, 2, 0, &[]);
        for (addr, blocked, normal) in [
            (MODE_BASE + 0x61b, 3, 0),
            (STS_BASE0, 2, 1),
            (STS_BASE0 + 0x1c543, 2, 1),
            (STS_BASE0 + 0x1c543, 0, 1),
        ] {
            d.write(addr, &[blocked]);
            action(10, 1, 0, &[]);
            d.write(addr, &[normal]);
        }
        d.write(STS_BASE0 + 0x1c4a5, &[1]); // measurement idle
        d.write(STS_BASE0 + 0x1c4a9, &[1]);
        action(11, 1, 0, &[]); // unmeasured
        d.write(STS_BASE0 + 0x1c4a9, &[2]);
        action(11, 1, 0, &[Audio(11, 0)]);
        action(11, 0, 0, &[Audio(12, 0)]);
        action(11, 2, 0, &[]);
        for phase in [2, 3, 4] {
            d.write(STS_BASE0 + 0x1c4a5, &[phase]);
            action(11, 1, 0, &[]);
        }
        d.write(STS_BASE0 + 0x1c4a5, &[1]);

        action(36, 0, -1, &[Persist(0, 6, 1)]);
        return_byte(d, DIMMER_PROFILE, 13);
        action(36, 1, 99, &[Persist(13, 7, 48)]);
        action(36, 2, 24, &[]);
        return_byte(d, DIMMER_PROFILE, 14);
        action(36, 0, 24, &[]);
        return_byte(d, DIMMER_PROFILE, 3);
        for ready in [0, 2] {
            return_byte(d, PERSIST_OK, ready);
            action(36, 1, 24, &[]);
        }
        return_byte(d, PERSIST_OK, 1);

        // AVH_ACT_DAP_SYNC. The fifth ARM argument (callback) is at SP.
        return_byte(d, ISC_SEND, 0);
        d.with_code_hook(
            ISC_SEND,
            ISC_SEND,
            |_| {
                calls.borrow_mut().push(Isc(
                    d.reg(R0),
                    d.reg(R0 + 1),
                    d.reg(R0 + 2),
                    d.bytes(d.reg(R0 + 3), 16),
                    d.get(d.reg(SP)),
                ));
            },
            || {
                let flags = 1 | (5 << 1) | (4 << 4) | (3 << 7) | (1 << 10) | (2 << 11) | (1 << 13);
                d.put(LINUX_VERSION, 820);
                action(40, flags, 150, &[]);
                d.put(LINUX_VERSION, 821);
                for invalid in [6 << 1, 6 << 4, 3 << 11, 3 << 13] {
                    action(40, invalid, 100, &[]);
                }
                for width in [-1, 49, 151, 306] {
                    action(40, flags, width, &[]);
                }
                // Golden DAP1 frames include sequence and CRC16-CCITT LE
                // (crc_hqx over the first 14 bytes with initial value 0xffff).
                let first = [b'D', b'A', b'P', b'1', 1, 5, 4, 3, 0, 1, 2, 150, 1, 0, 0x2a, 0xdc];
                action(40, flags, 150, &[Isc(0, 0xd4, 16, first.to_vec(), 0)]);
                d.put(LINUX_VERSION, 822);
                let second = [b'D', b'A', b'P', b'1', 0, 0, 5, 0, 1, 0, 0, 50, 2, 1, 0x45, 0x7d];
                let flags = (5 << 4) | (1 << 9) | (2 << 13);
                action(40, flags, 50, &[Isc(0, 0xd4, 16, second.to_vec(), 0)]);
                // Standard full-range stereo, both factory high-passes off,
                // TA and Auto EQ off. Exercise the actual controller encoder.
                d.write(STS_BASE0 + 0x1c498, &[1]);
                d.write(STS_BASE0 + 0x1c4a7, &[1]);
                d.write(STS_BASE0 + 0x1c4b0, &[1]);
                d.write(STS_BASE0 + 0x1c4c3, &[1]);
                d.write(STS_BASE0 + 0x1c52e, &[1, 1]);
                let filters = [68,65,80,50,1,128,16,100,7,16,0,88,50,2,121,50];
                action(40, 0x108001, 0x100764, &[Isc(0, 0xd4, 16, filters.to_vec(), 0)]);
                // A late stock crossover edit withdraws just the high-pass.
                d.write(STS_BASE0 + 0x1c52e, &[2]);
                let delay = [68,65,80,50,1,0,0,100,7,16,0,88,50,3,94,160];
                action(40, 0x108001, 0x100764, &[Isc(0, 0xd4, 16, delay.to_vec(), 0)]);
                // Hardware TA removes the remaining software delay as well.
                d.write(STS_BASE0 + 0x1c4b0, &[2]);
                let blocked = [68,65,80,49,1,0,0,0,0,0,0,100,0,4,183,197];
                action(40, 0x108001, 0x100764, &[Isc(0, 0xd4, 16, blocked.to_vec(), 0)]);
                d.write(STS_BASE0 + 0x1c52e, &[1]);
                d.write(STS_BASE0 + 0x1c4b0, &[1]);
                let reset = [68,65,80,49,0,0,0,0,0,0,0,100,0,5,211,186];
                action(40, 0, 100, &[Isc(0, 0xd4, 16, reset.to_vec(), 0)]);
            },
        );

        // Exercise the real UI producer, including a held drag. Only the
        // final release and explicit preset may persist a value.
        if b.s(DIRTY) != 0 {
            b.present(0, true);
        }
        b.tap(3700, 44, 330);
        assert_eq!(b.s(PAGE), 3);
        b.present(1, true);
        b.touch(3900, 0, 450, 247);
        b.touch(3950, 0, 300, 247); // stock held-contact repeat
        check(&[]);
        b.touch(4000, 1, 300, 247);
        check(&[Persist(3, 6, 11)]);
        b.present(0, true);
        b.tap(4200, 746, 42); // Night
        b.present(1, true);
        check(&[]);
        b.tap(4400, 323, 308);
        b.present(0, true);
        check(&[Persist(3, 7, 13)]);
        b.tap(4600, 620, 42); // Day
        b.present(1, true);
        for t in [4800, 5000] {
            b.tap(t, 360, 42); // enter and leave Sunlight
            b.present(0, true);
            b.tick(t + 100);
            check(&[]);
        }
        // The stock direct-value packet has no source field. A delayed
        // adjustment from another input must never modify the new one.
        ms.set(5300);
        d.with_code_hook(
            B + STOCK_AUDIO_VALUE,
            B + STOCK_AUDIO_VALUE,
            |_| {
                let db = d.bytes(d.reg(R0 + 2), 1)[0] as i8;
                calls.borrow_mut().push(Value(d.reg(R0), d.reg(R0 + 1), db, d.reg(R0 + 3)));
            },
            || {
                let level = STS_BASE0 + 0x1c4b2;
                d.write(level, &[0xfc]); // stock signed readback, -4 dB
                d.write(STS_BASE0 + 2, &[3, 3]); // Disc form 3, USB raw 3 -> type 1
                for front in [22, 16, 14, 6, 13] {
                    d.write(STS_BASE0, &[front]);
                    action(7, 4, front.into(), &[Value(6, 1, 4, 0)]);
                    action(7, 1, if front == 22 { 16 } else { 22 }, &[]);
                }
                for front in [0, 1, 2, 7, 34] {
                    d.write(STS_BASE0, &[front]);
                    action(7, 1, front.into(), &[]);
                }
                d.write(STS_BASE0, &[6, 0, 0]);
                action(7, 1, 6, &[]);
                d.write(STS_BASE0, &[16, 0, 0, 8]); // USB raw 8 -> type 3
                action(7, 1, 16, &[]);
                d.write(STS_BASE0, &[22]);
                d.write(level, &[4]);
                action(7, (-4i32) as u32, 22, &[Value(6, 1, -4, 0)]);
                for db in [-5i32, 4, 5] {
                    action(7, db as u32, 22, &[]);
                }
                for invalid in [5, 0xfb, 0x80] {
                    d.write(level, &[invalid]);
                    action(7, 1, 22, &[]);
                }
                d.write(level, &[0]);
                d.write(MODE_BASE + 0x61b, &[3]); // projection
                action(7, 1, 22, &[]);
                d.write(MODE_BASE + 0x61b, &[0]);
                d.write(STS_BASE0, &[1]);
            },
        );
        // Replace only the five stock command boundaries. Use real stock
        // registration and connection getters, including sparse, same-name slots.
        const SELECT: u32 = 0x2036_dac0;
        const DISCONNECT: u32 = 0x2036_def4;
        const CONNECT: u32 = 0x2036_e07c;
        const CLEAR: u32 = 0x2036_e434;
        const DELETE: u32 = 0x2036_ee5c;
        for addr in [SELECT, DISCONNECT, CONNECT, CLEAR, DELETE] {
            return_byte(d, addr, 1);
        }
        let generation = || {
            if b.s(DIRTY) != 0 {
                b.present(0, true);
            }
            ms.set(ms.get() + 1100);
            let t = b.sample_payload(avh_call, 108, super::TELEMETRY_BYTES, ms.get());
            ms.set(ms.get() + 20);
            i32::from(t[BT_GENERATION])
        };
        let second = BT_LIST + 0x80;
        let fifth = BT_LIST + 4 * 0x80;
        d.write(BT_LIST, &[2, 0]);
        for (record, id) in [(second, b"020000000002"), (fifth, b"020000000005")] {
            d.write(record + 0x0d, id);
            d.write(record + 0x2d, b"Phone\0");
        }
        d.with_code_hook(
            SELECT,
            DELETE,
            |pc| {
                let call = match pc {
                    SELECT => SelectDevice(d.reg(R0), d.reg(R0 + 1)),
                    CONNECT => Connect(d.reg(R0), d.reg(R0 + 1)),
                    DISCONNECT => Disconnect(d.reg(R0), d.reg(R0 + 1)),
                    DELETE => Delete(d.reg(R0)),
                    CLEAR => ClearMemory,
                    _ => return,
                };
                calls.borrow_mut().push(call);
            },
            || {
                assert_eq!(generation(), 0); // not ready
                d.write(MODE_BASE + 0x175, &[1]);
                let g = generation();
                assert_ne!(g, 0);
                for op in [14, 24, 25, 26, 27] {
                    let slot = if op == 27 { 0 } else { 2 };
                    action(op, slot, 0, &[]);
                    action(op, slot, g + 256, &[]);
                    action(op, 1, g, &[]); // hole, or nonzero Clear argument
                }
                action(14, 2, g, &[SelectDevice(2, 1)]);
                action(24, 2, g, &[Connect(2, 0), SelectDevice(2, 1)]);
                action(25, 2, g, &[]); // inactive
                d.write(0xa000_9c43, &[0]);
                action(26, 2, g, &[]); // deletion not ready
                d.write(0xa000_9c43, &[1]); // stock_bt_del_ready at 0x2036b45c
                action(26, 2, g, &[Delete(2)]);
                action(27, 0, g, &[ClearMemory]);
                for (address, blocked, normal) in [
                    (MODE_BASE + 0x175, 0, 1),
                    (STS_BASE0 + 0x1c9d2, 2, 0),
                    (MODE_BASE + 0x174, 2, 0),
                    (MODE_BASE + 0x482, 3, 0),
                    (STS_BASE0 + 0x1cf99, 1, 0),
                ] {
                    d.write(address, &[blocked]);
                    action(14, 2, g, &[]);
                    d.write(address, &[normal]);
                }

                // A report alone must rotate the generation for a same-name
                // replacement, before there has been any dispatch to invalidate it.
                d.write(second + 0x0d, b"020000000003");
                let replacement = generation();
                assert_ne!(replacement, 0);
                assert_ne!(replacement, g);
                for (op, slot) in [(14, 2), (24, 2), (26, 2), (27, 0)] {
                    action(op, slot, g, &[]);
                }
                action(24, 2, replacement, &[Connect(2, 0), SelectDevice(2, 1)]);
                // Between reports, a queued delete must catch a replacement
                // itself. Reverting the record cannot revive old consent.
                d.write(second + 0x0d, b"020000000004");
                action(26, 2, replacement, &[]);
                d.write(second + 0x0d, b"020000000003");
                action(27, 0, replacement, &[]);
                let current = generation();
                assert_ne!(current, 0);
                assert_ne!(current, replacement);
                d.write(MODE_BASE + 0x486, &[1]);
                d.write(MODE_BASE + 0x4b5, &[2]);
                action(24, 2, current, &[]); // audio connected while queued
                d.write(STS_BASE0 + 0x1c9d2, &[1]);
                d.write(MODE_BASE + 0x4b3, &[5]);
                let active = generation();
                assert_ne!(active, 0);
                assert_ne!(active, current);
                for slot in [2, 5] {
                    action(24, slot, active, &[]);
                    action(25, slot, active, &[Disconnect(slot, 255)]);
                }
                d.write(STS_BASE0 + 0x1c9d2, &[0]);
                action(25, 5, active, &[]); // HFP went away
                let audio = generation();
                action(25, 2, audio, &[Disconnect(2, 255)]);
                d.write(fifth + 4, &[0; 0x80]);
                d.write(BT_LIST, &[1, 0]);
                action(27, 0, audio, &[]); // another slot disappeared
                let sparse = generation();
                assert_ne!(sparse, audio);
                action(25, 2, sparse, &[Disconnect(2, 255)]);
                d.write(second + 0x0d, &[0; 12]);
                action(25, 2, sparse, &[]);
                assert_eq!(generation(), 0); // name alone cannot identify a phone
            },
        );
        action(8, 0, 0, &[]); // Stale TA menu commands must never dismiss Material.
        assert_eq!(b.s(VISIBLE), 1);
        b.check_stack();
    };
    d.with_code_hook(
        avh_call,
        avh_call + 0x1c,
        |pc| {
            if pc == avh_call {
                let request = d.reg(R0 + 1);
                if d.get(request) == 110 {
                    // TAKE_ACTION
                    payload.set(d.get(request + 16));
                }
            } else if pc == avh_call + 0x1c && payload.get() != 0 {
                let out = payload.replace(0);
                if let Some(words) = pending.take() {
                    for (i, word) in words.into_iter().enumerate() {
                        d.put(out + i as u32 * 4, word);
                    }
                }
            }
        },
        || {
            let cmd = B + STOCK_AUDIO_CMD;
            d.with_code_hook(
                cmd,
                cmd,
                |_| {
                    calls.borrow_mut().push(Audio(d.reg(R0), d.reg(R0 + 1)));
                },
                || {
                    d.with_code_hook(
                        WIN_OPEN,
                        WIN_OPEN,
                        |_| {
                            calls.borrow_mut().push(Window(
                                d.reg(R0),
                                d.reg(R0 + 1),
                                d.reg(R0 + 2),
                                d.reg(R0 + 3),
                            ));
                        },
                        || {
                            d.with_code_hook(
                                DIMMER_PERSIST,
                                DIMMER_PERSIST,
                                |_| {
                                    calls.borrow_mut().push(Persist(
                                        d.reg(R0),
                                        d.reg(R0 + 1),
                                        d.reg(R0 + 2),
                                    ));
                                },
                                exercise,
                            )
                        },
                    )
                },
            )
        },
    );
    "Rear Out 67/68, Auto EQ 11/12, source-bound signed SLA, registration-bound Bluetooth commands, retired TA shortcut, guarded Day/Night writes, no Sunlight persistence and Linux-gated DAP1 frames passed.".into()
}

// A changed telemetry snapshot may repaint Display before the independent
// 250 ms REPORT poll. Present it and run the next idle drain when necessary.
fn display_readback(b: &Board, ms: u32, site: usize) -> Vec<u8> {
    let frame = b.present(site, true);
    b.tick(ms + 17);
    if b.s(DIRTY) != 0 {
        b.present(1 - site, true)
    } else {
        frame
    }
}

pub(super) fn brightness(image: &[u8], state: u32) -> String {
    let pic_adjust_vma = B + STOCK_PIC_ADJUST;
    let light_watch = [
        (LIGHT_CTX, LIGHT_CTX + 255),
        (TIMER_TBL, TIMER_TBL + 30 * 12 - 1),
    ];

    // -------------------------------------------------------------------------
    // Phase 1: Absent / unready brightness service must never write or break UI.
    // -------------------------------------------------------------------------
    {
        let b = Board::init(image, state);
        let ctx_before = b.d.bytes(LIGHT_CTX, 256);
        let tmr_before = b.d.bytes(TIMER_TBL, 30 * 12);
        let mut calls = Vec::<(u32, i32, u32)>::new();
        b.d.with_code_hook(
            pic_adjust_vma,
            pic_adjust_vma,
            |_| calls.push((b.d.reg(R0), b.d.reg(R0 + 1) as i32, b.d.reg(R0 + 2))),
            || {
                b.start();
                b.present(0, true);
                b.tick(3300);
                if b.s(DIRTY) != 0 {
                    b.present(0, true);
                }
                b.tap(3400, 44, 330); // Display page
                b.present(1, true);
                assert_eq!(b.s(PAGE), 3);
                b.tap(3600, 720, 423); // Daylight (Set maximum)
                b.present(0, true);
                b.tap(3800, 146, 247); // Brightness minus
                b.present(1, true);
                let (_, writes) = watch_writes(&b.d, &light_watch, || b.tick(4200));
                assert_eq!(writes, 0, "absent brightness poll wrote to LIGHT_CTX/TIMER_TBL");
            },
        );
        assert!(
            calls.is_empty(),
            "absent brightness service called stock_picture_adjust: {calls:?}"
        );
        assert_eq!(b.d.bytes(LIGHT_CTX, 256), ctx_before, "absent service mutated LIGHT_CTX");
        assert_eq!(b.d.bytes(TIMER_TBL, 30 * 12), tmr_before, "absent service mutated TIMER_TBL");
        assert_eq!(b.s(DISABLED), 0);
        assert_ne!(b.s(FOCUS), 0);
        assert_eq!(b.s(VISIBLE), 1);
    }

    // -------------------------------------------------------------------------
    // At constant live duty, a limit-only REPORT must wait for release and
    // disappear on the next ordinary poll when stock no longer clamps.
    {
        let b = Board::init(image, state);
        init_ready_light_fixture(&b, TIERED_CAPS, 4, 32, 60, 60);
        b.start();
        b.present(0, true);
        b.tick(3300);
        if b.s(DIRTY) != 0 {
            b.present(0, true);
        }
        b.tick(3350); // consume independent display readback
        b.tap(3400, 44, 330);
        let plain = b.present(1, true);
        let rev = b.s(REVISION);
        wr16(&b.d, LIGHT_CTX + 0x0e, 100);
        let (_, writes) = watch_writes(&b.d, &light_watch, || {
            b.touch(3500, 0, 400, 426); // non-interactive part of Daylight row
            b.tick(3800);
            assert_eq!(b.s(DIRTY), 0, "limit report interrupted held contact");
            b.touch(3850, 1, 400, 426);
            assert_eq!(b.s(DIRTY), 1);
            let capped = b.present(0, true);
            assert!(capped != plain);
            b.tick(4150);
            assert_eq!(b.s(DIRTY), 0, "unchanged cap repainted");
            wr16(&b.d, LIGHT_CTX + 0x0e, 60);
            b.tick(4450);
            assert_eq!(b.s(DIRTY), 1);
            assert!(display_readback(&b, 4450, 1) == plain);
        });
        assert_eq!(writes, 0, "thermal reports wrote stock memory");
        assert_eq!(b.s(REVISION), rev);
    }

    // Each preset must reach the real stock function on UP, before a later idle poll.
    {
        let b = Board::init(image, state);
        init_ready_light_fixture(&b, TIERED_CAPS, 0, 25, 46, 46);
        b.start();
        b.present(0, true);
        b.tap(3200, 44, 330);
        assert_eq!(b.s(PAGE), 3);
        b.present(1, true);
        for (i, (step, duty)) in [(6, 9), (13, 22), (25, 46), (37, 70), (48, 100)]
            .into_iter()
            .enumerate()
        {
            let x = 182 + 141 * i as u32;
            let ms = 3400 + 500 * i as u32;
            let mut calls = Vec::new();
            b.d.with_code_hook(
                pic_adjust_vma,
                pic_adjust_vma,
                |_| {
                    calls.push((
                        b.d.reg(R0),
                        b.d.reg(R0 + 1),
                        b.d.reg(R0 + 2),
                        b.d.get(TICK_MS),
                    ))
                },
                || {
                    b.tap(ms, x, 308);
                    b.present(i % 2, true);
                    b.tick(ms + 350);
                },
            );
            assert_eq!(calls, [(4, step, 2, ms + 60)], "preset {step}");
            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x0e), duty);
            if b.s(DIRTY) != 0 {
                b.present(1, true);
            }
        }
    }

    // Phase 2: Integrated brightness lifecycle on a ready stock dimmer fixture.
    // One outer code hook on stock_picture_adjust covers every step with zero
    // blind spots and avoids repeated JIT translation-block flushes.
    // -------------------------------------------------------------------------
    let b = Board::init(image, state);
    init_ready_light_fixture(&b, TIERED_CAPS, 0, 25, 46, 46);

    let calls = RefCell::new(Vec::<(u32, i32, u32)>::new());
    let take_calls = || calls.borrow_mut().drain(..).collect::<Vec<_>>();

    b.d.with_code_hook(
        pic_adjust_vma,
        pic_adjust_vma,
        |_| {
            calls
                .borrow_mut()
                .push((b.d.reg(R0), b.d.reg(R0 + 1) as i32, b.d.reg(R0 + 2)));
        },
        || {
            // 2A. Normal Home acquisition + ordinary polling + entering Display page:
            //     MUST issue zero calls to stock_picture_adjust and zero stock writes.
            let ctx_before = b.d.bytes(LIGHT_CTX, 256);
            let tmr_before = b.d.bytes(TIMER_TBL, 30 * 12);
            b.start();
            b.present(0, true);
            let (_, w1) = watch_writes(&b.d, &light_watch, || {
                b.tick(3300); // > LIGHT_POLL_MS: read-only poll reports actual=46
                b.tick(3600);
            });
            if b.s(DIRTY) != 0 { b.present(0, true); }
            b.tick(3650); // consume independent display readback
            assert_eq!(w1, 0, "read-only Home poll wrote to LIGHT_CTX/TIMER_TBL");
            b.tap(3700, 44, 330); // Enter Display page
            assert_eq!(b.s(PAGE), 3);
            let disp_initial = b.present(1, true);
            let (_, w2) = watch_writes(&b.d, &light_watch, || {
                b.tick(4000); // Another ordinary 250ms poll on Display page
            });
            assert_eq!(w2, 0, "Display page poll wrote to LIGHT_CTX/TIMER_TBL");
            assert!(
                take_calls().is_empty(),
                "initial UI / Display entry must not call stock_picture_adjust"
            );
            assert_eq!(b.d.bytes(LIGHT_CTX, 256), ctx_before);
            assert_eq!(b.d.bytes(TIMER_TBL, 30 * 12), tmr_before);
            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x0e), 46);
            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x02), 46);
            assert_eq!(b.s(DIRTY), 0);

            // 2B. Priority user scenario: stock/user duty is below max (46%) while
            //     session already displays Day step 48. Explicit Daylight press at
            //     (720, 423) MUST deliver bounded max request (4, 48, 2).
            b.tap(4100, 720, 423);
            assert_eq!(
                take_calls(),
                vec![(4, 48, 2)],
                "explicit Daylight press at (720,423) while already Day step 48 must deliver stock_picture_adjust(4, 48, 2)"
            );
            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x0e), 100);
            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x02), 100);
            assert!(rd16s(&b.d, LIGHT_CTX + 0x0a) >= 0, "stock 20ms ramp timer not armed");
            assert_eq!(b.d.get(TIMER_TBL + 4), B + STOCK_CYCLE_DUTY);
            // Actual sub-MCU duty remains independent of the request (still 46).
            assert_eq!(b.d.run(STOCK_BACKLIGHT_DUTY, 0, &[]), 46);
            let disp_after_daylight = b.present(0, true);

            // 2C. Truthful independent readback (46 -> 72 -> 0 -> 72) repaints Display
            //     independently of the request; unchanged readback does not repaint.
            b.d.write(STS_BASE0 + 0xd2, &[72]);
            b.tick(4400);
            assert_eq!(b.s(DIRTY), 1, "Display page must repaint for actual duty 46 -> 72");
            let disp_at_72 = display_readback(&b, 4400, 1);
            assert!(disp_at_72 != disp_after_daylight);
            assert!(disp_at_72 != disp_initial);

            let (_, w_same) = watch_writes(&b.d, &light_watch, || b.tick(4700));
            assert_eq!(w_same, 0);
            assert!(take_calls().is_empty());
            assert_eq!(b.s(DIRTY), 0);

            // Duty 0 (Display Off / black) is valid in readback.
            b.d.write(STS_BASE0 + 0xd2, &[0]);
            b.tick(5000);
            assert_eq!(b.s(DIRTY), 1, "Display page must repaint for valid readback duty 0");
            let disp_at_0 = display_readback(&b, 5000, 0);
            assert!(disp_at_0 != disp_at_72);
            b.d.write(STS_BASE0 + 0xd2, &[72]);
            b.tick(5300);
            assert_eq!(b.s(DIRTY), 1);
            let disp_back_72 = display_readback(&b, 5300, 1);
            assert!(disp_back_72 == disp_at_72);
            assert!(take_calls().is_empty());

            // 2D. Ordinary subsequent polls MUST NOT fight a factory override.
            b.d.write(TIMER_TBL, &[0u8; 30 * 12]);
            wr16(&b.d, LIGHT_CTX + 0x0a, -1);
            assert_eq!(b.d.run(STOCK_PIC_ADJUST, 0, &[4, 18, 2]), 1);
            assert_eq!(take_calls(), vec![(4, 18, 2)]);
            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x0e), 32);
            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x02), 32);
            b.d.write(LIGHT_CTX + 0x00, &[0]);
            wr16(&b.d, LIGHT_CTX + 0x0a, -1);

            let (_, w_override) = watch_writes(&b.d, &light_watch, || {
                b.tick(5600);
                b.tick(5900);
                b.tick(6200);
            });
            assert!(
                take_calls().is_empty(),
                "ordinary subsequent polls fought factory override"
            );
            assert_eq!(w_override, 0);
            if b.s(DIRTY) != 0 {
                display_readback(&b, 6200, 1);
            }
            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x0e), 32);
            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x02), 32);

            // 2E. Thermal clamp preserved on explicit UI brightness edit + live 0x21a160 derate.
            //     Zone 3 -> cap 70%. Minus (146, 247): Day step 48 -> 47 (duty 96 clamped to 70).
            b.d.write(LIGHT_CTX + 0x18, &[3]);
            b.d.write(STS_BASE0 + 0x1c42c, &[4]); // 1-based zone 4 -> index 3 (cap 70)
            b.d.write(TIMER_TBL, &[0u8; 30 * 12]);
            wr16(&b.d, LIGHT_CTX + 0x0a, -1);
            b.tap(6300, 146, 247);
            assert_eq!(take_calls(), vec![(4, 47, 2)]);
            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x0e), 96);
            assert_eq!(
                rd16s(&b.d, LIGHT_CTX + 0x02),
                70,
                "stock thermal cap (70%) must clamp requested 96%"
            );
            b.present(0, true);

            // Real stock 1000ms thermal watch (0x21a160) derates on hotter zone 5 (cap 50%).
            b.d.write(LIGHT_CTX + 0x00, &[0]);
            wr16(&b.d, LIGHT_CTX + 0x0a, -1);
            b.d.write(TIMER_TBL, &[0u8; 30 * 12]);
            b.d.write(STS_BASE0 + 0x1c42c, &[6]); // 1-based zone 6 -> index 5 (cap 50)
            b.d.run(STOCK_THERMAL_WATCH, 0, &[]);
            assert_eq!(rd8(&b.d, LIGHT_CTX + 0x18), 5);
            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x0e), 96);
            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x02), 50);

            let (_, w_therm) = watch_writes(&b.d, &light_watch, || b.tick(6700));
            assert_eq!(w_therm, 0);
            if b.s(DIRTY) != 0 {
                display_readback(&b, 6700, 1);
            }
            assert!(take_calls().is_empty());
            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x02), 50);

            // 2F. Explicit slider edit below thermal cap (x=300, y=247 -> step 11, duty 18)
            //     and explicit Night mode switch (746, 42 -> step 14, duty 24).
            b.d.write(TIMER_TBL, &[0u8; 30 * 12]);
            wr16(&b.d, LIGHT_CTX + 0x0a, -1);
            b.touch(6800, 0, 300, 247);
            b.touch(6860, 1, 300, 247);
            assert_eq!(take_calls(), vec![(4, 11, 2)]);
            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x0e), 18);
            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x02), 18);
            b.present(1, true);

            b.d.write(TIMER_TBL, &[0u8; 30 * 12]);
            wr16(&b.d, LIGHT_CTX + 0x0a, -1);
            b.tap(7000, 746, 42); // Night mode (step 14 -> duty 24)
            assert_eq!(take_calls(), vec![(4, 14, 2)]);
            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x0e), 24);
            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x02), 24);
            b.present(0, true);

            // 2G. No action on camera (ID 17) or popup lost ownership (WM_DEPTH=2).
            let (_, w_cam) = watch_writes(&b.d, &light_watch, || {
                b.d.put(TOP, 17); // Rear camera
                b.tick(7200);
                assert_eq!(b.s(FOCUS), 0);
                assert_eq!(b.s(VISIBLE), 0);
                b.present(1, false);
                b.produce(0, 720, 423);
                b.d.put(TICK_MS, 7250);
                b.forward(0);
                b.tick(7600);
            });
            assert!(take_calls().is_empty(), "camera preemption called stock_picture_adjust");
            assert_eq!(w_cam, 0);
            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x0e), 24);

            // Re-acquire Home (zero stock writes), test lost ownership via popup stack too.
            b.d.write(LIGHT_CTX + 0x18, &[0]);
            b.d.write(STS_BASE0 + 0x1c42c, &[1]); // cool zone 0 (cap 100%)
            b.d.put(TOP, 43);
            let ctx_reacq = b.d.bytes(LIGHT_CTX, 256);
            b.tick(7800);
            b.tick(9800);
            b.present(0, true);
            b.tick(10100); // reports actual duty 72 after release() cleared reported_light
            assert!(take_calls().is_empty(), "re-acquisition after camera wrote brightness");
            assert_eq!(b.d.bytes(LIGHT_CTX, 256), ctx_reacq);
            assert_eq!(b.s(DIRTY), 1);
            b.present(1, true);

            // Explicit Daylight press -> armed & active, then popup lost ownership -> zero writes.
            b.d.write(TIMER_TBL, &[0u8; 30 * 12]);
            wr16(&b.d, LIGHT_CTX + 0x0a, -1);
            b.tap(10200, 720, 423);
            assert_eq!(take_calls(), vec![(4, 48, 2)]);
            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x0e), 100);
            b.present(0, true);

            let (_, w_pop) = watch_writes(&b.d, &light_watch, || {
                b.d.put(WM_DEPTH, 2);
                b.d.put(WM_STACK_BASE + 4, ROOT + 0x100);
                b.tick(10400);
                assert_eq!(b.s(FOCUS), 0);
                assert_eq!(b.s(VISIBLE), 0);
                b.present(1, false);
                b.tick(10700);
            });
            assert!(take_calls().is_empty(), "popup lost ownership called stock_picture_adjust");
            assert_eq!(w_pop, 0);
            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x0e), 100);

            // 2H. Return from popup, explicitly change brightness, then return to
            //     Pioneer while Home still owns display -> restores PIC_LAST_STEP (25 -> 46).
            b.d.put(WM_DEPTH, 1);
            b.d.put(WM_STACK_BASE + 4, 0);
            b.tick(10900);
            b.tick(12900);
            b.present(0, true);
            b.tick(13200);
            assert!(take_calls().is_empty());
            b.present(1, true);

            b.d.write(TIMER_TBL, &[0u8; 30 * 12]);
            wr16(&b.d, LIGHT_CTX + 0x0a, -1);
            b.tap(13400, 146, 247); // Minus: step 48 -> 47 (duty 96), arms active state
            assert_eq!(take_calls(), vec![(4, 47, 2)]);
            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x0e), 96);
            b.present(0, true);

            b.tap(13600, 44, 51); // Home page
            b.present(1, true);
            b.d.write(TIMER_TBL, &[0u8; 30 * 12]);
            wr16(&b.d, LIGHT_CTX + 0x0a, -1);
            b.touch(13800, 0, 545, 42);
            b.touch(13860, 1, 545, 42); // Pioneer return while owner() != 0
            assert_eq!(b.s(DISABLED), 0);
            assert_eq!(b.s(FOCUS), 0);
            assert_eq!(
                take_calls(),
                vec![(4, 25, 2)],
                "Pioneer return while Home owns display must restore stock step 25"
            );
            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x0e), 46);
            assert_eq!(rd16s(&b.d, LIGHT_CTX + 0x02), 46);
        },
    );

    format!(
        "Integrated brightness: absent guard, zero-write entry, five one-shot presets, Daylight (720,423) on Day 48/48, independent readback (46/72/0), no override fight, thermal clamp & 0x21a160 derate, camera/popup no-op, Pioneer restore. Stack {} B, arena {} B.",
        b.check_stack(),
        b.s(PEAK)
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum AudioCall {
    Cmd(u8, u8),
    Value(u8, Vec<u8>, u8),
}

fn query_can_stage(cpu: &Cpu) -> u32 {
    let out_addr = OUT + 0x240;
    cpu.put(out_addr, 0xdead_beef);
    cpu.run(STOCK_AUDIO_CAN_STAGE, 0, &[out_addr]);
    cpu.get(out_addr)
}

fn init_ready_audio_fixture(b: &Board) -> u32 {
    let d = &b.d;
    d.write(STS_SEL, &[0x10]); // STSMNG slot 0 -> STS_BASE0
    // Normal active audio mode so real stock_audio_can_eq (0x4c9784) == 1,
    // stock_audio_can_stage (0x419008) == 1, and stock_audio_level_blocked (0x41eb18) == 0.
    d.write(MODE_BASE + 0x61b, &[2]);
    d.write(STS_BASE0 + 0x1c434, &[1]);
    d.write(STS_BASE0 + 0x1c490, &[0]);
    d.write(STS_BASE0 + 0x1c491, &[0]);
    d.write(STS_BASE0 + 0x1c492, &[0]);
    d.write(STS_BASE0 + 0x1c482, &[0]);
    d.write(STS_BASE0, &[0]);

    // Seed live non-flat Custom1 (11) EQ and live active Subwoofer state
    // including unsupported -18 dB/oct slope (getter 4, wire 3) and non-default
    // 40 Hz cutoff (getter 3, wire 2), Normal phase (1), -4 dB level.
    d.write(STS_BASE0 + 0x1c4c5, &[11]); // EQ Custom1 (Preset A)
    write_stsmng_eq_curve(d, &STOCK_C1);
    d.write(STS_BASE0 + 0x1c543, &[1]); // Standard speaker mode
    d.write(STS_BASE0 + 0x1c4c3, &[2]); // Subwoofer ON
    d.write(STS_BASE0 + 0x1c547, &[3]); // Cutoff 40 Hz (wire 2 -> getter 3)
    d.write(STS_BASE0 + 0x1c546, &[4]); // Slope -18 dB/oct (wire 3 -> getter 4, unsupported in UI)
    d.write(STS_BASE0 + 0x1c545, &[1]); // Phase Normal (1)
    d.write(STS_BASE0 + 0x1c54c, &[(-4i8) as u8]); // Sub level -4 dB

    // Seed live Balance/Fader stage state with out-of-Material-range Fader (+20)
    // and in-range Balance (-4) so OPEN seeds STAGE_UI_FAD_OOR + balance=-4 with
    // zero outbound writes, and an immediate Balance edit preserves live Fader +20.
    d.write(STS_BASE0 + 0x1c48a, &[1]); // stock_stage_ready = 1 (audio-status parsed)
    d.write(STS_BASE0 + 0x1c498, &[1]); // stock_rear_out = 1 (Full/Rear)
    d.write(STS_BASE0 + 0x1c484, &[20u8]); // stock_fader = +20 (Front 20, beyond +/-15)
    d.write(STS_BASE0 + 0x1c485, &[(-4i8) as u8]); // stock_balance = -4 (Left 4, in-range)

    // Mark Task 31's real µITRON TCB as TTS_RUN (1) and point the scheduler
    // ready-queue head (0xa0d9_114c) at UI_TCB so stock ref_tsk(31) and
    // set_flg(5, 0x2000) execute unmodified on Task 31's ring-enqueue path.
    // Event Flag 5's real FLGCB entry is checked directly on every send/no-op.
    wr16(d, b.ui + 12, 1);
    d.put(RTOS_RDQ_HEAD, UI_TCB);
    let flg5_ptn = flg5_ptn_addr(d);
    d.put(flg5_ptn, 0);

    // Clear audio ring buffer and write index.
    d.write(SOUND_RING_IDX, &[0]);
    d.write(SOUND_RING_BASE, &[0u8; 34 * 292]);

    // Verify all 27 real stock audio guard/readback getters against this fixture.
    assert_eq!(d.run(STOCK_AUDIO_CAN_EQ, 0, &[]), 1, "stock_audio_can_eq fixture mismatch");
    assert_eq!(query_can_stage(d), 1, "stock_audio_can_stage fixture mismatch");
    assert_eq!(
        d.run(STOCK_AUDIO_LEVEL_BLOCKED, 0, &[]),
        0,
        "stock_audio_level_blocked fixture mismatch"
    );
    assert_eq!(d.run(STOCK_SPEAKER_MODE, 0, &[]), 1);
    assert_eq!(d.run(STOCK_EQ_PRESET, 0, &[]), 11);
    assert_eq!(d.run(STOCK_SUB_ENABLED, 0, &[]), 2);
    assert_eq!(d.run(STOCK_SUB_LEVEL, 0, &[]) as i32, -4);
    assert_eq!(d.run(STOCK_SUB_CUTOFF, 0, &[]), 3);
    assert_eq!(d.run(STOCK_SUB_SLOPE, 0, &[]), 4);
    assert_eq!(d.run(STOCK_SUB_PHASE, 0, &[]), 1);
    assert_eq!(d.run(STOCK_STAGE_READY, 0, &[]), 1);
    assert_eq!(d.run(STOCK_REAR_OUT, 0, &[]), 1);
    assert_eq!(d.run(STOCK_FADER, 0, &[]) as i32, 20);
    assert_eq!(d.run(STOCK_BALANCE, 0, &[]) as i32, -4);
    for (i, &off) in STOCK_EQ_BANDS.iter().enumerate() {
        assert_eq!(
            d.run(off, 0, &[]) as i32,
            i32::from(STOCK_C1[i]),
            "stock_eq_band_{i} readback mismatch"
        );
    }
    flg5_ptn
}

fn serialize_ring_slot(b: &Board, slot_idx: u8, flg5_ptn: u32) -> (u32, u32, Vec<u8>) {
    // Verify real µITRON set_flg(5, 0x2000) raised Event Flag 5 bit 0x2000, then clear it
    // as stsmng would on wake.
    let ptn = b.d.get(flg5_ptn);
    assert_eq!(
        ptn & AUDIO_FLG_PATTERN,
        AUDIO_FLG_PATTERN,
        "µITRON Event Flag 5 bit 0x2000 not set on ring slot {slot_idx} (flgptn={ptn:#x})"
    );
    b.d.put(flg5_ptn, ptn & !AUDIO_FLG_PATTERN);

    let slot_addr = SOUND_RING_BASE + u32::from(slot_idx) * 292;
    assert_eq!(rd8(&b.d, slot_addr), 8, "expected queue tag 8 in ring slot {slot_idx}");
    b.d.write(AUDIO_WIRE_BUF, &[0u8; 64]);
    b.d.run(STOCK_AUDIO_SERIALIZE, STOCK_SYSCON_SEND, &[slot_addr + 4]);
    let dst = b.d.reg(R0);
    let hdr0 = b.d.reg(R0 + 1);
    let desc_ptr = b.d.reg(R0 + 2);
    let wire_ptr = b.d.get(desc_ptr);
    let wire_len = (b.d.get(desc_ptr + 4) & 0xffff) as usize;
    assert_eq!(wire_ptr, AUDIO_WIRE_BUF + 16);
    let wire = b.d.bytes(wire_ptr, wire_len);
    // Simulate stsmng consuming the ring slot after serialization.
    b.d.write(slot_addr, &[0]);
    (dst, hdr0, wire)
}

#[derive(Clone, Copy)]
enum AudioScope<'a> {
    EqSubStage(&'a Cell<bool>),
    Tone,
}

fn with_audio_monitor<R>(
    b: &Board,
    scope: AudioScope<'_>,
    body: impl FnOnce(&dyn Fn() -> Vec<AudioCall>) -> R,
) -> R {
    let cmd_vma = B + STOCK_AUDIO_CMD;
    let val_vma = B + STOCK_AUDIO_VALUE;
    let calls = RefCell::new(Vec::new());
    let take_calls = || calls.borrow_mut().drain(..).collect::<Vec<_>>();
    b.d.with_code_hook(
        cmd_vma,
        cmd_vma,
        |_| {
            let cmd_id = b.d.reg(R0) as u8;
            let flag = b.d.reg(R0 + 1) as u8;
            // Strict safety invariant: NEVER emit volume, mute, attenuation, SLA, or unknown IDs.
            let permitted = match scope {
                AudioScope::EqSubStage(_) => matches!(cmd_id, 31 | 32 | 46 | 47),
                AudioScope::Tone => matches!(cmd_id, 17..=20 | 58..=60 | 69..=71),
            };
            assert!(
                permitted && flag == 0,
                "FORBIDDEN stock_audio_cmd({cmd_id}, {flag}) emitted"
            );
            calls.borrow_mut().push(AudioCall::Cmd(cmd_id, flag));
        },
        || {
            b.d.with_code_hook(
                val_vma,
                val_vma,
                |_| {
                    let sub_id = b.d.reg(R0) as u8;
                    let len = b.d.reg(R0 + 1) as usize;
                    let ptr = b.d.reg(R0 + 2);
                    let flag = b.d.reg(R0 + 3) as u8;
                    if matches!(scope, AudioScope::Tone) {
                        assert!(
                            sub_id == 7 && len == 1 && flag == 0,
                            "unexpected tone value command ({sub_id}, {len}, {flag})"
                        );
                        let level = rd8(&b.d, ptr);
                        assert!(level <= 6, "invalid bass boost {level}");
                        calls.borrow_mut().push(AudioCall::Value(7, vec![level], 0));
                    } else if sub_id == 0 {
                        assert!(
                            matches!(scope, AudioScope::EqSubStage(allow) if allow.get()),
                            "FORBIDDEN stage stock_audio_value(0, len={len}, flag={flag}) outside explicit stage test"
                        );
                        assert!(
                            len == 2 && flag == 0,
                            "INVALID stage stock_audio_value(0, len={len}, flag={flag}): expected len=2, flag=0"
                        );
                        let payload = b.d.bytes(ptr, len);
                        let wf = payload[0] as i8;
                        let wb = payload[1] as i8;
                        assert!(
                            (-25..=25).contains(&wf) && (-25..=25).contains(&wb),
                            "OUT-OF-RANGE stage payload fader={wf}, balance={wb}"
                        );
                        calls.borrow_mut().push(AudioCall::Value(0, payload, flag));
                    } else {
                        assert!(
                            matches!(sub_id, 1 | 2 | 3) && flag == 0 && len <= 16,
                            "FORBIDDEN stock_audio_value(sub_id={sub_id}, len={len}, flag={flag}) emitted"
                        );
                        let payload = b.d.bytes(ptr, len);
                        calls.borrow_mut().push(AudioCall::Value(sub_id, payload, flag));
                    }
                },
                || body(&take_calls),
            )
        },
    )
}

// The three choices use a two-column grid. Sample the empty strip between the
// label and check mark to verify the selected option independently of its text.
fn check_tone_choice(b: &Board, count: u32, selected: u32) {
    assert_eq!(b.s(PAGE), 4);
    assert_eq!(b.s(DETAIL), 0, "tone choices did not open");
    let fill = |i: u32| {
        let x = 116 + (i % 2) * 360 + 260;
        let y = 124 + (i / 2) * 93;
        b.d.get(b.s(SURFACE) + 4 * (y * 840 + x))
    };
    let background = fill((selected + 1) % count);
    for i in 0..count {
        assert_eq!(fill(i) != background, i == selected, "wrong tone readback at choice {i}");
    }
}

// The receiver denies editing for exactly one idle drain. Both contact
// endpoints see permission, so checking only DOWN and UP misses this case.
fn hold_across_call(b: &Board, ms: u32, x: u32, y: u32) {
    let call = STS_BASE0 + 0x1c492;
    assert_eq!(query_can_stage(&b.d), 1);
    b.touch(ms, 0, x, y);
    let view = || (b.s(SOUND), b.s(REVISION), b.s(super::FRAME), b.s(DIRTY));
    let held = view();
    for (offset, status, allowed) in [(20, 2, 0), (40, 0, 1)] {
        b.d.write(call, &[status]);
        assert_eq!(query_can_stage(&b.d), allowed);
        b.tick(ms + offset);
        assert_eq!(b.s(super::PRESSED), 1);
        assert_eq!(view(), held, "permission sample changed the held view");
    }
    b.touch(ms + 60, 1, x, y);
    assert_eq!(b.s(super::PRESSED), 0);
}

// A separate Home session keeps the stage/EQ ring indices and all their
// existing allow-list checks independent of the tone-only service calls.
fn tone(image: &[u8], state: u32) -> (usize, u32) {
    const BOOST: u32 = STS_BASE0 + 0x1c48c;
    const LOUDNESS: u32 = STS_BASE0 + 0x1c48a;
    const LEVELER: u32 = STS_BASE0 + 0x1c497;
    const RETRIEVER: u32 = STS_BASE0 + 0x1c495;
    const CALL: u32 = STS_BASE0 + 0x1c492;
    let b = Board::init(image, state);
    let d = &b.d;
    let flag = init_ready_audio_fixture(&b);
    d.write(BOOST, &[3]);
    d.write(LOUDNESS, &[2, 2]); // On, Mid
    d.write(LEVELER, &[2]); // Mode 1
    d.write(RETRIEVER, &[3]); // Mode 2
    let live = || {
        [STOCK_BASS_BOOST, STOCK_STAGE_READY, STOCK_LOUDNESS_LEVEL, STOCK_AUTO_LEVEL, STOCK_RETRIEVER]
            .map(|off| d.run(off, 0, &[]))
    };
    assert_eq!(live(), [3, 2, 2, 2, 3]);
    assert_eq!(query_can_stage(d), 1);

    let ring = [
        (SOUND_RING_IDX, SOUND_RING_IDX),
        (SOUND_RING_BASE, SOUND_RING_BASE + 34 * 292 - 1),
    ];
    let present = || {
        if b.s(DIRTY) != 0 {
            b.present(0, true);
        }
    };
    with_audio_monitor(&b, AudioScope::Tone, |take_calls| {
        let quiet = |label: &str, action: &dyn Fn()| {
            let (_, writes) = watch_writes(d, &ring, action);
            assert_eq!(writes, 0, "{label}: audio ring modified");
            assert_eq!(d.get(flag), 0, "{label}: audio event raised");
            let calls = take_calls();
            assert!(calls.is_empty(), "{label}: unsolicited audio calls {calls:?}");
        };
        let poll = |ms| {
            b.tick(ms);
            present();
        };
        let send = |ms, x, y, slot: u8, expected: AudioCall, wire: &[u8]| {
            assert_eq!(rd8(d, SOUND_RING_IDX), slot);
            let before = live();
            quiet("tone DOWN", &|| b.touch(ms, 0, x, y));
            b.touch(ms + 60, 1, x, y);
            assert_eq!(take_calls(), [expected], "tone tap ({x},{y}) at {ms}");
            assert_eq!(rd8(d, SOUND_RING_IDX), slot + 1);
            let header = if wire.len() == 3 { 2 } else { 1 };
            assert_eq!(serialize_ring_slot(&b, slot, flag), (0x8000, header, wire.to_vec()));
            assert_eq!(live(), before, "request modified live stock feedback");
            assert_eq!(b.s(DETAIL), 3, "expected Bass, loudness & tone");
            quiet("tone presentation", &present);
        };

        quiet("tone seed and navigation", &|| {
            b.start();
            present();
            poll(3200);
            for (ms, x, y) in [(3400, 44, 423), (3600, 284, 116), (3800, 284, 222)] {
                b.tap(ms, x, y);
                present();
            }
            assert_eq!((b.s(PAGE), b.s(DETAIL)), (4, 3));
            poll(4000);
        });
        quiet("Boost held across call", &|| {
            let before = b.s(SOUND);
            hold_across_call(&b, 4020, 706, 112);
            let calls = take_calls();
            assert!(calls.is_empty(), "Boost held across call sent {calls:?}");
            assert_eq!(b.s(SOUND), before);
            present();
            poll(4140);
        });
        // A relative nudge proves the UI started at stock +3, not its default 0.
        send(4200, 706, 112, 0, AudioCall::Value(7, vec![4], 0), &[0x90, 7, 4]);
        d.write(BOOST, &[4]);

        // Check both the live selection and the actual stock command, including
        // Retriever's reversed IDs and non-sequential serialization.
        for (slot, y, count, selected, x, cy, cmd, byte, feedback, value) in [
            (1, 180, 4, 2, 644, 217, 20, 0x38, LOUDNESS + 1, 3), // Mid -> High
            (2, 248, 3, 1, 284, 217, 71, 0xec, LEVELER, 3), // Mode 1 -> Mode 2
            (3, 316, 3, 2, 644, 124, 59, 0xe3, RETRIEVER, 2), // Mode 2 -> Mode 1
        ] {
            let ms = 4000 + 600 * u32::from(slot);
            quiet("tone choice entry", &|| {
                poll(ms - 200);
                b.tap(ms, 400, y);
                present();
                check_tone_choice(&b, count, selected);
                if slot == 1 {
                    let before = b.s(SOUND);
                    hold_across_call(&b, ms + 80, x, cy);
                    assert_eq!(b.s(SOUND), before);
                    present();
                    poll(ms + 160);
                    check_tone_choice(&b, count, selected);
                }
            });
            send(ms + 200, x, cy, slot, AudioCall::Cmd(cmd, 0), &[0x90, byte]);
            d.write(feedback, &[value]);
        }
        assert_eq!(live(), [4, 2, 3, 3, 2]);
        quiet("preamp and unchanged selection", &|| {
            poll(6200);
            b.touch(6400, 0, 300, 384); // Preamp minus, local or disabled
            b.touch(6460, 1, 300, 384);
            present();
            b.tap(6600, 400, 316);
            present();
            check_tone_choice(&b, 3, 1);
            b.tap(6800, 644, 124); // Select current Retriever Mode 1 again
            present();
            assert_eq!(b.s(DETAIL), 3);
            poll(7000);
        });

        // Permission disappears between DOWN and UP. The pending +5 must be
        // discarded, and the next nudge must start from new receiver feedback.
        quiet("denied tone edit and recovery", &|| {
            b.touch(7200, 0, 706, 112);
            d.write(CALL, &[2]);
            assert_eq!(query_can_stage(d), 0);
            b.touch(7260, 1, 706, 112);
            present();
            poll(7400);
            d.write(BOOST, &[1]);
            d.write(CALL, &[0]);
            assert_eq!(query_can_stage(d), 1);
            poll(7600);
            poll(8000);
        });
        send(8200, 706, 112, 4, AudioCall::Value(7, vec![2], 0), &[0x90, 7, 2]);
        d.write(BOOST, &[2]);

        // Hold the next ring slot busy beyond the 4 s deadline, then free it.
        // The timed-out edit must never replay on a later idle tick or exit.
        let next = SOUND_RING_BASE + 5 * 292;
        quiet("expired tone edit", &|| {
            poll(8400);
            d.write(next, &[8]);
            b.tap(8600, 706, 112);
            present();
            poll(8800);
            poll(12700);
            assert_eq!(rd8(d, next), 8);
            d.write(next, &[0]);
            poll(12900);
            poll(13300);
            b.tap(13500, 132, 39);
            present();
            assert_eq!(b.s(DETAIL), 0);
            poll(13800);
        });
        assert_eq!(rd8(d, SOUND_RING_IDX), 5);
        assert_eq!(live(), [2, 2, 3, 3, 2]);
        assert_eq!(b.s(DISABLED), 0);

        // The same transient denial must leave ordinary navigation intact.
        quiet("navigation held across call", &|| {
            hold_across_call(&b, 14000, 284, 222);
            present();
            assert_eq!(b.s(DETAIL), 3);
        });
        // Feedback for the preceding nudge arrives while the next is held.
        // This is a successful acknowledgement with uninterrupted permission.
        send(14200, 706, 112, 5, AudioCall::Value(7, vec![3], 0), &[0x90, 7, 3]);
        quiet("Boost acknowledgement while held", &|| {
            b.touch(14400, 0, 706, 112);
            d.write(BOOST, &[3]);
            b.tick(14420);
            assert_eq!(b.s(super::PRESSED), 1);
            assert_eq!(query_can_stage(d), 1);
        });
        b.touch(14460, 1, 706, 112);
        assert_eq!(take_calls(), [AudioCall::Value(7, vec![4], 0)], "Boost after ACK");
        assert_eq!(rd8(d, SOUND_RING_IDX), 7);
        assert_eq!(serialize_ring_slot(&b, 6, flag), (0x8000, 2, vec![0x90, 7, 4]));
        quiet("Boost settled", &|| {
            d.write(BOOST, &[4]);
            present();
            poll(14600);
        });
        assert_eq!(live(), [4, 2, 3, 3, 2]);
        assert_eq!(b.s(DISABLED), 0);
    });
    (b.check_stack(), b.s(PEAK))
}

// Leave Sub On unacknowledged so a rejected Stage edit cannot rely on a
// later stock seed repairing the Material model before the next contact.
fn deferred_stage(image: &[u8], state: u32) -> (usize, u32) {
    let b = Board::init(image, state);
    let d = &b.d;
    let flag = init_ready_audio_fixture(&b);
    d.write(STS_BASE0 + 0x1c4c3, &[1]); // Sub Off
    let allow = Cell::new(false);
    let present = || {
        if b.s(DIRTY) != 0 {
            b.present(0, true);
        }
    };
    let ring = [
        (SOUND_RING_IDX, SOUND_RING_IDX),
        (SOUND_RING_BASE, SOUND_RING_BASE + 34 * 292 - 1),
    ];
    with_audio_monitor(&b, AudioScope::EqSubStage(&allow), |take_calls| {
        b.start();
        present();
        b.tap(3200, 44, 237);
        present();
        b.tap(3400, 297, 42);
        assert_eq!(take_calls(), [AudioCall::Cmd(31, 0)]);
        assert_eq!(serialize_ring_slot(&b, 0, flag), (0x8000, 1, vec![0x90, 0xb2]));
        present();

        for (ms, x, y) in [(3600, 44, 423), (3800, 284, 116), (4000, 644, 126)] {
            b.tap(ms, x, y);
            present();
        }
        assert_eq!((b.s(PAGE), b.s(DETAIL)), (4, 2));
        let before = (b.s(REVISION), b.s(SOUND));
        let (_, writes) = watch_writes(d, &ring, || {
            hold_across_call(&b, 4200, 706, 112);
            present();
            b.tick(4300);
        });
        assert_eq!(writes, 0);
        assert!(take_calls().is_empty());
        assert_eq!(d.get(flag), 0);
        assert_eq!(d.run(STOCK_SUB_ENABLED, 0, &[]), 1);
        assert_eq!(d.run(STOCK_BALANCE, 0, &[]) as i32, -4);
        let after = (b.s(REVISION), b.s(SOUND));
        allow.set(true);
        b.tap(4400, 706, 112);
        allow.set(false);
        assert_eq!(
            take_calls(),
            [AudioCall::Value(0, vec![20, (-3i8) as u8], 0)],
            "fresh Balance + must start at -4 while Sub On awaits feedback ({before:?} -> {after:?})"
        );
        assert_eq!(after, before, "blocked Balance edit changed the model");
        assert_eq!(serialize_ring_slot(&b, 1, flag), (0x8000, 2, vec![0x90, 0, 20, (-3i8) as u8]));
        present();
        d.write(STS_BASE0 + 0x1c485, &[(-3i8) as u8]);

        // Permission can first disappear on the drain delivering UP.
        let before = (b.s(REVISION), b.s(SOUND));
        let (_, writes) = watch_writes(d, &ring, || {
            b.touch(4600, 0, 706, 112);
            d.write(STS_BASE0 + 0x1c492, &[2]);
            assert_eq!(query_can_stage(d), 0);
            b.touch(4660, 1, 706, 112);
            assert_eq!((b.s(REVISION), b.s(SOUND)), before);
            present();
            d.write(STS_BASE0 + 0x1c492, &[0]);
            d.write(STS_BASE0 + 0x1c4c3, &[2]); // Finally acknowledge Sub On.
            b.tick(4800);
            present();
            b.tick(5000);
        });
        assert_eq!(writes, 0);
        assert!(take_calls().is_empty());
        assert_eq!(rd8(d, SOUND_RING_IDX), 2);
        assert_eq!(d.get(flag), 0);
        assert_eq!(b.s(DISABLED), 0);
    });
    (b.check_stack(), b.s(PEAK))
}

pub(super) fn sound(image: &[u8], state: u32) -> String {
    let ring_watch = [
        (SOUND_RING_IDX, SOUND_RING_IDX),
        (SOUND_RING_BASE, SOUND_RING_BASE + 34 * 292 - 1),
    ];

    // -------------------------------------------------------------------------
    // Phase 1: Absent / unready audio service (default zeroed STSMNG) must emit
    //          zero stock audio commands even after real EQ, Sub & Stage edits.
    // -------------------------------------------------------------------------
    {
        let b = Board::init(image, state);
        let flg5_ptn = flg5_ptn_addr(&b.d);
        b.d.put(flg5_ptn, 0);
        assert_eq!(b.d.run(STOCK_STAGE_READY, 0, &[]), 0);
        assert_eq!(b.d.run(STOCK_REAR_OUT, 0, &[]), 0);
        let ring_before = b.d.bytes(SOUND_RING_BASE, 34 * 292);
        let allow_stage = Cell::new(false);
        with_audio_monitor(&b, AudioScope::EqSubStage(&allow_stage), |take_calls| {
            b.start();
            b.present(0, true);
            b.tap(3200, 44, 144); // EQ page
            b.present(1, true);
            b.touch(3300, 0, 128, 141);
            b.touch(3340, 0, 128, 110);
            b.touch(3380, 1, 128, 110); // Edit band 0
            b.present(0, true);
            b.tap(3500, 44, 237); // Subwoofer page
            b.present(1, true);
            b.tap(3600, 297, 42); // Toggle Sub ON
            b.present(0, true);
            b.tap(3700, 44, 423); // Settings
            b.present(1, true);
            b.tap(3800, 284, 116); // Sound (group 0)
            b.present(0, true);
            b.tap(3900, 644, 126); // Fader & balance (sec 1)
            b.present(1, true);
            // Unready stage row is truthfully blocked in UI ("Waiting for unit"),
            // so touch without asserting DIRTY==1 and confirm zero outbound writes.
            b.touch(4000, 0, 706, 112); // Balance '+'
            b.touch(4060, 1, 706, 112);
            if b.s(DIRTY) != 0 {
                b.present(0, true);
            }
            let (_, writes) = watch_writes(&b.d, &ring_watch, || {
                for ms in [4100u32, 4200, 4400, 5400, 8200] {
                    b.tick(ms);
                }
            });
            assert_eq!(writes, 0, "absent audio service poll wrote to audio ring buffer");
            let emitted = take_calls();
            assert!(emitted.is_empty(), "absent audio service emitted commands: {emitted:?}");
        });
        assert_eq!(rd8(&b.d, SOUND_RING_IDX), 0);
        assert_eq!(b.d.bytes(SOUND_RING_BASE, 34 * 292), ring_before);
        assert_eq!(b.d.get(flg5_ptn), 0, "absent audio service raised Event Flag 5");
        assert_eq!(b.s(DISABLED), 0);
    }

    // -------------------------------------------------------------------------
    // Phase 2: Ready stock audio fixture with live non-flat Custom1, Subwoofer,
    //          and out-of-range (+/-20) Balance/Fader stage readback, continuous
    //          strict allow-list monitor (stage disallowed globally except inside
    //          explicit stage actions), and Event Flag 5 verification.
    // -------------------------------------------------------------------------
    let b = Board::init(image, state);
    let flg5_ptn = init_ready_audio_fixture(&b);
    let allow_stage = Cell::new(false);
    let next_site = Cell::new(0usize);
    let present_now = |board: &Board| {
        let s = next_site.get();
        next_site.set(s ^ 1);
        board.present(s, true);
    };
    let present_if_dirty = |board: &Board| {
        if board.s(DIRTY) != 0 {
            let s = next_site.get();
            next_site.set(s ^ 1);
            board.present(s, true);
        }
    };

    with_audio_monitor(&b, AudioScope::EqSubStage(&allow_stage), |take_calls| {
        // 2A. Initial Home acquisition + live seeding on visibility + browsing EQ
        //     and Subwoofer: MUST emit zero stock audio commands and keep flag 5 clear.
        let ring_before = b.d.bytes(SOUND_RING_BASE, 34 * 292);
        b.start();
        present_now(&b);
        let (_, w1) = watch_writes(&b.d, &ring_watch, || {
            b.tick(3200);
            b.tick(3500);
        });
        assert_eq!(w1, 0);
        present_if_dirty(&b);
        b.tap(3600, 44, 144); // EQ page
        present_now(&b);
        b.tick(3900);
        present_if_dirty(&b);
        b.tap(4000, 44, 237); // Subwoofer page
        present_now(&b);
        let (_, w2) = watch_writes(&b.d, &ring_watch, || b.tick(4300));
        assert_eq!(w2, 0);
        present_if_dirty(&b);
        b.tap(4400, 44, 144); // Back to EQ page
        present_now(&b);
        let init_calls = take_calls();
        assert!(
            init_calls.is_empty(),
            "initial UI entry / live readback seed must not emit stock audio commands, saw: {init_calls:?}"
        );
        assert_eq!(rd8(&b.d, SOUND_RING_IDX), 0);
        assert_eq!(b.d.bytes(SOUND_RING_BASE, 34 * 292), ring_before);
        assert_eq!(b.d.get(flg5_ptn), 0);

        // 2B. Single-band EQ edit on seeded non-flat Custom1: MUST preserve all 12
        //     untouched live bands at the normal Pioneer wire boundary (0x2f56f4->0x225f08).
        let rev_before = b.s(REVISION);
        let sound_before = b.s(SOUND);
        b.touch(4600, 0, 128, 170);
        b.touch(4640, 0, 128, 120);
        b.touch(4680, 1, 128, 120); // Edit ONLY band 0 (50 Hz) upward
        assert_ne!(b.s(REVISION), rev_before);
        assert_ne!(b.s(SOUND), sound_before);
        let eq_c1_calls = take_calls();
        assert_eq!(
            eq_c1_calls.len(),
            1,
            "single-band edit on active Custom1 must send only GEQ value, got {eq_c1_calls:?}"
        );
        let AudioCall::Value(1, ref geq_c1, 0) = eq_c1_calls[0] else {
            panic!("expected 13-band GEQ value call on active Custom1, got {eq_c1_calls:?}");
        };
        assert_eq!(geq_c1.len(), 14);
        assert_eq!(rd8(&b.d, SOUND_RING_IDX), 1);
        let (dst, hdr0, wire_c1) = serialize_ring_slot(&b, 0, flg5_ptn);
        assert_eq!((dst, hdr0), (0x8000, 2));
        assert_eq!(wire_c1.len(), 16);
        assert_eq!(&wire_c1[0..2], &[0x90, 0x01]);
        let new_b0 = wire_c1[2] as i8;
        assert!(
            new_b0 != STOCK_C1[0] && (-12..=12).contains(&new_b0) && new_b0 % 2 == 0,
            "band 0 did not change cleanly from {} dB: got {new_b0} dB",
            STOCK_C1[0]
        );
        for i in 1..13 {
            assert_eq!(
                wire_c1[2 + i] as i8,
                STOCK_C1[i],
                "single-band EQ edit clobbered untouched band {i} (expected live {} dB, got {} dB)",
                STOCK_C1[i],
                wire_c1[2 + i] as i8
            );
        }
        assert_eq!(wire_c1[15], 0, "expected edited band index 0");
        // Reflect accepted band 0 gain in live STSMNG.
        let mut updated_c1 = STOCK_C1;
        updated_c1[0] = new_b0;
        write_stsmng_eq_curve(&b.d, &updated_c1);
        present_now(&b);

        // 2C. Pure Preset A -> B slot switch: MUST send ONLY cmd 47 (no curve, no
        //     subwoofer commands), reseed from live Custom2 readback, and preserve all
        //     12 untouched Custom2 bands on a subsequent single-band edit.
        b.tap(4900, 622, 42); // Preset B on EQ page
        assert_eq!(
            take_calls(),
            vec![AudioCall::Cmd(47, 0)],
            "pure Preset A->B switch must send ONLY cmd 47"
        );
        assert_eq!(rd8(&b.d, SOUND_RING_IDX), 2);
        assert_eq!(serialize_ring_slot(&b, 1, flg5_ptn), (0x8000, 1, vec![0x90, 0xce]));
        present_now(&b);

        // Before stock confirms Custom2, pacing tick must emit nothing.
        b.tick(5060);
        let premature = take_calls();
        assert!(
            premature.is_empty(),
            "A->B switch emitted premature follow-up: {premature:?}"
        );
        assert_eq!(b.d.get(flg5_ptn), 0);

        // Stock switches to Custom2 (12) and publishes live non-flat STOCK_C2 curve.
        b.d.write(STS_BASE0 + 0x1c4c5, &[12]);
        write_stsmng_eq_curve(&b.d, &STOCK_C2);
        b.tick(5200);
        b.tick(5500);
        present_if_dirty(&b);
        let reseed_c2 = take_calls();
        assert!(
            reseed_c2.is_empty(),
            "Custom2 live readback reseed must not push curve or sub commands, saw: {reseed_c2:?}"
        );
        assert_eq!(b.d.get(flg5_ptn), 0);

        // Edit ONLY band 1 (80 Hz, x=182) on Custom2 -> all 12 other Custom2 bands preserved.
        b.touch(5600, 0, 182, 110);
        b.touch(5640, 0, 182, 150);
        b.touch(5680, 1, 182, 150);
        let eq_c2_calls = take_calls();
        assert_eq!(
            eq_c2_calls.len(),
            1,
            "single-band edit on active Custom2 must send only GEQ value, got {eq_c2_calls:?}"
        );
        assert_eq!(rd8(&b.d, SOUND_RING_IDX), 3);
        let (dst, hdr0, wire_c2) = serialize_ring_slot(&b, 2, flg5_ptn);
        assert_eq!((dst, hdr0), (0x8000, 2));
        assert_eq!(&wire_c2[0..2], &[0x90, 0x01]);
        let new_b1 = wire_c2[3] as i8;
        assert!(
            new_b1 != STOCK_C2[1] && (-12..=12).contains(&new_b1) && new_b1 % 2 == 0,
            "Custom2 band 1 did not change cleanly from {} dB: got {new_b1} dB",
            STOCK_C2[1]
        );
        for i in 0..13 {
            if i == 1 {
                continue;
            }
            assert_eq!(
                wire_c2[2 + i] as i8,
                STOCK_C2[i],
                "Custom2 single-band edit clobbered untouched band {i} (expected live {} dB, got {} dB)",
                STOCK_C2[i],
                wire_c2[2 + i] as i8
            );
        }
        assert_eq!(wire_c2[15], 1, "expected edited band index 1");
        let mut updated_c2 = STOCK_C2;
        updated_c2[1] = new_b1;
        write_stsmng_eq_curve(&b.d, &updated_c2);
        present_now(&b);

        // Pure Preset B -> A switch sends ONLY cmd 46, no curve/sub commands.
        b.tap(5900, 566, 42); // Preset A on EQ page
        assert_eq!(
            take_calls(),
            vec![AudioCall::Cmd(46, 0)],
            "pure Preset B->A switch must send ONLY cmd 46"
        );
        assert_eq!(rd8(&b.d, SOUND_RING_IDX), 4);
        assert_eq!(serialize_ring_slot(&b, 3, flg5_ptn), (0x8000, 1, vec![0x90, 0xcd]));
        present_now(&b);
        b.d.write(STS_BASE0 + 0x1c4c5, &[11]);
        write_stsmng_eq_curve(&b.d, &updated_c1);
        b.tick(6100);
        b.tick(6400);
        present_if_dirty(&b);
        assert!(take_calls().is_empty());

        // 2D. Subwoofer page:
        //     - A/B switch emits ONLY preset cmd 47 (NO global subwoofer commands).
        //     - Cutoff-only edit preserves unsupported stock slope (-18 dB/oct = wire 3).
        //     - Slope-only edit preserves original live cutoff (50 Hz = wire 3).
        //     - Bounded Phase, fresh-feedback Level, Sub Off/On, Network ch=5.
        b.tap(6500, 44, 237); // Subwoofer page
        assert_eq!(b.s(PAGE), 2);
        present_now(&b);
        assert!(take_calls().is_empty());

        // Preset A -> B on Subwoofer page (688, 42): MUST NOT emit any subwoofer commands.
        b.tap(6700, 688, 42);
        assert_eq!(
            take_calls(),
            vec![AudioCall::Cmd(47, 0)],
            "A/B switch on Subwoofer page must send ONLY cmd 47 and NO global sub commands"
        );
        assert_eq!(rd8(&b.d, SOUND_RING_IDX), 5);
        assert_eq!(serialize_ring_slot(&b, 4, flg5_ptn), (0x8000, 1, vec![0x90, 0xce]));
        present_now(&b);
        b.d.write(STS_BASE0 + 0x1c4c5, &[12]);
        write_stsmng_eq_curve(&b.d, &updated_c2);
        b.tick(6900);
        b.tick(7200);
        present_if_dirty(&b);
        assert!(take_calls().is_empty());

        // Cutoff-only edit (live cutoff getter 3 = wire 2 = 40 Hz, live unsupported
        // slope getter 4 = wire 3 = -18 dB/oct): tap Crossover '+' -> wire cutoff 3 (50 Hz),
        // MUST preserve unsupported slope wire 3 (-18 dB/oct) -> byte 0x63!
        b.tap(7400, 676, 124); // Cutoff '+'
        assert_eq!(
            take_calls(),
            vec![AudioCall::Value(2, vec![2, 0, 3 | (3 << 5)], 0)],
            "cutoff-only edit must preserve unsupported live -18 dB/oct slope (wire 3)"
        );
        assert_eq!(rd8(&b.d, SOUND_RING_IDX), 6);
        assert_eq!(
            serialize_ring_slot(&b, 5, flg5_ptn),
            (0x8000, 2, vec![0x90, 0x02, 2, 0, 0x63])
        );
        b.d.write(STS_BASE0 + 0x1c547, &[4]); // Live cutoff now 50 Hz (wire 3 -> getter 4)
        present_now(&b);

        // Slope-only edit via Settings -> Speaker setup -> Crossover filters ->
        // Sub low-pass slope -> 12 dB/oct (wire slope 2): MUST preserve original live
        // cutoff wire 3 (50 Hz) -> byte 0x43!
        b.tap(7600, 44, 423); // Settings
        present_now(&b);
        b.tap(7800, 284, 193); // Speaker setup (group 2)
        present_now(&b);
        b.tap(8000, 644, 270); // Crossover filters (sec 5)
        present_now(&b);
        b.tap(8200, 400, 316); // Sub low-pass slope (lp_order, row 3)
        present_now(&b);
        assert!(take_calls().is_empty(), "navigating to lp_order emitted audio commands");
        b.tap(8400, 284, 124); // Choose 12 dB/oct (wire slope 2)
        assert_eq!(
            take_calls(),
            vec![AudioCall::Value(2, vec![2, 0, 3 | (2 << 5)], 0)],
            "slope-only edit must preserve live cutoff (wire 3 = 50 Hz) with new slope 2 (-12 dB/oct)"
        );
        assert_eq!(rd8(&b.d, SOUND_RING_IDX), 7);
        assert_eq!(
            serialize_ring_slot(&b, 6, flg5_ptn),
            (0x8000, 2, vec![0x90, 0x02, 2, 0, 0x43])
        );
        b.d.write(STS_BASE0 + 0x1c546, &[3]); // Live slope now -12 dB/oct (wire 2 -> getter 3)
        present_now(&b);

        // Return to Subwoofer page for Phase, Level (fresh-feedback gate), Sub Off/On, Network ch=5.
        b.tap(8600, 44, 237);
        assert_eq!(b.s(PAGE), 2);
        present_now(&b);

        // Phase toggle (Normal -> Reverse: ch=2, param=3, val=1).
        b.tap(8800, 184, 432);
        assert_eq!(take_calls(), vec![AudioCall::Value(2, vec![2, 3, 1], 0)]);
        assert_eq!(rd8(&b.d, SOUND_RING_IDX), 8);
        assert_eq!(
            serialize_ring_slot(&b, 7, flg5_ptn),
            (0x8000, 2, vec![0x90, 0x02, 2, 3, 1])
        );
        b.d.write(STS_BASE0 + 0x1c545, &[2]); // Stock confirms Reverse
        present_now(&b);

        // Subwoofer Level +1 dB twice with fresh-feedback gate (-4 -> -3 -> -2 dB):
        b.tap(9000, 676, 200); // Level '+' (-4 -> -3 dB)
        assert_eq!(take_calls(), vec![AudioCall::Value(3, vec![1, 0, 9], 0)]);
        assert_eq!(rd8(&b.d, SOUND_RING_IDX), 9);
        assert_eq!(
            serialize_ring_slot(&b, 8, flg5_ptn),
            (0x8000, 2, vec![0x90, 0x03, 1, 0, 9])
        );
        present_now(&b);

        // Second Level '+' (-3 -> -2 dB) while stock readback is STILL stale at -4:
        // fresh-feedback gate MUST block sending step 2 until readback moves -4 -> -3.
        b.tap(9200, 676, 200);
        present_now(&b);
        b.tick(9360);
        b.tick(9520);
        assert!(
            take_calls().is_empty(),
            "stale stock_sub_level readback must block second relative step"
        );
        assert_eq!(b.d.get(flg5_ptn), 0);

        // Deliver fresh readback (-3 dB) -> step 2 emitted cleanly.
        b.d.write(STS_BASE0 + 0x1c54c, &[(-3i8) as u8]);
        b.tick(9620);
        assert_eq!(take_calls(), vec![AudioCall::Value(3, vec![1, 0, 9], 0)]);
        assert_eq!(rd8(&b.d, SOUND_RING_IDX), 10);
        assert_eq!(
            serialize_ring_slot(&b, 9, flg5_ptn),
            (0x8000, 2, vec![0x90, 0x03, 1, 0, 9])
        );
        b.d.write(STS_BASE0 + 0x1c54c, &[(-2i8) as u8]); // Stock confirms -2 dB
        b.tick(9720);
        assert!(take_calls().is_empty());

        // Turn Subwoofer OFF -> cmd 32 (0xb3).
        b.tap(9900, 297, 42);
        assert_eq!(take_calls(), vec![AudioCall::Cmd(32, 0)]);
        assert_eq!(rd8(&b.d, SOUND_RING_IDX), 11);
        assert_eq!(serialize_ring_slot(&b, 10, flg5_ptn), (0x8000, 1, vec![0x90, 0xb3]));
        b.d.write(STS_BASE0 + 0x1c4c3, &[1]); // Stock confirms Subwoofer OFF
        present_now(&b);

        // Switch to Network speaker mode (mode=2 -> ch=5) and verify bounded routing.
        b.d.write(STS_BASE0 + 0x1c543, &[2]);
        assert_eq!(b.d.run(STOCK_SPEAKER_MODE, 0, &[]), 2);
        b.tap(10100, 297, 42); // Sub ON
        assert_eq!(take_calls(), vec![AudioCall::Cmd(31, 0)]);
        assert_eq!(rd8(&b.d, SOUND_RING_IDX), 12);
        assert_eq!(serialize_ring_slot(&b, 11, flg5_ptn), (0x8000, 1, vec![0x90, 0xb2]));
        b.d.write(STS_BASE0 + 0x1c4c3, &[2]);
        present_now(&b);
        b.tick(10260);
        assert!(take_calls().is_empty());

        // Cutoff '-' in Network mode (wire 3 -> 2 = 40 Hz; live slope getter 3 = wire 2 -> 0x42).
        b.tap(10400, 260, 124);
        assert_eq!(take_calls(), vec![AudioCall::Value(2, vec![5, 0, 2 | (2 << 5)], 0)]);
        assert_eq!(rd8(&b.d, SOUND_RING_IDX), 13);
        assert_eq!(
            serialize_ring_slot(&b, 12, flg5_ptn),
            (0x8000, 2, vec![0x90, 0x02, 5, 0, 0x42])
        );
        present_now(&b);

        // 2E. Stock Balance / Fader Stage routing via real ARM UI taps:
        //     Settings -> Sound -> Fader & balance.
        //     Stage calls (sub_id=0) remain globally forbidden outside explicit
        //     permitted edits below.
        b.d.write(STS_BASE0 + 0x1c543, &[1]); // Restore Standard speaker mode
        b.d.write(STS_BASE0 + 0x1c498, &[1]); // Rear=Full (1)
        b.d.write(STS_BASE0 + 0x1c48a, &[1]); // Stage ready
        b.d.write(STS_BASE0 + 0x1c484, &[20u8]); // Live Fader +20 (Front, beyond +/-15)
        b.d.write(STS_BASE0 + 0x1c485, &[(-4i8) as u8]); // Live Balance -4 (in-range)

        // Open Settings -> Sound -> Fader & balance with allow_stage == false:
        // MUST issue zero unsolicited stage/audio writes on opening.
        let (_, w_stage_open) = watch_writes(&b.d, &ring_watch, || {
            b.tap(10600, 44, 423); // Settings
            present_now(&b);
            b.tap(10800, 284, 116); // Sound (group 0)
            present_now(&b);
            b.tap(11000, 644, 126); // Fader & balance (sec 1)
            present_now(&b);
            b.tick(11200);
        });
        assert_eq!(w_stage_open, 0, "opening Fader & balance wrote audio ring buffer");
        present_if_dirty(&b);
        let open_stage_calls = take_calls();
        assert!(
            open_stage_calls.is_empty(),
            "opening Fader & balance emitted unsolicited commands: {open_stage_calls:?}"
        );
        assert_eq!(b.d.get(flg5_ptn), 0);

        let (_, held_writes) = watch_writes(&b.d, &ring_watch, || {
            hold_across_call(&b, 11220, 706, 112);
            present_if_dirty(&b);
            b.tick(11340);
        });
        assert_eq!(held_writes, 0, "Balance held across call modified audio ring");
        assert!(take_calls().is_empty(), "Balance held across call sent audio");
        assert_eq!(b.d.get(flg5_ptn), 0);

        // Balance-only edit (+1 from seeded -4 -> -3) while live Fader is OOR (+20):
        // MUST emit single paired stock_audio_value(0, 2, {+20, -3}, 0).
        allow_stage.set(true);
        b.tap(11400, 706, 112); // Balance '+' (row 0, cy=112)
        allow_stage.set(false);
        assert_eq!(
            take_calls(),
            vec![AudioCall::Value(0, vec![20u8, (-3i8) as u8], 0)],
            "balance-only edit must emit paired {{live_fader=+20, balance=-3}}"
        );
        assert_eq!(rd8(&b.d, SOUND_RING_IDX), 14);
        assert_eq!(
            serialize_ring_slot(&b, 13, flg5_ptn),
            (0x8000, 2, vec![0x90, 0x00, 20u8, (-3i8) as u8])
        );
        b.d.write(STS_BASE0 + 0x1c485, &[(-3i8) as u8]);
        present_now(&b);

        // Explicit Center ("Center the sound", row 4, cy=384) in Standard + Rear=Full:
        // emits paired {0, 0} even when live Fader was OOR (+20).
        allow_stage.set(true);
        b.tap(11600, 400, 384);
        allow_stage.set(false);
        assert_eq!(
            take_calls(),
            vec![AudioCall::Value(0, vec![0u8, 0u8], 0)],
            "explicit Center in Standard+Rear=Full must emit {{0, 0}}"
        );
        assert_eq!(rd8(&b.d, SOUND_RING_IDX), 15);
        assert_eq!(
            serialize_ring_slot(&b, 14, flg5_ptn),
            (0x8000, 2, vec![0x90, 0x00, 0, 0])
        );
        b.d.write(STS_BASE0 + 0x1c484, &[0]);
        b.d.write(STS_BASE0 + 0x1c485, &[0]);
        present_now(&b);
        // The horizontal scanline includes the Balance marker. Compare against
        // the actual centered UI, independent of the active palette.
        let balance_track = || b.d.bytes(b.s(SURFACE) + 4 * (840 * 112 + 334), 338 * 4);
        let centered = balance_track();

        // Active call / audio-block (STS_BASE0 + 0x1c492 = 2 -> stock_audio_can_stage == 0):
        // reject Balance edit with zero writes; also requests clean stage re-seed once
        // the call ends so Fader becomes in-range (0) and editable.
        b.d.write(STS_BASE0 + 0x1c492, &[2]);
        assert_eq!(
            query_can_stage(&b.d),
            0,
            "expected stock_audio_can_stage == 0 during active call"
        );
        let (_, w_call) = watch_writes(&b.d, &ring_watch, || {
            b.touch(11800, 0, 706, 112); // Balance '+' (0 -> +1), rejected while call active
            b.touch(11860, 1, 706, 112);
            b.tick(11960);
        });
        assert_eq!(w_call, 0);
        assert!(take_calls().is_empty(), "active call (can_stage==0) emitted stage write");
        assert_eq!(b.d.get(flg5_ptn), 0);
        present_if_dirty(&b);

        // End active call -> clean stage re-seed brings Fader in-range (0) with zero writes.
        b.d.write(STS_BASE0 + 0x1c492, &[0]);
        assert_eq!(query_can_stage(&b.d), 1);
        b.tick(12100);
        assert!(take_calls().is_empty(), "post-call stage re-seed emitted unexpected write");
        assert_eq!(b.d.get(flg5_ptn), 0);
        present_if_dirty(&b);
        let after_call = balance_track();

        // Fader-only edit (slider x=616 -> Material +10 Rear -> inverted wire -10)
        // while live untouched Balance is -20 (beyond Material +/-15 range):
        // MUST invert Fader (+10 -> -10) and preserve live Balance (-20).
        b.d.write(STS_BASE0 + 0x1c485, &[(-20i8) as u8]);
        allow_stage.set(true);
        b.touch(12300, 0, 616, 180); // Fader track (row 1, cy=180 -> Material +10 Rear)
        b.touch(12360, 1, 616, 180);
        allow_stage.set(false);
        assert_eq!(
            take_calls(),
            vec![AudioCall::Value(0, vec![(-10i8) as u8, (-20i8) as u8], 0)],
            "fader-only edit must invert Material +10 -> wire -10 and preserve untouched live Balance -20"
        );
        assert_eq!(rd8(&b.d, SOUND_RING_IDX), 16);
        assert_eq!(
            serialize_ring_slot(&b, 15, flg5_ptn),
            (0x8000, 2, vec![0x90, 0x00, (-10i8) as u8, (-20i8) as u8])
        );
        assert!(after_call == centered, "rejected Balance +1 remained on screen after call");
        b.d.write(STS_BASE0 + 0x1c484, &[(-10i8) as u8]);
        present_now(&b);

        // Rear=Sub (stock_rear_out == 2): fader-only suppressed, balance-only & Center
        // preserve live Fader (+20).
        b.d.write(STS_BASE0 + 0x1c498, &[2]); // Rear=Sub
        b.d.write(STS_BASE0 + 0x1c484, &[20u8]); // Live Fader +20
        b.d.write(STS_BASE0 + 0x1c485, &[0]);
        assert_eq!(b.d.run(STOCK_REAR_OUT, 0, &[]), 2);
        // Fader '+' with allow_stage == false MUST be suppressed.
        let (_, w_rear_sub) = watch_writes(&b.d, &ring_watch, || {
            b.touch(12600, 0, 706, 180);
            b.touch(12660, 1, 706, 180);
            b.tick(12760);
        });
        assert_eq!(w_rear_sub, 0, "Rear=Sub fader edit wrote audio ring buffer");
        assert!(take_calls().is_empty(), "fader edit must be suppressed when Rear=Sub");
        assert_eq!(b.d.get(flg5_ptn), 0);
        present_if_dirty(&b);

        // Balance '+' (0 -> +1) preserves live Fader +20.
        allow_stage.set(true);
        b.tap(12900, 706, 112);
        allow_stage.set(false);
        assert_eq!(
            take_calls(),
            vec![AudioCall::Value(0, vec![20u8, 1u8], 0)],
            "Rear=Sub balance-only edit must preserve live Fader +20"
        );
        assert_eq!(rd8(&b.d, SOUND_RING_IDX), 17);
        assert_eq!(
            serialize_ring_slot(&b, 16, flg5_ptn),
            (0x8000, 2, vec![0x90, 0x00, 20u8, 1u8])
        );
        b.d.write(STS_BASE0 + 0x1c485, &[1]);
        present_now(&b);

        // Center in Rear=Sub centers Balance to 0 while preserving live Fader +20.
        allow_stage.set(true);
        b.tap(13100, 400, 384);
        allow_stage.set(false);
        assert_eq!(
            take_calls(),
            vec![AudioCall::Value(0, vec![20u8, 0u8], 0)],
            "Rear=Sub Center must zero Balance while preserving live Fader +20"
        );
        assert_eq!(rd8(&b.d, SOUND_RING_IDX), 18);
        assert_eq!(
            serialize_ring_slot(&b, 17, flg5_ptn),
            (0x8000, 2, vec![0x90, 0x00, 20u8, 0u8])
        );
        b.d.write(STS_BASE0 + 0x1c485, &[0]);
        present_now(&b);

        // Network mode (stock_speaker_mode == 2, Rear=Full): fader-only suppressed,
        // balance-only preserves live Fader (-20).
        b.d.write(STS_BASE0 + 0x1c543, &[2]); // Network mode
        b.d.write(STS_BASE0 + 0x1c498, &[1]); // Rear=Full
        b.d.write(STS_BASE0 + 0x1c484, &[(-20i8) as u8]); // Live Fader -20
        b.d.write(STS_BASE0 + 0x1c485, &[0]);
        assert_eq!(b.d.run(STOCK_SPEAKER_MODE, 0, &[]), 2);
        // Fader '+' with allow_stage == false MUST be suppressed in Network mode.
        let (_, w_network) = watch_writes(&b.d, &ring_watch, || {
            b.touch(13300, 0, 706, 180);
            b.touch(13360, 1, 706, 180);
            b.tick(13460);
        });
        assert_eq!(w_network, 0, "Network fader edit wrote audio ring buffer");
        assert!(take_calls().is_empty(), "fader edit must be suppressed in Network mode");
        assert_eq!(b.d.get(flg5_ptn), 0);
        present_if_dirty(&b);

        // Balance '-' (0 -> -1) preserves live Fader -20.
        allow_stage.set(true);
        b.tap(13600, 300, 112); // Balance '-' (row 0, cy=112)
        allow_stage.set(false);
        assert_eq!(
            take_calls(),
            vec![AudioCall::Value(0, vec![(-20i8) as u8, (-1i8) as u8], 0)],
            "Network mode balance-only edit must preserve live Fader -20"
        );
        assert_eq!(rd8(&b.d, SOUND_RING_IDX), 19);
        assert_eq!(
            serialize_ring_slot(&b, 18, flg5_ptn),
            (0x8000, 2, vec![0x90, 0x00, (-20i8) as u8, (-1i8) as u8])
        );
        b.d.write(STS_BASE0 + 0x1c485, &[(-1i8) as u8]);
        present_now(&b);

        // Reject uninitialized (stock_stage_ready == 0) and owner loss (Camera) with
        // allow_stage == false.
        b.d.write(STS_BASE0 + 0x1c543, &[1]); // Standard mode
        b.d.write(STS_BASE0 + 0x1c498, &[1]); // Rear=Full
        b.d.write(STS_BASE0 + 0x1c48a, &[0]); // Uninitialized stage
        assert_eq!(b.d.run(STOCK_STAGE_READY, 0, &[]), 0);
        let (_, w_uninit) = watch_writes(&b.d, &ring_watch, || {
            b.touch(13800, 0, 706, 112); // Balance '+' (-1 -> 0)
            b.touch(13860, 1, 706, 112);
            b.tick(13960);
        });
        assert_eq!(w_uninit, 0);
        assert!(take_calls().is_empty(), "uninitialized stage_ready==0 emitted stage write");
        assert_eq!(b.d.get(flg5_ptn), 0);
        present_if_dirty(&b);

        // Preempt with Camera (ID 17) as stage becomes ready again -> zero writes on
        // camera loss and zero unsolicited stage writes after re-acquiring Home.
        b.d.write(STS_BASE0 + 0x1c48a, &[1]);
        b.d.write(STS_BASE0 + 0x1c484, &[0]);
        b.d.write(STS_BASE0 + 0x1c485, &[0]);
        let stage_idx_before = rd8(&b.d, SOUND_RING_IDX);
        let (_, w_stage_cam) = watch_writes(&b.d, &ring_watch, || {
            b.d.put(TOP, 17);
            b.tick(14100);
            assert_eq!(b.s(FOCUS), 0);
            assert_eq!(b.s(VISIBLE), 0);
            let s = next_site.get();
            next_site.set(s ^ 1);
            b.present(s, false);
            b.tick(14300);
        });
        assert_eq!(w_stage_cam, 0, "camera loss after stage test wrote ring buffer");
        let (_, w_stage_res) = watch_writes(&b.d, &ring_watch, || {
            b.d.put(TOP, 43);
            b.tick(14500);
            b.tick(16500); // Re-acquire Home
            present_now(&b);
            b.tick(16700);
            b.tick(17000);
            // A fresh stock seed can repaint the stage page. Until that frame
            // flips, dispatch_contacts deliberately ignores a new DOWN.
            present_if_dirty(&b);
        });
        assert_eq!(w_stage_res, 0);
        assert!(
            take_calls().is_empty(),
            "camera loss / resume emitted unsolicited stage command"
        );
        assert_eq!(rd8(&b.d, SOUND_RING_IDX), stage_idx_before);
        assert_eq!(b.d.get(flg5_ptn), 0);

        // 2F. No action on camera / lost ownership for queued EQ edit, and no unsolicited
        //     push on resume.
        b.tap(17000, 44, 144); // EQ page
        present_now(&b);
        assert_eq!(b.s(PAGE), 1, "EQ page did not open after stage resume");
        assert!(take_calls().is_empty());

        b.d.write(STS_BASE0 + 0x1c492, &[2]); // Block stock_audio_can_eq() == 0
        assert_eq!(b.d.run(STOCK_AUDIO_CAN_EQ, 0, &[]), 0);
        b.tap(17200, 688, 42); // Tap Flat -> marks DIRTY_EQ pending while can_eq blocked
        assert!(take_calls().is_empty(), "blocked can_eq still emitted audio commands");
        assert_eq!(b.d.get(flg5_ptn), 0);
        present_now(&b);

        // Unblock can_eq, preempt with camera (ID 17), verify zero commands during camera
        // AND zero unsolicited commands after returning to Home and re-acquiring.
        b.d.write(STS_BASE0 + 0x1c492, &[0]);
        assert_eq!(b.d.run(STOCK_AUDIO_CAN_EQ, 0, &[]), 1);
        let ring_idx_before = rd8(&b.d, SOUND_RING_IDX);
        let ring_before = b.d.bytes(SOUND_RING_BASE, 34 * 292);
        let (_, w_cam) = watch_writes(&b.d, &ring_watch, || {
            b.d.put(TOP, 17); // Rear camera takes display
            b.tick(17400); // release() -> avh_sound_cancel()
            assert_eq!(b.s(FOCUS), 0);
            assert_eq!(b.s(VISIBLE), 0);
            let s = next_site.get();
            next_site.set(s ^ 1);
            b.present(s, false);
            b.tick(17600);
        });
        assert_eq!(w_cam, 0, "camera preemption wrote audio ring buffer");
        b.d.put(TOP, 43); // Return to Home
        b.tick(17800);
        b.tick(19800); // Re-acquire
        present_now(&b);
        let (_, w_resume) = watch_writes(&b.d, &ring_watch, || {
            b.tick(20000);
            b.tick(20300);
        });
        assert_eq!(w_resume, 0, "post-camera resume wrote audio ring buffer");
        assert!(
            take_calls().is_empty(),
            "camera loss / resume emitted unsolicited audio commands"
        );
        assert_eq!(rd8(&b.d, SOUND_RING_IDX), ring_idx_before);
        assert_eq!(b.d.bytes(SOUND_RING_BASE, 34 * 292), ring_before);
        assert_eq!(b.d.get(flg5_ptn), 0);
    });

    let (stage_stack, stage_peak) = deferred_stage(image, state);
    let (tone_stack, tone_peak) = tone(image, state);
    format!(
        "Integrated sound: absent guard, 27 stock guards and readback getters, live non-flat EQ & +/-20 Stage seed with zero-write entry, single-band EQ merge preserving 12 untouched bands (Custom1/Custom2), pure A/B slot switch (no curve/sub), cutoff-only preserving -18 dB/oct, slope-only preserving live cutoff, bounded Sub/Level(fresh-feedback)/Network, paired Stage Balance/Fader (inverted fader, +/-20 orthogonal preservation, Center, Rear=Sub/Network fader suppression, uninit/call/camera guards, held and release denial with Sub On pending) via 0x2f56f4->0x225f08 & Event Flag 5 (0x2000), tone readback and edits (Bass, Loudness, Auto Level, Retriever), quiet preamp, denied/expired edits and live recovery, strict allowlist with zero volume/mute, camera cancel & clean resume. Stack {} B, arena {} B.",
        b.check_stack().max(tone_stack).max(stage_stack),
        b.s(PEAK).max(tone_peak).max(stage_peak)
    )
}
