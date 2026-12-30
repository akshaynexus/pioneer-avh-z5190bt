// SPDX-License-Identifier: GPL-2.0-only
// Shared only by the stock tracer and Linux test client.
const RD: u16 = 1;
const NOSTART: u16 = 0x4000;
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
    v
}
