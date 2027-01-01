// SPDX-License-Identifier: GPL-2.0-only
// Shared only by the stock tracer and Linux test client.
const RD: u16 = 1;
const NO_RD_ACK: u16 = 0x0800;
const IGNORE_NAK: u16 = 0x1000;
const REV_DIR_ADDR: u16 = 0x2000;
const NOSTART: u16 = 0x4000;
// Isolated controller stimuli. These addresses never reach a board.
const SETTLE: u16 = 0x32;
const SPURIOUS: u16 = 0x33;
const RX_RELEASE: u16 = 0x34;
const LATE_NACK: u16 = 0x35;
const NO_BUSY: u16 = 0x36;
const PROGRESS: u16 = 0x37;
struct Message {
    addr: u16,
    flags: u16,
    data: Vec<u8>,
}
fn cases() -> Vec<Vec<Message>> {
    let msg = |addr, flags, len| Message {
        addr,
        flags,
        data: (0..len)
            .map(|n| {
                if flags & RD == 0 {
                    (n * 23 + 7) as u8
                } else {
                    0
                }
            })
            .collect(),
    };
    let mut v = Vec::new();
    for len in [1, 2, 7, 8, 9, 16, 17, 32] {
        v.push(vec![msg(0x31, 0, len)]);
        v.push(vec![msg(0x31, RD, len)]);
    }
    v.push(vec![msg(0x31, 0, 2), msg(0x31, RD, 3)]);
    v.push(vec![msg(0x31, 0, 1), msg(0x31, 0, 9)]);
    v.push(vec![msg(0x31, 0, 2), msg(0x31, NOSTART, 13)]);
    v.push(vec![msg(0x55, 0, 2)]);
    v.push(vec![msg(0x55, RD, 1)]);
    // Stock counts empty messages but issues no START or address for them.
    v.push(vec![msg(0x55, 0, 0)]);
    v.push(vec![msg(0x31, RD, 0), msg(0x31, 0, 2), msg(0x31, RD, 0)]);
    v.push(vec![msg(0x31, RD, 3), msg(0x31, RD, 2), msg(0x31, 0, 1)]);
    v.push(vec![msg(0x31, 0, 1), msg(0x31, RD, 1)]);
    v.push(vec![msg(0x31, 0, 1), msg(0x55, RD, 1)]);
    for len in [1, 9] {
        v.push(vec![msg(0x31, RD | NO_RD_ACK, len)]);
        v.push(vec![msg(0x31, REV_DIR_ADDR, len)]);
        v.push(vec![msg(0x31, RD | REV_DIR_ADDR, len)]);
    }
    v.push(vec![msg(0x31, IGNORE_NAK, 9)]);
    v.push(vec![msg(0x55, IGNORE_NAK, 1)]);
    v.push(vec![msg(0x55, RD | IGNORE_NAK, 1)]);
    v.push(vec![msg(0x31, 0, 2), msg(0x31, RD | NO_RD_ACK, 4)]);
    v.push(vec![msg(SETTLE, 0, 9), msg(0x31, RD, 2)]);
    v.push(vec![msg(SPURIOUS, 0, 1)]);
    v.push(vec![msg(SPURIOUS, RD, 3)]);
    v.push(vec![msg(RX_RELEASE, RD, 2)]);
    v.push(vec![msg(LATE_NACK, 0, 17)]);
    v.push(vec![msg(NO_BUSY, RD, 1)]);
    v.push(vec![msg(NO_BUSY, RD | IGNORE_NAK, 1)]);
    v.push(vec![msg(PROGRESS, RD, 3)]);
    v
}

// The real ioctl uses a pointer for reset/get and a scalar for set.
// The reset cases include the stock zero-delay and zero-attempt branches.
const RESET: u32 = 0x730;
const SET_RATE: u32 = 0x731;
const GET_RATE: u32 = 0x732;

fn controls() -> Vec<(u32, u32)> {
    let mut ops = vec![(RESET, 250 | (3 << 16)), (RESET, 1 << 16), (RESET, 250)];
    for rate in (1..=41).chain([u32::MAX, 10]) {
        ops.extend([(SET_RATE, rate), (GET_RATE, 0)]);
    }
    ops
}
