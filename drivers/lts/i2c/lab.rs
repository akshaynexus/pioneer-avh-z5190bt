// SPDX-License-Identifier: GPL-2.0-only
// ARM guest only. Check both the device tree and the VM backend before use.
include!("cases.rs");
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;

const I2C_RETRIES: u32 = 0x701;
const I2C_TIMEOUT: u32 = 0x702;
const I2C_SLAVE: u32 = 0x703;
const STUCK: u16 = 0x38;
const STALL: u16 = 0x39;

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

fn irq_count() -> u32 {
    let text = fs::read_to_string("/proc/interrupts").unwrap();
    let mut lines = text
        .lines()
        .filter(|line| line.split_whitespace().last() == Some("mn-i2c-vm"));
    let count = lines
        .next()
        .expect("no MN IRQ")
        .split_whitespace()
        .skip(1)
        .map_while(|s| s.parse::<u32>().ok())
        .sum();
    assert!(lines.next().is_none(), "duplicate MN interrupt");
    count
}

fn read_once(fd: i32, addr: u16, bytes: &mut [u8]) -> i32 {
    let mut msg = I2cMsg {
        addr,
        flags: RD,
        len: bytes.len().try_into().unwrap(),
        buf: bytes.as_mut_ptr(),
    };
    let tx = Transfer {
        msgs: &mut msg,
        nmsgs: 1,
    };
    unsafe { ioctl(fd, 0x707, &tx) }
}

fn recover(fd: i32, trace: &std::path::Path) {
    // The injected lost interrupt must be consumed exactly once.
    assert_eq!(
        fs::read_to_string("/sys/module/i2c_mn/parameters/lose_first_irq")
            .unwrap()
            .trim(),
        "Y"
    );
    let mut bytes = [0u8; 257];
    let before = irq_count();
    assert_eq!(read_once(fd, 0x31, &mut bytes), -1);
    assert_eq!(std::io::Error::last_os_error().raw_os_error(), Some(110));
    assert_eq!(irq_count(), before);
    let log = fs::read_to_string(trace).unwrap();
    assert!(
        log.contains("80240000\n802803ff\n"),
        "interrupts still enabled after timeout"
    );
    assert_eq!(read_once(fd, 0x31, &mut bytes), 1);
    assert_eq!(irq_count() - before, bytes.len() as u32);
    for (i, &byte) in bytes.iter().enumerate() {
        assert_eq!(byte, 0xa0u8.wrapping_add(i as u8));
    }
    // One byte arrives and renews the timer. Without more progress the
    // next expiration must end the transfer without copying partial data.
    let before = irq_count();
    bytes.fill(0x77);
    assert_eq!(read_once(fd, STALL, &mut bytes[..3]), -1);
    assert_eq!(std::io::Error::last_os_error().raw_os_error(), Some(110));
    assert_eq!(irq_count() - before, 1);
    assert_eq!(bytes, [0x77; 257]);
    let log = fs::read_to_string(trace).unwrap();
    assert!(log.contains("000400a0\n") && log.contains("80240000\n802803ff\n"));
    assert_eq!(read_once(fd, PROGRESS, &mut bytes[..3]), 1);
    assert_eq!(irq_count() - before, 4);
    assert_eq!(&bytes[..4], &[0xa0, 0xa1, 0xa2, 0x77]);
    println!("AVH-I2C-TIMER-PASS");
    println!("AVH-I2C-RECOVERY-PASS");
}

// Plain i2c-dev file operations exercise the single-message path used by
// clients that select a slave once, then read and write on the same fd.
fn file_io(mut adapter: &fs::File, trace: &std::path::Path) {
    let fd = adapter.as_raw_fd();
    let select = |addr: u16| assert_eq!(unsafe { ioctl(fd, I2C_SLAVE, u32::from(addr)) }, 0);
    let before = irq_count();
    let mut bytes = [0x77; 9];
    assert_eq!(unsafe { ioctl(fd, I2C_RETRIES, 0u32) }, 0);
    select(STUCK);
    assert_eq!(
        adapter.read(&mut bytes).unwrap_err().raw_os_error(),
        Some(11)
    );
    assert_eq!(irq_count(), before);
    let log = fs::read_to_string(trace).unwrap();
    assert_eq!(log.lines().count(), 384); // capped trace, no START
    assert!(log.lines().all(|s| s == "002c1001"));
    assert_eq!(unsafe { ioctl(fd, I2C_RETRIES, 3u32) }, 0);
    select(0x55);
    assert_eq!(
        adapter.read(&mut bytes).unwrap_err().raw_os_error(),
        Some(121)
    );
    assert_eq!(bytes, [0x77; 9]);
    select(0x31);
    assert_eq!(adapter.write(&[0x47; 17]).unwrap(), 17);
    assert_eq!(adapter.read(&mut bytes).unwrap(), bytes.len());
    assert_eq!(bytes, std::array::from_fn(|i| 0xa0 + i as u8));
    assert_eq!(irq_count() - before, 1 + 4 + 9);
    println!("AVH-I2C-IO-PASS");
}

