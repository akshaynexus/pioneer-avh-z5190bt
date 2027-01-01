//! Exercise the packaged Task 31 drain. Only the outgoing command boundaries
//! below are replaced in guest RAM. No device or actual updater is involved.
use super::*;

#[path = "native_catalog.rs"]
pub(crate) mod catalog;
#[path = "native_guidance.rs"]
mod guidance;
#[path = "native_mix.rs"]
mod mix;
#[path = "native_video.rs"]
pub(crate) mod video;
#[path = "native_wheel.rs"]
pub(crate) mod wheel;

const ANSWER: u32 = 0x2036_c600;
const END: u32 = 0x2036_c4ec;
const PIN: u32 = 0x2036_bf68;
const SELECT: u32 = 0x2045_fe90;
const INPUT: u32 = 0x2038_3838;
const GUIDE: u32 = 0x2037_2a54;
const FORMAT: u32 = 0x2042_6618;
const PREPARE: u32 = 0x2037_3408;
const MANUAL: u32 = 0x2040_8270;
const CAMERA: u32 = 0x2042_6a7c;
const CMD: u32 = B + STOCK_AUDIO_CMD;
const VALUE: u32 = B + STOCK_AUDIO_VALUE;
const BRAKE: u32 = MODE_BASE + 0x22d;
const PHASE: u32 = STS_BASE0 + 0x1c4a5;
const INPUT_BANK: u32 = 0xa05a_1000;
const CFG: u32 = 0xa05a_0000;
const PROFILE: u32 = 0xa05a_2000;
const PROFILE_BANK2: u32 = 0xa0cb_f2b0;
const STORE: u32 = 0x2029_8810;
const FLUSH: u32 = 0x202e_5104;
const RING_EVENT: u32 = 0x2037_4344;
const PROFILE_EVENT: u32 = 0x203d_d3f4;
const DEMO_EVENT: u32 = 0x2036_b23c;
const APP_ROUTE: u32 = 0x2038_32c8;
const AA_EVENT: u32 = 0x2037_4144;
const SIDE_EVENT: u32 = 0x203d_e088;

// Keep only non-sensitive arguments. In particular, never retain the PIN.
type Event = (u32, u32, u32);
fn intercept(d: &Cpu, targets: &[u32], calls: &RefCell<Vec<Event>>, body: &dyn Fn()) {
    let Some((&vma, rest)) = targets.split_first() else {
        return body();
    };
    return_byte(d, vma, 1);
    d.with_code_hook(
        vma,
        vma,
        |_| {
            let a = d.reg(R0);
            let b = d.reg(R0 + 1);
            let event = match vma {
                mix::PACKET => mix::event(d, a),
                CMD | INPUT | WIN_OPEN | SELECT => (vma, a, b),
                GUIDE | FORMAT | STORE | FLUSH | RING_EVENT | PROFILE_EVENT | DEMO_EVENT
                | APP_ROUTE | AA_EVENT | SIDE_EVENT => (vma, a, 0),
                VALUE if b == 3 => {
                    let p = d.bytes(d.reg(R0 + 2), 3);
                    (vma, a, u32::from_le_bytes([p[0], p[1], p[2], 0]))
                }
                _ => (vma, 0, 0),
            };
            calls.borrow_mut().push(event);
        },
        || intercept(d, rest, calls, body),
    );
}

fn board(image: &[u8], state: u32) -> Board {
    let b = Board::init(image, state);
    let d = &b.d;
    d.write(STS_SEL, &[0x10]);
    d.write(STS_BASE0, &[1]);
    d.write(STS_BASE0 + 0x1c543, &[1]);
    d.write(STS_BASE0 + 0x1c48a, &[1]);
    d.write(STS_BASE0 + 0x1c498, &[1]);
    d.write(STS_BASE0 + 0x1c4c3, &[2]);
    d.write(STS_BASE0 + 0x1c4ab, &[40, 41, 42, 43, 44, 2, 2]);
    d.write(PHASE, &[1, 2, 1, 0, 2]);
    d.write(BRAKE, &[1]);
    d.write(MODE_BASE + 0x175, &[1]);
    d.write(MODE_BASE + 0x480, &[1]);
    d.put(0xa040_3750, INPUT_BANK);
    d.put(0xa040_3758, CFG);
    d.write(INPUT_BANK + 0x132, &[2, 1]);
    d.write(CFG + 15, &[1]);
    d.write(CFG + 69, &[2]);
    d.write(0xa051_5ef2, &[2]);
    d.put(0xa008_4f84, 43);
    d.write(0xa008_4f88, &[7]);
    d.write(0xa05b_bca1, &[2]);
    b.start();
    b.present(0, true);
    b
}

