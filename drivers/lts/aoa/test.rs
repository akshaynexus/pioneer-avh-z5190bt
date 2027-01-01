// SPDX-License-Identifier: GPL-2.0-only
//! Exercise the stock userspace ABI only through the VExpress dummy controller.
use std::{
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind, Read, Write},
    os::unix::{fs::OpenOptionsExt, io::AsRawFd},
    path::{Path, PathBuf},
    process::Command,
    thread::sleep,
    time::{Duration, Instant},
};

const SYS_ACS: &str = "/sys/class/usbmisc/aoaACS0";
const SYS_HID: &str = "/sys/class/aoahid/aoaHID0";
const DUMMY: &str = "/sys/devices/platform/dummy_hcd.0";
const IN: i16 = 1;
const OUT: i16 = 4;
const ERR: i16 = 8;
const HUP: i16 = 16;

#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

unsafe extern "C" {
    fn ioctl(fd: i32, request: u32, ...) -> i32;
    fn poll(fd: *mut PollFd, count: u32, timeout_ms: i32) -> i32;
}

#[repr(C)]
struct Control {
    request_type: u8,
    request: u8,
    value: u16,
    index: u16,
    length: u16,
    timeout_ms: u32,
    data: *mut u8,
}

const _: () = assert!(size_of::<Control>() == 16);

fn control(usb: &File, request: u8, index: u16, data: &mut [u8]) -> io::Result<()> {
    let mut ctrl = Control {
        request_type: if request == 51 { 0xc0 } else { 0x40 },
        request,
        value: 0,
        index,
        length: data.len().try_into().unwrap(),
        timeout_ms: 2000,
        data: data.as_mut_ptr(),
    };
    // USBDEVFS_CONTROL on ARM32. The synchronous ioctl holds the slice
    // for the complete transfer, including the two-byte protocol reply.
    let n = unsafe { ioctl(usb.as_raw_fd(), 0xc0105500, &mut ctrl) };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    assert_eq!(n as usize, data.len());
    Ok(())
}

fn usbfs(dev: &Path) -> io::Result<File> {
    assert!(dev.starts_with(DUMMY));
    let number = |key: &str| {
        fs::read_to_string(dev.join(key))
            .unwrap()
            .trim()
            .parse::<u32>()
            .unwrap()
    };
    OpenOptions::new().write(true).read(true).open(format!(
        "/dev/bus/usb/{:03}/{:03}",
        number("busnum"),
        number("devnum")
    ))
}

fn negotiate(protocol: u16) -> io::Result<()> {
    let mut found = None;
    until(|| {
        found = fs::read_dir("/sys/bus/usb/devices")
            .unwrap()
            .flatten()
            .find_map(|d| {
                let dev = d.path().canonicalize().ok()?;
                if !dev.starts_with(DUMMY) {
                    return None;
                }
                for (name, value) in [
                    ("idVendor", "fffe"),
                    ("idProduct", "0001"),
                    ("product", "Accessory fixture"),
                    ("manufacturer", "AVH lab"),
                    ("bConfigurationValue", "1"),
                ] {
                    if fs::read_to_string(dev.join(name)).ok()?.trim() != value {
                        return None;
                    }
                }
                Some(dev)
            });
        found.is_some()
    });
    let usb = usbfs(&found.unwrap())?;
    assert!(!Path::new(SYS_ACS).exists() && !Path::new(SYS_HID).exists());
    assert_eq!(
        control(&usb, 53, 0, &mut []).unwrap_err().raw_os_error(),
        Some(32)
    );
    let mut bytes = [0; 2];
    control(&usb, 51, 0, &mut bytes)?;
    assert_eq!(u16::from_le_bytes(bytes), protocol);
    for (index, field) in [
        c"AVH lab",
        c"Virtual receiver",
        c"USB transport test",
        c"1.0",
        c"https://example.invalid/avh",
        c"lab-0",
    ]
    .iter()
    .enumerate()
    {
        control(
            &usb,
            52,
            index as u16,
            &mut field.to_bytes_with_nul().to_vec(),
        )?;
    }
    control(&usb, 53, 0, &mut [])
}