fn check_trace(input: &mut &[u8], path: &std::path::Path, case: usize) -> Vec<u32> {
    let count = word(input) as usize;
    let expected: Vec<_> = (0..count).map(|_| word(input)).collect();
    let trace = fs::read_to_string(path.join("mn_trace")).unwrap();
    let actual: Vec<_> = trace
        .lines()
        .map(|s| u32::from_str_radix(s, 16).unwrap())
        .collect();
    assert_eq!(actual, expected, "I2C trace case {case}");
    expected
}

fn check_controls(fd: i32, path: &std::path::Path, input: &mut &[u8]) {
    let mut total = 0;
    for (case, (cmd, mut arg)) in controls().into_iter().enumerate() {
        let rc = if cmd == SET_RATE {
            unsafe { ioctl(fd, cmd, arg) }
        } else {
            unsafe { ioctl(fd, cmd, &mut arg) }
        };
        let result = if rc < 0 {
            -std::io::Error::last_os_error().raw_os_error().unwrap()
        } else {
            rc
        };
        assert_eq!(result, word(input) as i32, "I2C control {case}");
        assert_eq!(arg, word(input), "I2C control output {case}");
        total += check_trace(input, path, case).len();
    }
    let too_long = u32::MAX;
    for (cmd, arg, errno) in [
        (RESET, 0, 22),
        (SET_RATE, 0, 22),
        (GET_RATE, 0, 22),
        (RESET, 1, 14),
        (GET_RATE, 1, 14),
        (RESET, std::ptr::addr_of!(too_long) as usize, 34),
        (0x733, 1, 25),
    ] {
        assert_eq!(unsafe { ioctl(fd, cmd, arg) }, -1);
        assert_eq!(std::io::Error::last_os_error().raw_os_error(), Some(errno));
    }
    println!(
        "Gerda I2C: {} control requests, {total} register accesses matched",
        controls().len()
    );
    println!("AVH-I2C-CONTROL-PASS");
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
    assert_eq!(dev, std::path::Path::new("/dev/i2c-3"));
    let parent = fs::canonicalize(path.join("..")).unwrap();
    assert_eq!(parent.file_name().unwrap(), "gerda-mn-i2c.3");
    let adapter = OpenOptions::new().read(true).write(true).open(dev).unwrap();
    let fd = adapter.as_raw_fd();
    let mut funcs = 0u32;
    assert_eq!(unsafe { ioctl(fd, 0x705, &mut funcs) }, 0);
    assert_eq!(funcs, 1);
    // Use a 100 ms inactivity interval on the fixture. This also keeps
    // deliberate lost-interrupt and renewed-timer checks fast.
    assert_eq!(unsafe { ioctl(fd, I2C_TIMEOUT, 10u32) }, 0);
    if std::env::args().nth(1).as_deref() == Some("--recover") {
        recover(fd, &path.join("mn_trace"));
        assert_eq!(unsafe { ioctl(fd, I2C_TIMEOUT, 100u32) }, 0);
        return;
    }
    let reference = fs::read("/i2c.ref").unwrap();
    let before = irq_count();
    let mut irqs = 0;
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
        let expected = check_trace(&mut input, &path, case);
        // Every IFCT read in the unmodified ARM trace starts one IRQ.
        irqs += expected.iter().filter(|&&v| v >> 16 == 0x20).count() as u32;
        total += expected.len();
        for m in msgs {
            let (bytes, rest) = input.split_at(m.data.len());
            assert_eq!(bytes, m.data, "I2C data case {case}");
            input = rest;
        }
    }
    check_controls(fd, &path, &mut input);
    assert!(input.is_empty());
    println!(
        "Gerda I2C: rate + {} transfers, {total} stock register accesses matched",
        cases().len()
    );
    assert!(irqs > 0);
    assert_eq!(irq_count() - before, irqs);
    println!("Gerda I2C: {irqs} Linux IRQs matched the original IFCT reads");
    println!("AVH-I2C-IRQ-PASS");
    file_io(&adapter, &path.join("mn_trace"));
    assert_eq!(unsafe { ioctl(fd, I2C_TIMEOUT, 100u32) }, 0);
    println!("AVH-I2C-PASS");
}
