// SPDX-License-Identifier: GPL-2.0-only
// ARM guest only. Check both the device tree and the VM backend before use.
include!("cases.rs");
use std::fs::{self, OpenOptions};
use std::os::fd::AsRawFd;

#[repr(C)]
struct I2cMsg {
    addr: u16,
    flags: u16,
    len: u16,
    buf: *mut u8,
}
#[repr(C)]
struct Transfer {
    msgs: *mut I2cMsg,
    nmsgs: u32,
}
const _: () = assert!(std::mem::size_of::<I2cMsg>() == 12);
extern "C" {
    fn ioctl(fd: i32, request: u32, ...) -> i32;
}

fn word(input: &mut &[u8]) -> u32 {
    let (n, rest) = input.split_at(4);
    *input = rest;
    u32::from_le_bytes(n.try_into().unwrap())
}

fn main() {
    assert!(fs::read("/proc/device-tree/compatible")
        .unwrap()
        .split(|&b| b == 0)
        .any(|c| c == b"arm,vexpress,v2p-ca9"));
    assert_eq!(
        fs::read_to_string("/sys/module/i2c_mn/parameters/vm")
            .unwrap()
            .trim(),
        "Y"
    );
    let path = fs::read_dir("/sys/bus/i2c/devices")
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.join("mn_trace").exists()
                && fs::read_to_string(p.join("name"))
                    .is_ok_and(|s| s.trim() == "MN I2C Adapter(ch3)")
        })
        .unwrap();
    let dev = std::path::Path::new("/dev").join(path.file_name().unwrap());
    let adapter = OpenOptions::new().read(true).write(true).open(dev).unwrap();
    let fd = adapter.as_raw_fd();
    let mut funcs = 0u32;
    assert_eq!(unsafe { ioctl(fd, 0x705, &mut funcs) }, 0);
    assert_eq!(funcs, 1);
    let reference = fs::read("/i2c.ref").unwrap();
    let mut input = &reference[..];
    let mut total = 0;
    for (case, mut msgs) in std::iter::once(Vec::new()).chain(cases()).enumerate() {
        let expected_rc = word(&mut input) as i32;
        if !msgs.is_empty() {
            let mut raw: Vec<_> = msgs
                .iter_mut()
                .map(|m| I2cMsg {
                    addr: m.addr,
                    flags: m.flags,
                    len: m.data.len() as u16,
                    buf: m.data.as_mut_ptr(),
                })
                .collect();
            let tx = Transfer {
                msgs: raw.as_mut_ptr(),
                nmsgs: raw.len() as u32,
            };
            let rc = unsafe { ioctl(fd, 0x707, &tx) };
            let rc = if rc < 0 {
                -std::io::Error::last_os_error().raw_os_error().unwrap()
            } else {
                rc
            };
            assert_eq!(rc, expected_rc, "I2C result case {case}");
        }
        let count = word(&mut input) as usize;
        let expected: Vec<_> = (0..count).map(|_| word(&mut input)).collect();
        let trace = fs::read_to_string(path.join("mn_trace")).unwrap();
        let actual: Vec<_> = trace
            .lines()
            .map(|s| u32::from_str_radix(s, 16).unwrap())
            .collect();
        assert_eq!(actual, expected, "I2C trace case {case}");
        total += actual.len();
        for m in msgs {
            let (bytes, rest) = input.split_at(m.data.len());
            assert_eq!(bytes, m.data, "I2C data case {case}");
            input = rest;
        }
    }
    assert!(input.is_empty());
    println!(
        "Gerda I2C: rate + {} transfers, {total} stock register accesses matched",
        cases().len()
    );
    println!("AVH-I2C-PASS");
}