fn setup(image: &[u8], state: u32, avh: u32, port: u32) {
    let b = board(image, state);
    let d = &b.d;
    let calls = RefCell::new(Vec::new());
    if port == 95 {
        mix::init(d);
    }
    if port == 82 {
        d.write(0xa05b_bca0, &[4, 2]); // AVH-Z5190BT
        d.write(CFG + 88, &[1, 0, 2]);
        d.write(CFG + 187, &[1]);
        d.write(CFG + 80, &[3]);
        d.write(CFG + 234, &[3]); // navigation ATT
        d.write(CFG + 38, &[4]);
        d.write(0xa051_5eed, &[4]); // English
        d.write(CFG + 66, &[1, 0, 3]);
        d.write(0xa051_5ef0, &[1, 3]);
        d.write(0xa019_23e4, &[1]);
        d.put(0xa019_23e8, PROFILE);
        d.put(0xa019_23f0, PROFILE_BANK2);
        d.write(PROFILE_BANK2 + 0xad, &[1]);
        d.write(PROFILE_BANK2 + 0x114, &[0, 1]); // left, no auto-launch
        d.put(0xa040_3754, PROFILE + 0x400);
        d.write(PROFILE + 0x407, &[1]);
    }
    let pending = Cell::new(None::<[u32; 3]>);
    let payload = Cell::new(0);
    let now = Cell::new(3200);
    let send = |op, a, arg, expected: &[Event]| {
        if b.s(DIRTY) != 0 {
            b.present(0, true);
        }
        pending.set(Some([op, a, arg]));
        b.tick(now.get());
        now.set(now.get() + 35);
        assert!(pending.get().is_none(), "dequeue {op}");
        assert_eq!(calls.take(), expected, "command {op} at {}", now.get());
    };
    let check = || {
        let t = b.sample_payload(avh, 108, crate::TELEMETRY_BYTES, 3100);
        assert_eq!(t[302], 2);
        assert_eq!(&t[389..394], &[40, 41, 42, 43, 44]);
        assert_eq!(t[394], 0x1f, "Source OFF allows distance readback only");
        assert_eq!(&t[395..400], &[1, 0, 1, 1, 2]);
        match port {
            95 => {
                mix::check(&b, avh, &t, &send, &now);
                mix::touches(&b, &calls, now.get() + 500);
                return;
            }
            82 => {
                assert_eq!(&t[404..416], &[1, 1, 1, 1, 3, 1, 1, 1, 1, 1, 3, 5]);
                let changes = [
                    (82, 2, 1), (83, 2, 1), (84, 2, 1), (85, 2, 1),
                    (86, 2, 3), (87, 2, 1), (88, 2, 1), (89, 2, 1),
                    (91, 2, 1), (92, 2, 1), (93, 2, 3), (94, 16, 5),
                ];
                for (op, target, old) in changes {
                    d.write(CFG + 80, &[if op == 94 { 2 } else { 3 }]);
                    let invalid = match op { 85 | 86 => 7, 93 => 4, 94 => 21, _ => 3 };
                    for (a, b) in [(0, old), (invalid, old), (target, target), (target, 0),
                        (target, u32::MAX), (old, target)]
                    {
                        send(op, a, b, &[]);
                    }
                    d.write(BRAKE, &[0]);
                    send(op, target, old, &[]);
                    d.write(BRAKE, &[1]);
                    d.write(PHASE, &[3]);
                    send(op, target, old, &[]);
                    d.write(PHASE, &[1]);
                }
                d.write(CFG + 80, &[3]);
                // AV is a two-state switch only for this model. Its other modes
                // must never become either a target or a source of permission.
                d.write(0xa05b_bca0, &[3]);
                send(82, 2, 1, &[]);
                d.write(0xa05b_bca0, &[4]);
                d.put(0xa054_ff40, 9);
                d.put(0xa054_ff44, 3);
                send(82, 2, 1, &[]);
                d.put(0xa054_ff40, 2);
                d.put(0xa054_ff44, 4);
                for mode in [0, 3, 4, 255] {
                    d.write(CFG + 88, &[mode]);
                    send(82, 2, 1, &[]);
                    send(82, 2, mode.into(), &[]);
                }
                d.write(CFG + 88, &[1]);
                send(85, 3, 1, &[]);
                send(82, 2, 1, &[(INPUT, 1, 0)]);
                d.write(CFG + 88, &[2]); // receiver echo
                send(82, 2, 1, &[]);
                d.write(STS_BASE0, &[13]);
                send(82, 1, 2, &[]);
                d.write(STS_BASE0, &[1]);
                send(82, 1, 2, &[(INPUT, 0, 0)]);
                send(83, 2, 1, &[(INPUT, 6, 1)]);
                d.write(CFG + 187, &[2]);
                send(83, 1, 2, &[(INPUT, 7, 2)]);

                // Exercise the stock setters in guest RAM. Hook only their
                // downstream notifications, including the profile flush.
                d.write(CFG + 66, &[3]);
                send(85, 2, 1, &[]); // cached AV format disagrees
                d.write(CFG + 66, &[1]);
                send(85, 3, 1, &[(STORE, 11, 0)]);
                d.write(CFG + 90, &[1]);
                send(86, 2, 3, &[]);
                d.write(CFG + 90, &[2]);
                send(86, 2, 3, &[(STORE, 11, 0)]);
                assert_eq!(d.bytes(0xa051_5ef0, 3), [3, 2, 2]);
                assert_eq!(d.bytes(CFG + 66, 4), [3, 0, 2, 2]);
                d.write(0xa019_23e4, &[0]);
                send(84, 2, 1, &[]);
                send(88, 2, 1, &[]);
                d.write(0xa019_23e4, &[1]);
                d.put(0xa019_23e8, 0);
                send(84, 2, 1, &[]);
                d.put(0xa019_23e8, PROFILE);
                d.write(PROFILE + 0x227, &[2]); // invalid ring profile
                send(84, 2, 1, &[]);
                d.write(PROFILE + 0x227, &[0]);
                d.put(0xa019_23f0, 0);
                send(88, 2, 1, &[]);
                send(91, 2, 1, &[]);
                send(92, 2, 1, &[]);
                d.put(0xa019_23f0, PROFILE_BANK2);
                d.put(0xa040_3754, 0);
                send(88, 2, 1, &[]);
                d.put(0xa040_3754, PROFILE + 0x400);
                d.write(MODE_BASE + 0x480, &[3]); // pairing
                send(84, 2, 1, &[]);
                d.write(MODE_BASE + 0x480, &[1]);
                send(84, 2, 1, &[(FLUSH, 12, 0), (RING_EVENT, 0x1bf, 0)]);
                assert_eq!(d.bytes(PROFILE + 0x226, 2), [0, 1]);
                send(84, 2, 1, &[]); // a repeat cannot invert it
                d.write(0xa051_5ee8, &[1]);
                send(88, 2, 1, &[]); // cached mix flag disagrees
                d.write(0xa051_5ee8, &[0]);
                send(88, 2, 1, &[(PROFILE_EVENT, 3, 0), (STORE, 1, 0)]);
                assert_eq!(d.bytes(PROFILE_BANK2 + 0xad, 1), [2]);
                assert_eq!(d.bytes(0xa051_5ee8, 1), [1]);
                d.write(CFG + 80, &[4]); // Other
                send(91, 2, 1, &[]);
                d.write(CFG + 80, &[2]); // iPhone
                send(87, 2, 1, &[]);
                send(92, 2, 1, &[]);
                d.write(CFG + 38, &[7]); // saved and active keyboard disagree
                send(94, 16, 5, &[]);
                d.write(CFG + 38, &[4]);
                send(94, 16, 5, &[(STORE, 11, 0)]); // Arabic
                d.write(CFG + 80, &[3]); // Android
                send(94, 5, 16, &[]); // Android
                d.write(STS_BASE0 + 0x2bb, &[1]);
                send(87, 2, 1, &[]);
                send(91, 2, 1, &[]);
                send(92, 2, 1, &[]);
                d.write(STS_BASE0 + 0x2bb, &[0]);
                send(87, 2, 1, &[(STORE, 11, 0), (APP_ROUTE, 0, 0)]);
                d.put(0xa008_b47c, 0);
                send(91, 2, 1, &[]);
                d.put(0xa008_b47c, 1);
                d.write(0xa046_8124, &[2]); // stock side notification is enabled
                send(91, 2, 1, &[(PROFILE_EVENT, 5, 0), (SIDE_EVENT, 1, 0)]);
                d.put(0xa008_b480, 0);
                send(92, 2, 1, &[]);
                d.put(0xa008_b480, 1);
                send(92, 2, 1, &[(PROFILE_EVENT, 5, 0), (AA_EVENT, 188, 0)]);
                assert_eq!(d.bytes(PROFILE_BANK2 + 0x114, 2), [1, 2]);
                send(93, 2, 3, &[(INPUT, 84, 0)]);
                d.write(CFG + 234, &[2]); // receiver echo
                d.write(STS_BASE0, &[2]);
                send(89, 2, 1, &[]);
                d.write(STS_BASE0, &[1]);
                send(89, 2, 1, &[(DEMO_EVENT, 22, 0), (STORE, 11, 0)]);
                let t = b.sample_payload(avh, 108, crate::TELEMETRY_BYTES, now.get() + 1200);
                assert_eq!(&t[404..416], &[2, 2, 2, 3, 2, 2, 2, 2, 2, 2, 2, 16]);

                // Go back the other way after the echoed changes. The camera
                // format and camera input are separate receiver settings.
                now.set(now.get() + 1300);
                send(84, 1, 2, &[(FLUSH, 12, 0), (RING_EVENT, 0x1bf, 0)]);
                send(85, 1, 3, &[(STORE, 11, 0)]);
                send(86, 3, 2, &[(STORE, 11, 0)]);
                send(87, 1, 2, &[(STORE, 11, 0), (APP_ROUTE, 1, 0)]);
                send(88, 1, 2, &[(PROFILE_EVENT, 3, 0), (STORE, 1, 0)]);
                send(89, 1, 2, &[(DEMO_EVENT, 23, 0), (STORE, 11, 0)]);
                send(91, 1, 2, &[(PROFILE_EVENT, 5, 0), (SIDE_EVENT, 0, 0)]);
                send(92, 1, 2, &[(PROFILE_EVENT, 5, 0), (AA_EVENT, 188, 0)]);
                send(93, 1, 2, &[(INPUT, 83, 0)]);
                d.write(CFG + 234, &[1]);
                send(93, 3, 1, &[(INPUT, 85, 0)]);
                d.write(CFG + 234, &[3]);
                d.write(CFG + 80, &[2]);
                send(94, 5, 16, &[(STORE, 11, 0)]);
                d.write(CFG + 88, &[1]);
                d.write(CFG + 187, &[1]);
                let t = b.sample_payload(avh, 108, crate::TELEMETRY_BYTES, now.get() + 1200);
                assert_eq!(&t[404..416], &[1, 1, 1, 1, 3, 1, 1, 1, 1, 1, 3, 5]);
                assert_eq!(d.bytes(INPUT_BANK + 0x132, 2), [2, 1]);
                assert_eq!(d.bytes(CFG + 69, 1), [2]);
                assert_eq!(b.s(VISIBLE), 1);
                b.check_stack();
                return;
            }
            18 => {
                send(17, 0, 0, &[(INPUT, 45, 0)]);
                send(17, 1, 0, &[]);
                send(50, 1, 0, &[(GUIDE, 2, 0)]);
                send(51, 1, 0, &[(INPUT, 47, 0)]);
                send(52, 3, 1, &[]);
                send(52, 3, 2, &[(FORMAT, 3, 0)]);
                d.write(BRAKE, &[0]);
                for op in [17, 50, 51] {
                    send(op, u32::from(op != 17), 0, &[]);
                }
                send(52, 3, 2, &[]);
                d.write(INPUT_BANK + 0x132, &[1]);
                send(18, 0, 0, &[]);
                d.write(INPUT_BANK + 0x132, &[2]);
                send(18, 0, 0, &[(PREPARE, 0, 0), (MANUAL, 0, 0), (CAMERA, 0, 0)]);
            }
            33 => {
                send(81, 1, 0x10128, &[]);
                d.write(STS_BASE0, &[2]); // radio
                d.write(STS_BASE0 + 0x1c492, &[2]); // stage locked
                send(80, 1, 0x10102, &[]);
                d.write(STS_BASE0 + 0x1c492, &[0]);
                send(81, 1, 0x10129, &[]);
                send(81, 1, 0x10128, &[(VALUE, 3, 0x10000)]);
                send(81, 1, 0x10128, &[]); // awaiting echo
                d.write(STS_BASE0 + 0x1c4ab, &[41]);
                send(80, 1, 0x10102, &[(CMD, 24, 0)]);
                d.write(STS_BASE0 + 0x1c4b0, &[1]);
                send(80, 2, 0x10101, &[(CMD, 23, 0)]);
                d.write(STS_BASE0, &[1]);
                for phase in [0, 2, 3, 4, 8, 255] {
                    d.write(PHASE, &[phase]);
                    send(33, 0, 0, &[]);
                    send(35, 1, 0, &[]);
                }
                d.write(PHASE, &[1, 1]);
                send(33, 0, 0, &[]);
                d.write(PHASE + 1, &[2]);
                send(33, 0, 0, &[(WIN_OPEN, 45, 110)]);
            }
            56 => {
                d.write(STS_BASE0, &[16]);
                send(22, 6, 56, &[]);
                d.write(BRAKE, &[0]);
                send(22, 16, 56, &[]);
                d.write(BRAKE, &[1]);
                send(22, 16, 56, &[(SELECT, 1, 0)]);
                d.write(STS_BASE0, &[1]);
                for (addr, blocked, normal) in
                    [(BRAKE, 0, 1), (STS_BASE0, 16, 1), (MODE_BASE + 0x61b, 2, 0)]
                {
                    d.write(addr, &[blocked]);
                    send(56, 0, 0, &[]);
                    d.write(addr, &[normal]);
                }
                assert_eq!(d.bytes(0xa051_7f80, 1), [0]);
                send(56, 0, 0, &[(WIN_OPEN, 44, 110)]);
                assert_eq!(d.bytes(0xa051_7f80, 1), [5]);
                assert_eq!(d.bytes(0xa008_e258, 1), [1]);
            }
            62 => {
                assert_eq!(t[388], 1);
                let digits = u32::from_le_bytes(*b"0000");
                send(62, 0, 0, &[]);
                send(62, digits, 0, &[(PIN, 0, 0)]);
                d.write(MODE_BASE + 0x480, &[3]);
                send(62, digits, 0, &[]);
                d.write(MODE_BASE + 0x480, &[1]);
                d.write(BRAKE, &[0]);
                send(62, digits, 0, &[]);
                return;
            }
            _ => unreachable!(),
        }
        assert_eq!(b.s(VISIBLE), 0, "failed to yield for {port}");
        b.check_stack();
    };
    let targets = [
        CMD, VALUE, INPUT, GUIDE, FORMAT, PREPARE, MANUAL, CAMERA, WIN_OPEN, PIN, SELECT,
    ];
    let inputs = [
        INPUT, STORE, FLUSH, RING_EVENT, PROFILE_EVENT, DEMO_EVENT, APP_ROUTE, AA_EVENT, SIDE_EVENT,
    ];
    let targets = match port {
        82 => &inputs[..],
        95 => mix::TARGETS,
        _ => &targets[..],
    };
    intercept(d, targets, &calls, &|| {
        d.with_code_hook(
            avh,
            avh + 0x1c,
            |pc| {
                if pc == avh {
                    let request = d.reg(R0 + 1);
                    if d.get(request) == 110 {
                        payload.set(d.get(request + 16));
                    }
                } else if pc == avh + 0x1c && payload.get() != 0 {
                    let out = payload.replace(0);
                    if let Some(words) = pending.take() {
                        for (i, w) in words.into_iter().enumerate() {
                            d.put(out + i as u32 * 4, w);
                        }
                    }
                }
            },
            check,
        )
    });
}

