// SPDX-License-Identifier: GPL-2.0-only
//! Exercise the port with a virtual UDC and host, inside an isolated VExpress guest.
use std::{
    ffi::{c_char, c_int, c_ulong, c_void},
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind, Read, Write},
    os::unix::{
        fs::{symlink, OpenOptionsExt},
        io::AsRawFd,
    },
    path::{Path, PathBuf},
    process::Command,
    thread::sleep,
    time::{Duration, Instant},
};

#[cfg(panasonic)]
mod uac2;

extern "C" {
    fn mount(
        src: *const c_char,
        dir: *const c_char,
        kind: *const c_char,
        flags: c_ulong,
        data: *const c_void,
    ) -> c_int;
    fn ioctl(fd: c_int, cmd: c_ulong, ...) -> c_int;
    fn poll(descriptors: *mut PollFd, count: c_ulong, timeout: c_int) -> c_int;
}

#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

#[repr(C)]
struct Bulk {
    ep: u32,
    len: u32,
    timeout_ms: u32,
    data: *mut u8,
}

const _: () = assert!(size_of::<Bulk>() == 16);
// linux/usbdevice_fs.h, ARM EABI
const CLAIM: c_ulong = 0x8004_550f;
const BULK: c_ulong = 0xc010_5502;
const SET_INTERFACE: c_ulong = 0x8008_5504;
const UDC: &str = "dummy_udc.0";

fn checked(ret: c_int) -> i32 {
    assert!(
        ret >= 0,
        "USB syscall failed: {}",
        io::Error::last_os_error()
    );
    ret
}

fn wait_for<T>(label: &str, test: impl Fn() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(value) = test() {
            return value;
        }
        assert!(start.elapsed().as_secs() < 8, "Timeout: {label}");
        sleep(Duration::from_millis(25));
    }
}

fn configure(second: &str) -> io::Result<()> {
    fs::create_dir("configs/c.1")?;
    fs::write("configs/c.1/bmAttributes", "0xc0")?;
    fs::create_dir("functions/iap2.avh")?;
    fs::create_dir(format!("functions/{second}.avh"))?;
    if second == "uac2" {
        let dir = Path::new("functions/uac2.avh");
        for channel in ["c", "p"] {
            for (key, value) in [
                ("srate", "44100"),
                ("ssize", "2"),
                ("chmask", "3"),
                ("hs_bint", "4"),
                ("mute_present", "0"),
                ("volume_present", "0"),
            ] {
                fs::write(dir.join(format!("{channel}_{key}")), value)
                    .unwrap_or_else(|e| panic!("setting {channel}_{key}: {e}"));
            }
        }
        fs::write(dir.join("c_sync"), "adaptive")?;
    }
    for name in ["iap2", second] {
        symlink(
            fs::canonicalize(format!("functions/{name}.avh"))?,
            format!("configs/c.1/{name}.avh"),
        )?;
    }
    Ok(())
}

fn host_device() -> Option<PathBuf> {
    for dev in fs::read_dir("/sys/bus/usb/devices").ok()?.flatten() {
        let path = dev.path().canonicalize().ok()?;
        if !path.starts_with("/sys/devices/platform/dummy_hcd.0") {
            continue;
        }
        let attr = |name: &str| fs::read_to_string(path.join(name)).unwrap_or_default();
        if attr("idVendor").trim() == "0525"
            && attr("idProduct").trim() == "a4a1"
            && attr("bConfigurationValue").trim() == "1"
        {
            return Some(path);
        }
    }
    None
}

fn descriptors(mut packet: &[u8]) -> impl Iterator<Item = &[u8]> {
    std::iter::from_fn(move || {
        let len = *packet.first()? as usize;
        assert!((2..=packet.len()).contains(&len));
        let (d, rest) = packet.split_at(len);
        packet = rest;
        Some(d)
    })
}