#[track_caller]
fn until(mut predicate: impl FnMut() -> bool) {
    let start = Instant::now();
    while !predicate() {
        assert!(start.elapsed().as_secs() < 6, "accessory timeout");
        sleep(Duration::from_millis(10));
    }
}

#[track_caller]
fn events(file: &File, events: i16, timeout_ms: i32) -> i16 {
    let mut p = PollFd {
        fd: file.as_raw_fd(),
        events,
        revents: 0,
    };
    assert!(unsafe { poll(&mut p, 1, timeout_ms) } >= 0);
    p.revents
}

fn fixture(product: u16) -> io::Result<PathBuf> {
    until(|| {
        [SYS_ACS, SYS_HID]
            .iter()
            .all(|s| fs::canonicalize(s).is_ok_and(|p| p.starts_with(DUMMY)))
    });
    assert_eq!(
        fs::read_to_string(format!("{SYS_ACS}/dev"))?.trim(),
        "180:192"
    );
    let devices = fs::read_to_string("/proc/devices")?;
    let major = devices
        .lines()
        .find_map(|line| line.strip_suffix(" aoahid"))
        .unwrap()
        .trim();
    assert_eq!(
        fs::read_to_string(format!("{SYS_HID}/dev"))?.trim(),
        format!("{major}:0")
    );
    let node = fs::canonicalize(SYS_ACS)?;
    let dev = node
        .ancestors()
        .find(|p| p.join("idProduct").exists())
        .unwrap();
    assert_eq!(
        fs::read_to_string(dev.join("idProduct"))?.trim(),
        format!("{product:04x}")
    );
    assert_eq!(fs::read_to_string(dev.join("idVendor"))?.trim(), "18d1");
    Ok(dev.to_owned())
}

fn open() -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .read(true)
        .custom_flags(2048)
        .open("/dev/aoaACS0")
}

fn remove() -> io::Result<()> {
    assert!(Command::new("/bin/busybox")
        .args(["rmmod", "g_avh_lab"])
        .status()?
        .success());
    until(|| !Path::new(SYS_ACS).exists() && !Path::new(SYS_HID).exists());
    Ok(())
}

fn bulk(acs: &mut File, len: usize, chunk: usize) -> io::Result<()> {
    let bytes: Vec<_> = (0..len)
        .map(|i| ((i * 19 + len) ^ (i >> 8) ^ (i >> 13)) as u8)
        .collect();
    assert_eq!(events(acs, IN | OUT, 0), OUT);
    let written = acs.write(&bytes)?;
    assert_eq!(written, len.min(65536));
    acs.write_all(&bytes[written..])?;
    let mut data = vec![0; chunk];
    let mut offset = 0;
    while offset < len {
        assert_eq!(events(acs, IN, 2000), IN, "poll for {len} at {offset}");
        let n = acs.read(&mut data)?;
        assert!(n > 0);
        assert_eq!(data[..n], bytes[offset..offset + n]);
        if chunk >= len && len <= 5120 {
            assert_eq!(n, len, "ten-packet bulk read");
        }
        offset += n;
    }
    Ok(())
}

fn halted_pipes(dev: &Path, acs: &mut File) -> io::Result<()> {
    let usb = usbfs(dev)?;
    // Request 0x7e exists only in the loopback gadget. The host must
    // notice each stall and recover without a USB reset or a second open.
    control(&usb, 0x7e, 0x80, &mut [])?;
    assert_eq!(events(acs, IN, 2000), ERR);
    assert_eq!(acs.read(&mut [0]).unwrap_err().raw_os_error(), Some(32));
    bulk(acs, 4097, 519)?;
    control(&usb, 0x7e, 0, &mut [])?;
    assert_eq!(acs.write(b"stalled")?, 7);
    assert_eq!(events(acs, IN, 2000), ERR);
    assert_eq!(acs.write(b"error").unwrap_err().raw_os_error(), Some(32));
    bulk(acs, 512, 128)?;
    println!("AVH-AOA-HALT-PASS");
    Ok(())
}