// Each group owns its emulated board. Keep stateful sequences together
// while giving independent groups to the common worker pool.
pub(crate) fn settings(image: &[u8], state: u32, avh: u32) -> String {
    setup(image, state, avh, 82);
    "Verified input and system settings and their interlocks.".into()
}

pub(crate) fn mixtrax(image: &[u8], state: u32, avh: u32) -> String {
    setup(image, state, avh, 95);
    "Verified MIXTRAX and button illumination packets.".into()
}

pub(crate) fn guidance_volume(image: &[u8], state: u32, avh: u32) -> String {
    guidance::verify(image, state, avh);
    "Verified CarPlay, Android Auto and AppRadio guidance volume and mute, Android Auto music level and USB isolation.".into()
}

pub(crate) fn video_settings(image: &[u8], state: u32, avh: u32) -> String {
    video::verify(image, state, avh);
    "Verified video settings against stock menu handlers.".into()
}

pub(crate) fn steering(image: &[u8], state: u32, avh: u32) -> String {
    wheel::verify(image, state, avh);
    "Verified steering assignments and the stock mapping callback.".into()
}

pub(crate) fn verify(image: &[u8], state: u32, avh: u32) -> String {
    for port in [18, 33, 56, 62] {
        setup(image, state, avh, port);
    }
    calls(image, state);
    let b = board(image, state);
    for (index, signal) in [0xa040_3ade, 0xa040_3adf, 0xa051_5ef6]
        .into_iter()
        .enumerate()
    {
        // The priority signal can precede the window manager by a frame.
        let ms = 4100 + 4000 * index as u32;
        assert_eq!(b.d.get(TOP), 43);
        b.d.write(signal, &[1]);
        b.present(1, false);
        b.tick(ms);
        assert_eq!(b.s(VISIBLE), 0);
        b.d.write(signal, &[0]);
        b.tick(ms + 100);
        b.tick(ms + 2200);
        b.present(0, true);
    }
    "Verified PIN guard, single-call controls, TA echoes, camera commands, Auto EQ setup and System Information without entering an update.".into()
}