fn verify_descriptors(bytes: &[u8], second: &str, max_packet: u16) -> (u8, u8) {
    let mut input = None;
    let mut output = None;
    let mut iap = false;
    let mut association = false;
    let mut companion = false;
    for d in descriptors(bytes) {
        match d[1] {
            11 if d[2] == 0 => association = d == [8, 11, 0, 1, 0xff, 0xf0, 0, 0],
            4 => {
                iap = d[2] == 0;
                if iap {
                    assert_eq!(d[3..8], [0, 2, 0xff, 0xf0, 0]);
                } else if d[2] == 1 {
                    companion = match second {
                        "ncm" => d[5..7] == [2, 13],
                        "uac2" => d[5..8] == [1, 1, 0x20],
                        _ => unreachable!(),
                    };
                }
            }
            5 if iap => {
                let [lo, hi] = max_packet.to_le_bytes();
                assert_eq!(d[3..7], [2, lo, hi, 0]);
                if d[2] & 0x80 != 0 {
                    input = Some(d[2])
                } else {
                    output = Some(d[2])
                }
            }
            _ => {}
        }
    }
    assert!(association && companion);
    (input.unwrap(), output.unwrap())
}

fn bulk(host: &File, ep: u8, bytes: &mut [u8]) {
    let mut transfer = Bulk {
        ep: ep.into(),
        len: bytes.len() as u32,
        timeout_ms: 2000,
        data: bytes.as_mut_ptr(),
    };
    // The synchronous usbfs call finishes before the borrowed slice can expire.
    let n = checked(unsafe { ioctl(host.as_raw_fd(), BULK, &mut transfer) });
    assert_eq!(n as usize, bytes.len());
}

fn poll_mask(dev: &File, events: i16, timeout: i32) -> i16 {
    let mut fd = PollFd {
        fd: dev.as_raw_fd(),
        events,
        revents: 0,
    };
    checked(unsafe { poll(&mut fd, 1, timeout) });
    fd.revents
}

fn ready(dev: &File, events: i16, label: &str) {
    assert_eq!(poll_mask(dev, events, 2000), events, "{label}");
}

// Send an experimental EtherType over the virtual USB cable, without IP routes.
fn ncm_frames() -> io::Result<()> {
    use std::os::fd::FromRawFd;
    extern "C" {
        fn socket(domain: i32, kind: i32, protocol: i32) -> i32;
        fn bind(fd: i32, address: *const Link, len: u32) -> i32;
    }
    #[repr(C)]
    struct Link {
        family: u16,
        protocol: u16,
        ifindex: i32,
        padding: [u8; 12],
    }
    const AF_PACKET: u16 = 17;
    const ETH_TEST: u16 = 0x88b5;
    let endpoint = |name: &str, controller: &str| -> io::Result<File> {
        let dev = fs::canonicalize(format!("/sys/class/net/{name}"))?;
        assert!(dev.starts_with(controller));
        let address = Link {
            family: AF_PACKET,
            protocol: ETH_TEST.to_be(),
            ifindex: fs::read_to_string(dev.join("ifindex"))?
                .trim()
                .parse()
                .unwrap(),
            padding: [0; 12],
        };
        let fd = checked(unsafe { socket(AF_PACKET.into(), 3, 0) }); // SOCK_RAW
        let link = unsafe { File::from_raw_fd(fd) };
        let mut ifreq = [0u8; 32];
        ifreq[..name.len()].copy_from_slice(name.as_bytes());
        checked(unsafe { ioctl(fd, 0x8913, ifreq.as_mut_ptr()) }); // SIOCGIFFLAGS
        ifreq[16] |= 1; // IFF_UP
        checked(unsafe { ioctl(fd, 0x8914, ifreq.as_ptr()) }); // SIOCSIFFLAGS
        checked(unsafe { bind(fd, &address, size_of::<Link>() as u32) });
        Ok(link)
    };
    wait_for("CDC-NCM netdevs", || {
        (Path::new("/sys/class/net/usb0").exists() && Path::new("/sys/class/net/usb1").exists())
            .then_some(())
    });
    // Open the host first. usbnet_open arms the status interrupt before
    // setting EVENT_DEV_OPEN. If the gadget has already queued CONNECT,
    // the link worker can run too early and ignore the only "up" event.
    // Only bring up the gadget once the host ioctl has returned.
    let host = endpoint("usb1", "/sys/devices/platform/dummy_hcd.0")?;
    let gadget = endpoint("usb0", "/sys/devices/platform/dummy_udc.0")?;
    // SIOCSIFFLAGS starts NCM notifications. usbnet schedules its RX queue
    // only after the host processes CONNECT, and linkwatch activates the
    // transmit queue asynchronously. Wait for both ends before the first
    // packet, then send from the host while its RX queue is being filled.
    wait_for("CDC-NCM usb0 and usb1 link up", || {
        for name in ["usb0", "usb1"] {
            let dev = Path::new("/sys/class/net").join(name);
            if fs::read_to_string(dev.join("carrier")).ok()?.trim() != "1"
                || fs::read_to_string(dev.join("operstate")).ok()?.trim() != "up"
            {
                return None;
            }
        }
        Some(())
    });
    for (mut sender, mut receiver, a, b, label) in [
        (&host, &gadget, 2, 1, "CDC-NCM host to gadget"),
        (&gadget, &host, 1, 2, "CDC-NCM gadget to host"),
    ] {
        let mut frame = [0x5a; 128];
        frame[..14].copy_from_slice(&[2, 0x90, 0, 0, 0, b, 2, 0x90, 0, 0, 0, a, 0x88, 0xb5]);
        assert_eq!(sender.write(&frame)?, frame.len());
        ready(receiver, 1, label);
        let mut packet = [0; 256];
        let n = receiver.read(&mut packet)?;
        assert_eq!(&packet[..n], &frame);
    }
    println!("AVH-USB g_carplay CDC-NCM frames in both directions PASS");
    Ok(())
}

