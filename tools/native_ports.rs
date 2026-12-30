//! Exercise the packaged Task 31 drain. Only the outgoing command boundaries
//! below are replaced in guest RAM. No device or actual updater is involved.
use super::*;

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
                CMD | INPUT | WIN_OPEN | SELECT => (vma, a, b),
                GUIDE | FORMAT => (vma, a, 0),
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
    intercept(d, &targets, &calls, &|| {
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