fn power_transitions(dev: &Path, acs: &mut File, hid: &mut File) -> io::Result<()> {
    assert!(dev.starts_with(DUMMY));
    let power = dev.join("power");
    let delay = power.join("autosuspend_delay_ms");
    let previous = fs::read_to_string(&delay)?;
    let set_power = |control: &str, state: &str| -> io::Result<()> {
        fs::write(power.join("control"), control)?;
        until(|| {
            fs::read_to_string(power.join("runtime_status"))
                .unwrap()
                .trim()
                == state
        });
        Ok(())
    };
    fs::write(&delay, "0")?;
    acs.write_all(b"partial transfer")?;
    assert_eq!(events(acs, IN, 2000), IN);
    let mut prefix = [0; 8];
    acs.read_exact(&mut prefix)?;
    assert_eq!(&prefix, b"partial ");
    set_power("auto", "suspended")?;
    assert_eq!(events(acs, IN | OUT, 0), 0);
    assert_eq!(open().unwrap_err().raw_os_error(), Some(113));
    assert_eq!(
        OpenOptions::new()
            .write(true)
            .open("/dev/aoaHID0")
            .unwrap_err()
            .raw_os_error(),
        Some(113)
    );
    assert_eq!(acs.read(&mut [0]).unwrap_err().raw_os_error(), Some(113));
    assert_eq!(acs.write(b"blocked").unwrap_err().raw_os_error(), Some(113));
    assert_eq!(
        hid.write(&[17, 0, 1]).unwrap_err().raw_os_error(),
        Some(113)
    );
    let id = 17u16;
    assert_eq!(unsafe { ioctl(hid.as_raw_fd(), 0x40045002, &id) }, -1);
    assert_eq!(io::Error::last_os_error().raw_os_error(), Some(113));
    set_power("on", "active")?;
    assert_eq!(events(acs, IN, 0), IN);
    let mut suffix = [0; 8];
    acs.read_exact(&mut suffix)?;
    assert_eq!(&suffix, b"transfer");
    bulk(acs, 1025, 133)?;

    // Suspend again with an empty receive buffer and a blocking reader.
    // Resume must rearm exactly one IN transfer on the existing open.
    let mut blocking = File::open("/dev/aoaACS0")?;
    let (tx, rx) = std::sync::mpsc::sync_channel(0);
    let reader = std::thread::spawn(move || {
        tx.send(()).unwrap();
        blocking.read(&mut [0; 1])
    });
    rx.recv().unwrap();
    sleep(Duration::from_millis(25));
    assert!(!reader.is_finished());
    set_power("auto", "suspended")?;
    until(|| reader.is_finished());
    assert_eq!(
        reader.join().unwrap().unwrap_err().raw_os_error(),
        Some(113)
    );
    set_power("on", "active")?;
    fs::write(delay, previous)?;
    bulk(acs, 5120, 5120)?;
    println!("AVH-AOA-PM-PASS");
    Ok(())
}

fn reset(dev: &Path, acs: &mut File) -> io::Result<()> {
    let usb = usbfs(dev)?;
    // USBDEVFS_RESET on the enumerated dummy device, with ACS still open.
    let rc = unsafe { ioctl(usb.as_raw_fd(), 0x5514, 0) };
    assert_eq!(rc, 0, "USBDEVFS_RESET: {}", io::Error::last_os_error());
    assert_eq!(events(acs, IN, 2000), ERR);
    assert_eq!(acs.read(&mut [0; 4]).unwrap_err().raw_os_error(), Some(32));
    bulk(acs, 1025, 2048)
}