fn calls(image: &[u8], state: u32) {
    let b = board(image, state);
    let d = &b.d;
    d.write(STS_BASE0, &[7]);
    d.write(MODE_BASE + 0x4b3, &[2, 0]);
    d.write(MODE_BASE + 0x4e2, &[2, 0]);
    let hfp = STS_BASE0 + 0x1c9d2;
    let observed = RefCell::new(Vec::new());
    intercept(d, &[ANSWER, END, WIN_OPEN], &observed, &|| {
        let report = |at, h| {
            d.write(hfp, &[h]);
            b.tick(at);
            if b.s(DIRTY) != 0 {
                b.present(0, true);
            }
        };
        report(4100, 2);
        b.touch(4200, 0, 664, 364);
        b.touch(4260, 1, 664, 364);
        assert_eq!(observed.take(), [(ANSWER, 0, 0)]);
        report(4500, 3);
        b.touch(4600, 0, 420, 364);
        b.touch(4660, 1, 420, 364);
        assert_eq!(observed.take(), [(END, 0, 0)]);
        report(4800, 0);
        report(5100, 2);
        b.touch(5200, 0, 176, 364);
        b.touch(5260, 1, 176, 364);
        assert_eq!(observed.take(), [(END, 0, 0)]);
        report(5500, 0);
        report(5800, 2);
        b.touch(5900, 0, 176, 364);
        d.write(MODE_BASE + 0x4e2, &[3]);
        b.touch(5960, 1, 176, 364);
        assert!(observed.take().is_empty(), "call changed during press");
        d.write(MODE_BASE + 0x4e2, &[2]);
        report(6200, 2);
        b.touch(6300, 0, 664, 364);
        b.set_s(crate::BUSY, 1);
        d.write(hfp, &[0]);
        b.tick(6320);
        d.write(hfp, &[2]);
        b.set_s(crate::BUSY, 0);
        b.touch(6360, 1, 664, 364);
        assert!(observed.take().is_empty(), "missed call transition");
        assert_eq!(d.bytes(state + 26 * 4, 8 * 20), [0; 8 * 20]);
    });
}