fn exercise(legacy: bool, max_packet: u16, stale: Option<File>) -> io::Result<File> {
    if legacy {
        assert!(Command::new("/bin/busybox")
            .args([
                "insmod",
                "/lib/g_carplay.ko",
                "idVendor=0x0525",
                "idProduct=0xa4a1",
                "iProduct=AVH-Lab",
                "qmult=5",
                "dev_addr=02:90:00:00:00:01",
                "host_addr=02:90:00:00:00:02"
            ])
            .status()?
            .success());
        assert_eq!(
            fs::read_to_string("/sys/module/g_carplay/parameters/dev_addr")?.trim(),
            "02:90:00:00:00:01"
        );
    } else {
        configure("ncm")?;
        fs::write("UDC", UDC)?;
    }
    let dev = wait_for("dummy host enumeration", host_device);
    let speed = if max_packet == 64 { "12" } else { "480" };
    assert_eq!(fs::read_to_string(dev.join("speed"))?.trim(), speed);
    if legacy {
        assert_eq!(fs::read_to_string(dev.join("product"))?.trim(), "AVH-Lab");
    }
    assert!(fs::read_to_string("/proc/devices")?
        .lines()
        .any(|s| s.ends_with(" USB iap2 gadget")));
    let (input, output) =
        verify_descriptors(&fs::read(dev.join("descriptors"))?, "ncm", max_packet);
    let num = |key: &str| {
        fs::read_to_string(dev.join(key))
            .unwrap()
            .trim()
            .parse::<u32>()
            .unwrap()
    };
    let host = OpenOptions::new().read(true).write(true).open(format!(
        "/dev/bus/usb/{:03}/{:03}",
        num("busnum"),
        num("devnum")
    ))?;
    let mut intf = 0u32;
    checked(unsafe { ioctl(host.as_raw_fd(), CLAIM, &mut intf) });
    let open = || {
        OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(0x800)
            .open("/dev/iap2")
    };
    let mut port = open()?;
    assert_eq!(open().unwrap_err().raw_os_error(), Some(16));
    if let Some(mut stale) = stale {
        ready(&stale, 16, "old iap2 descriptor");
        assert_eq!(stale.write(&[1]).unwrap_err().raw_os_error(), Some(19));
        assert_eq!(
            stale.read(&mut [0; 8]).unwrap_err().raw_os_error(),
            Some(19)
        );
    }
    let (tx, rx) = if legacy {
        (0x041, 0x104)
    } else {
        (0x104, 0x041)
    };
    assert_eq!(poll_mask(&port, tx | rx, 0), tx);
    assert_eq!(
        port.read(&mut [0; 8]).unwrap_err().kind(),
        ErrorKind::WouldBlock
    );
    // A short read consumes exactly one queued OUT request on the stock ABI.
    bulk(&host, output, &mut [0x7a; 23]);
    ready(&port, rx, "iap2 short RX");
    let mut prefix = [0; 7];
    assert_eq!(port.read(&mut prefix)?, prefix.len());
    assert_eq!(prefix, [0x7a; 7]);
    assert_eq!(poll_mask(&port, tx | rx, 0), tx);
    // SET_INTERFACE(0,0) must flush stale data and re-arm both endpoints.
    bulk(&host, output, &mut [0x5a; 13]);
    ready(&port, rx, "iap2 before reset");
    let mut interface = [0u32; 2];
    checked(unsafe { ioctl(host.as_raw_fd(), SET_INTERFACE, interface.as_mut_ptr()) });
    assert_eq!(poll_mask(&port, tx | rx, 0), tx);
    for len in [1, 63, 64, 65, 511, 512, 513] {
        let mut data: Vec<u8> = (0..len).map(|n| (n * 7 + len) as u8).collect();
        let want = len.min(512);
        ready(&port, tx, "iap2 TX");
        assert_eq!(port.write(&data)?, want);
        let mut got = vec![0; want];
        bulk(&host, input, &mut got);
        assert_eq!(got, data[..want]);
        data[0] ^= 0xff;
        bulk(&host, output, &mut data[..want]);
        if want < 512 && want % usize::from(max_packet) == 0 {
            // End a full-size FS packet with an explicit short packet.
            bulk(&host, output, &mut []);
        }
        ready(&port, rx, "iap2 RX");
        assert_eq!(port.read(&mut got)?, want);
        assert_eq!(got, data[..want]);
    }
    if legacy {
        ncm_frames()?;
        #[cfg(panasonic)]
        uac2::ncm(&host, &fs::read(dev.join("descriptors"))?);
    }
    drop(host);
    if legacy {
        assert!(Command::new("/bin/busybox")
            .args(["rmmod", "g_carplay"])
            .status()?
            .success());
    } else {
        fs::write("UDC", "\n")?;
    }
    ready(&port, 16, "iap2 unbind");
    assert_eq!(port.read(&mut [0; 8]).unwrap_err().raw_os_error(), Some(19));
    wait_for("device removal", || (!dev.exists()).then_some(()));
    if !legacy {
        for name in ["ncm", "iap2"] {
            fs::remove_file(format!("configs/c.1/{name}.avh"))?;
            fs::remove_dir(format!("functions/{name}.avh"))?;
        }
        fs::remove_dir("configs/c.1")?;
    }
    let mode = if legacy { "g_carplay" } else { "configfs" };
    println!("AVH-USB {mode} iap2+ncm {speed} Mbps bulk, poll, reset and unbind PASS");
    Ok(port)
}