fn check_hid(hid: &mut File) -> io::Result<()> {
    for (id, len, reports) in [
        (17u16, 141u16, &[7usize][..]),
        (0x8a11, 128, &[1, 63, 64, 65, 127, 128, 129, 255][..]),
    ] {
        let payload: Vec<u8> = (0..len as u8).collect();
        let fields = [id, len];
        let hdr = [
            u32::from(id) | (u32::from(len) << 16),
            payload.as_ptr() as u32,
        ];
        if id == 0x8a11 {
            // A report to the previous, unregistered ID must stall. The
            // synchronous registration below orders its completion before
            // the next write, without consuming the pending write error.
            assert_eq!(hid.write(&[17, 0, 0])?, 1);
        }
        assert_eq!(
            unsafe { ioctl(hid.as_raw_fd(), 0x40045000, fields.as_ptr()) },
            0
        );
        assert_eq!(
            unsafe { ioctl(hid.as_raw_fd(), 0x40085001, hdr.as_ptr()) },
            0
        );
        assert_eq!(
            hid.write(&id.to_le_bytes()).unwrap_err().raw_os_error(),
            Some(5)
        );
        if id == 0x8a11 {
            assert_eq!(
                hid.write(&[0x11, 0x8a, 0]).unwrap_err().raw_os_error(),
                Some(32)
            );
        }
        for &size in reports {
            let mut report = id.to_le_bytes().to_vec();
            report.extend(0..size as u8);
            assert_eq!(hid.write(&report)?, size);
        }
        assert_eq!(unsafe { ioctl(hid.as_raw_fd(), 0x40045002, &id) }, 0);
    }
    until(|| {
        fs::read_to_string("/sys/module/g_avh_lab/parameters/passed")
            .unwrap()
            .trim()
            == "Y"
    });
    Ok(())
}

fn shared_read(acs: &mut File) -> io::Result<()> {
    let mut other = open()?;
    acs.write_all(b"two opens")?;
    assert_eq!(events(&other, IN, 2000), IN);
    let mut prefix = [0; 4];
    other.read_exact(&mut prefix)?;
    assert_eq!(&prefix, b"two ");
    drop(other);
    assert_eq!(events(acs, IN, 0), IN);
    let mut suffix = [0; 5];
    acs.read_exact(&mut suffix)?;
    assert_eq!(&suffix, b"opens");
    Ok(())
}

fn unplug_while_reading() -> io::Result<()> {
    let mut blocking = File::open("/dev/aoaACS0")?;
    let (tx, rx) = std::sync::mpsc::sync_channel(0);
    let reader = std::thread::spawn(move || {
        tx.send(()).unwrap();
        blocking.read(&mut [0; 1])
    });
    rx.recv().unwrap();
    sleep(Duration::from_millis(25));
    assert!(!reader.is_finished());
    remove()?;
    until(|| reader.is_finished());
    // The dummy host can complete a pending URB with EPROTO before the
    // hub reports unplug. Stock read maps this to EIO. A reader woken
    // after the hub disconnect gets ENODEV directly.
    let error = reader.join().unwrap().unwrap_err().raw_os_error();
    assert!(
        matches!(error, Some(5) | Some(19)),
        "blocked read: {error:?}"
    );
    Ok(())
}