// Run Material's real keypad and stop at the stock direct-number wrapper.
// All registrations, digits and controller events are synthetic guest data.
pub(crate) fn direct_dial(image: &[u8], state: u32, avh: u32) -> String {
    const DIAL: u32 = 0x2036_cbec;
    const LIST: u32 = STS_BASE0 + 0x1ca1c;
    const PHONE: u32 = LIST + 0x80;
    for change in [
        None,
        Some((BRAKE, 0)),
        Some((MODE_BASE + 0x4dc, 3)), // selected phone
        Some((MODE_BASE + 0x4b4, 3)), // second hands-free connection
        Some((MODE_BASE + 0x480, 3)), // pairing initiated
        Some((PHONE + 0x0d + 11, b'3')), // same displayed name, new registration
    ] {
        let b = board(image, state);
        let d = &b.d;
        d.write(LIST, &[1, 0]);
        d.write(PHONE + 0x0d, b"020000000002");
        d.write(PHONE + 0x2d, b"Fixture\0");
        d.write(STS_BASE0 + 0x1c9d2, &[1]);
        d.write(MODE_BASE + 0x485, &[1]);
        d.write(MODE_BASE + 0x4b3, &[2, 0]);
        d.write(MODE_BASE + 0x4dc, &[2]);
        return_byte(d, DIAL, 1);
        let calls = Cell::new(0);
        d.with_code_hook(
            DIAL,
            DIAL,
            |_| {
                let bytes = d.bytes(d.reg(R0), 33);
                assert!(bytes[..2] == *b"00" && bytes[2..].iter().all(|&v| v == 0));
                calls.set(calls.get() + 1);
            },
            || {
                let t = b.sample_payload(avh, 108, crate::TELEMETRY_BYTES, 3100);
                assert_eq!(&t[384..386], &[2, t[147]], "dial ticket");
                assert_ne!(t[386], 0);
                let present = || {
                    if b.s(DIRTY) != 0 {
                        b.present(0, true);
                    }
                };
                for (ms, x, y) in [
                    (3300, 44, 423), // Settings
                    (3500, 284, 270), // Phone and Bluetooth
                    (3700, 284, 222), // Calls
                    (3900, 703, 142), // Dial pad
                    (4100, 284, 400),
                    (4300, 284, 400),
                    (4500, 617, 389), // Review
                ] {
                    present();
                    b.touch(ms, 0, x, y);
                    b.touch(ms + 60, 1, x, y);
                    assert_eq!(calls.get(), 0, "dialed before confirmation");
                }
                present();
                assert_eq!(b.s(DETAIL), 31);
                b.touch(4700, 0, 617, 286);
                if let Some((at, byte)) = change {
                    d.write(at, &[byte]);
                }
                b.touch(4760, 1, 617, 286);
                present();
                b.tick(4900);
                assert_eq!(calls.get(), u32::from(change.is_none()), "{change:?}");
                b.check_stack();
            },
        );
    }
    "Parked dial required review, rechecked the selected registration and stopped at the guest call boundary.".into()
}