fn main() -> io::Result<()> {
    assert!(fs::read("/proc/device-tree/compatible")?
        .split(|b| *b == 0)
        .any(|s| s == b"arm,vexpress"));
    assert!(fs::canonicalize(format!("/sys/class/udc/{UDC}"))?
        .starts_with("/sys/devices/platform/dummy_udc.0"));
    assert_eq!(fs::read_dir("/sys/class/udc")?.count(), 1);
    fs::create_dir("/tmp/avh-usb")?;
    checked(unsafe {
        mount(
            c"configfs".as_ptr(),
            c"/tmp/avh-usb".as_ptr(),
            c"configfs".as_ptr(),
            0,
            std::ptr::null(),
        )
    });
    fs::create_dir("/tmp/avh-usb/usb_gadget/avh")?;
    std::env::set_current_dir("/tmp/avh-usb/usb_gadget/avh")?;
    fs::write("idVendor", "0x0525")?;
    fs::write("idProduct", "0xa4a1")?;
    fs::write("bcdUSB", "0x0200")?;
    fs::write("max_speed", "full-speed")?;
    let full = exercise(false, 64, None)?;
    fs::write("max_speed", "high-speed")?;
    let high = exercise(false, 512, Some(full))?;
    drop(exercise(true, 512, Some(high))?);
    // Keep the generic configfs capability check separate from g_iap2.
    configure("uac2")?;
    for stream in ["p", "c"] {
        for (suffix, value) in [
            ("srate", "44100"),
            ("ssize", "2"),
            ("chmask", "3"),
            ("hs_bint", "4"),
        ] {
            let got = fs::read_to_string(format!("functions/uac2.avh/{stream}_{suffix}"))?;
            assert_eq!(got.trim(), value);
        }
    }
    println!("AVH-USB iap2+uac2 configfs settings PASS");
    #[cfg(panasonic)]
    uac2::exercise()?;
    println!("AVH-USB-PASS");
    Ok(())
}