fn standard() -> io::Result<()> {
    let dev = fixture(0x2d00)?;
    let mut acs = open()?;
    shared_read(&mut acs)?;
    assert_eq!(events(&acs, IN | OUT, 0), OUT);
    assert_eq!(
        acs.read(&mut [0; 4]).unwrap_err().kind(),
        ErrorKind::WouldBlock
    );
    for len in [1, 63, 64, 511, 512, 513, 2048, 4096, 5120, 5121, 16384] {
        bulk(&mut acs, len, 97)?;
    }
    for len in [1024, 2049, 4096, 5120] {
        bulk(&mut acs, len, 8192)?;
    }
    bulk(&mut acs, 65537, 5137)?;
    let mut hid = OpenOptions::new()
        .write(true)
        .custom_flags(2048)
        .open("/dev/aoaHID0")?;
    power_transitions(&dev, &mut acs, &mut hid)?;
    check_hid(&mut hid)?;
    halted_pipes(&dev, &mut acs)?;
    println!("AVH-AOA USB major, HID class, shared opens, poll and ten-packet RX PASS");
    reset(&dev, &mut acs)?;
    // Reset reports EPIPE independently on each stream. The fixture has
    // already unregistered ID 17, so the next submitted report will stall.
    assert_eq!(hid.write(&[17, 0, 0]).unwrap_err().raw_os_error(), Some(32));
    assert_eq!(hid.write(&[17, 0, 0])?, 1);
    // A synchronous vendor request on the same endpoint acts as a barrier.
    // It also stalls and must not consume the asynchronous write error.
    let id = 17u16;
    assert_eq!(unsafe { ioctl(hid.as_raw_fd(), 0x40045002, &id) }, -1);
    assert_eq!(io::Error::last_os_error().raw_os_error(), Some(22));
    assert_eq!(hid.write(&[17, 0, 0]).unwrap_err().raw_os_error(), Some(32));
    bulk(&mut acs, 77, 77)?;
    println!("AVH-AOA independent ACS/HID reset and asynchronous HID stall PASS");
    drop(acs);
    let mut acs = open()?;
    bulk(&mut acs, 513, 600)?;
    println!("AVH-AOA reset error, recovery and close/reopen PASS");
    // Stop consuming the loopback stream. Once all 32 gadget buffers
    // fill, the host's 16 bounded asynchronous writes must back up.
    let block = vec![0x5a; 65536];
    let mut count = 0;
    loop {
        match acs.write(&block) {
            Ok(n) => {
                assert_eq!(n, block.len());
                count += 1;
                assert!(count <= 18);
            }
            Err(e) => {
                assert_eq!(e.kind(), ErrorKind::WouldBlock);
                break;
            }
        }
    }
    assert!(count >= 16);
    // Let the last completions run before testing the steady-state queue.
    while events(&acs, OUT, 100) == OUT {
        assert_eq!(acs.write(&block)?, block.len());
        count += 1;
        assert!(count <= 18);
    }
    assert_eq!(events(&acs, OUT, 0), 0);
    remove()?;
    assert_eq!(events(&acs, IN | OUT, 2000), ERR | HUP);
    assert_eq!(acs.read(&mut [0; 4]).unwrap_err().raw_os_error(), Some(19));
    assert_eq!(hid.write(&[17, 0, 0]).unwrap_err().raw_os_error(), Some(19));
    for (product, protocol) in [(0x2d01, 1), (0x2d04, 2), (0x2d05, 2)] {
        assert!(Command::new("/bin/busybox")
            .args([
                "insmod",
                "/lib/g_avh_lab.ko",
                &format!("product=0x{product:04x}"),
                &format!("protocol={protocol}")
            ])
            .status()?
            .success());
        negotiate(protocol)?;
        fixture(product)?;
        println!("AVH-AOA protocol {protocol} control negotiation and 18d1:{product:04x} re-enumeration PASS");
        let mut next = open()?;
        assert_eq!(acs.write(&[1]).unwrap_err().raw_os_error(), Some(19));
        assert_eq!(hid.write(&[17, 0, 0]).unwrap_err().raw_os_error(), Some(19));
        bulk(&mut next, 512, 1024)?;
        if protocol == 2 {
            let mut next_hid = OpenOptions::new().write(true).open("/dev/aoaHID0")?;
            check_hid(&mut next_hid)?;
        }
        unplug_while_reading()?;
        assert_eq!(events(&next, IN | OUT, 2000), ERR | HUP);
        assert_eq!(next.read(&mut [0; 4]).unwrap_err().raw_os_error(), Some(19));
    }
    println!("AVH-AOA bounded TX, disconnect, stale descriptors and four product IDs PASS");
    Ok(())
}

fn main() -> io::Result<()> {
    standard()?;
    assert!(Command::new("/bin/busybox")
        .args(["rmmod", "aoa_acs"])
        .status()?
        .success());
    for module in ["aoa-acs", "g_avh_lab"] {
        let mut cmd = Command::new("/bin/busybox");
        cmd.args(["insmod", &format!("/lib/{module}.ko"), "legacy_hid_index=1"]);
        if module == "aoa-acs" {
            cmd.arg("legacy_poll=1");
        }
        assert!(cmd.status()?.success());
    }
    fixture(0x2d00)?;
    let mut acs = open()?;
    assert_eq!(events(&acs, 0x145, 0), 0x44);
    acs.write_all(b"stock")?;
    assert_eq!(events(&acs, IN, 2000), IN);
    assert_eq!(events(&acs, 0x145, 0), 0x45);
    let mut bytes = [0; 5];
    acs.read_exact(&mut bytes)?;
    assert_eq!(&bytes, b"stock");
    drop(acs);
    check_hid(&mut OpenOptions::new().write(true).open("/dev/aoaHID0")?)?;
    remove()?;
    println!("AVH-AOA HID descriptor byte offsets and stock packet numbers PASS");
    println!("AVH-AOA-PASS");
    Ok(())
}
