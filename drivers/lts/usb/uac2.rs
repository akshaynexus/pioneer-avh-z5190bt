// SPDX-License-Identifier: GPL-2.0-only
//! Drive the Panasonic RAM bus, the real g_iap2 composite and ALSA capture.
use super::*;

#[repr(C)]
struct Packet {
    ep: u8,
    speed: u8,
    length: u16,
    setup: [u16; 4],
    data: [u8; 512],
}

const _: () = assert!(size_of::<Packet>() == 524);

struct Host {
    file: File,
    speed: u8,
}

impl Host {
    fn bus_event(&self, cmd: c_ulong, state: &str) -> io::Result<()> {
        checked(unsafe { ioctl(self.file.as_raw_fd(), cmd, 0) });
        let actual = fs::read_to_string("/sys/class/udc/avh-pan-host/state")?;
        assert_eq!(actual.trim(), state);
        Ok(())
    }

    fn xfer(&self, ep: u8, setup: [u16; 4], data: &[u8]) -> io::Result<Vec<u8>> {
        let bytes = self.transfer(ep, setup, data)?;
        assert_eq!(bytes.len(), data.len(), "endpoint {ep:x}, setup {setup:x?}");
        Ok(bytes)
    }

    fn transfer(&self, ep: u8, setup: [u16; 4], data: &[u8]) -> io::Result<Vec<u8>> {
        let mut packet = Packet {
            ep,
            speed: self.speed,
            length: data.len() as u16,
            setup,
            data: [0; 512],
        };
        packet.data[..data.len()].copy_from_slice(data);
        // PAN_HOST_PACKET in panasonic_lab.c. All host requests are synchronous.
        let n = unsafe { ioctl(self.file.as_raw_fd(), 0xc20c5001, &mut packet) };
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        assert!(n as usize <= data.len());
        Ok(packet.data[..n as usize].to_vec())
    }

    fn control(&self, request: u16, value: u16, index: u16, data: &[u8]) -> Vec<u8> {
        let setup = [request, value, index, data.len() as u16];
        self.xfer(0, setup, data)
            .unwrap_or_else(|e| panic!("Panasonic control {setup:x?}: {e}"))
    }

    fn enumerate(&self) -> (u8, u8, u8) {
        let device = self.control(0x0680, 0x0100, 0, &[0; 18]);
        assert_eq!(
            &device[..12],
            &[18, 1, 0, 2, 0, 0, 0, 64, 0x25, 5, 0xa1, 0xa4]
        );
        self.control(0x0500, 4, 0, &[]);
        let header = self.control(0x0680, 0x0200, 0, &[0; 9]);
        assert_eq!(header[4..6], [4, 1]);
        let n = u16::from_le_bytes([header[2], header[3]]) as usize;
        let config = self.control(0x0680, 0x0200, 0, &vec![0; n]);
        assert_eq!(&config[..9], header);
        let high = self.speed == 3;
        let (input, output) = verify_descriptors(&config, "uac2", if high { 512 } else { 64 });
        let mut clocks = Vec::new();
        let mut terminals = Vec::new();
        let mut audio = Vec::new();
        let mut interfaces = Vec::new();
        let mut iface = 0;
        let mut stereo = false;
        let mut pcm16 = false;
        for d in descriptors(&config) {
            match d[1] {
                4 => {
                    iface = d[2];
                    interfaces.push((iface, d[3], d[4]));
                }
                0x24 if iface == 1 && d[2] == 0x0a => {
                    assert_eq!(d[4..7], [1, 7, 0]);
                    clocks.push(d[3]);
                    let name = self.control(0x0680, 0x0300 | u16::from(d[7]), 0x0409, &[0; 16]);
                    let label: Vec<_> = "44100Hz"
                        .encode_utf16()
                        .flat_map(u16::to_le_bytes)
                        .collect();
                    assert_eq!(name[..2], [16, 3]);
                    assert_eq!(name[2..], label);
                }
                0x24 if iface == 1 && matches!(d[2], 2 | 3) => {
                    terminals.push((d[3], u16::from_le_bytes([d[4], d[5]])));
                }
                0x24 if iface == 2 && d[2] == 1 => {
                    stereo = d[3..] == [1, 0, 1, 1, 0, 0, 0, 2, 3, 0, 0, 0, 0];
                }
                0x24 if iface == 2 && d[2] == 2 => pcm16 = d[3..] == [1, 2, 16],
                5 if iface != 0 => {
                    assert_eq!(iface, 2);
                    assert_eq!(d[2] & 0x80, 0);
                    assert_eq!(d[3..], [9, 192, 0, if high { 4 } else { 1 }]);
                    audio.push(d[2]);
                }
                _ => {}
            }
        }
        assert_eq!(
            interfaces,
            [(0, 0, 2), (1, 0, 0), (2, 0, 0), (2, 1, 1), (3, 0, 0)]
        );
        assert_eq!(audio.len(), 1);
        assert_eq!(clocks, [6, 5]);
        assert_eq!(terminals, [(1, 0x101), (2, 0x200), (4, 0x101), (3, 0x300)]);
        assert!(stereo && pcm16);
        self.control(0x0900, 1, 0, &[]);
        assert_eq!(self.control(0x0880, 0, 0, &[0]), [1]);
        (input, output, audio[0])
    }

    fn clocks(&self) {
        // Requests and replies from the original ARM class handler.
        const CASES: &[(u16, u16, u16, &[u8])] = include!(env!("AVH_UAC2_CLOCKS"));
        assert_eq!(CASES.len(), 17);
        for &(request, selector, index, data) in CASES {
            if request & 0x80 != 0 {
                let reply = self.control(request, selector, index, &vec![0; data.len()]);
                assert_eq!(reply, data, "UAC2 request {request:x} clock {index:x}");
            } else {
                self.control(request, selector, index, data);
            }
        }
    }
}

fn capture(rate: u32) -> io::Result<File> {
    // Discover the USB gadget's card even with all Gerda cards loaded.
    let mut node = None;
    for entry in fs::read_dir("/sys/class/sound")? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().ends_with("D0c")
            && entry
                .path()
                .canonicalize()?
                .starts_with("/sys/devices/virtual/misc/avh-pan-host")
        {
            assert!(node.replace(entry.file_name()).is_none());
        }
    }
    let pcm = OpenOptions::new()
        .read(true)
        .custom_flags(0x800)
        .open(Path::new("/dev/snd").join(node.expect("Panasonic UAC2 capture")))?;
    // ARM32 snd_pcm_hw_params, interleaved S16_LE, four 10 ms periods.
    let mut params = [0u32; 151];
    params[1] = 1 << 3;
    params[9] = 1 << 2;
    params[17] = 1;
    for interval in params[65..101].chunks_exact_mut(3) {
        interval[1] = u32::MAX;
    }
    for (param, value) in [(10, 2), (11, rate), (13, rate / 100), (15, 4)] {
        let off = 65 + (param - 8) * 3;
        params[off..off + 3].copy_from_slice(&[value, value, 4]);
    }
    params[128] = u32::MAX;
    checked(unsafe { ioctl(pcm.as_raw_fd(), 0xc25c4111, params.as_mut_ptr()) });
    checked(unsafe { ioctl(pcm.as_raw_fd(), 0x4140, 0) }); // PREPARE
    checked(unsafe { ioctl(pcm.as_raw_fd(), 0x4142, 0) }); // START
    Ok(pcm)
}

fn stream(host: &Host, rate: u32, eps: (u8, u8, u8), port: &mut File) -> io::Result<()> {
    let (input, output, iso) = eps;
    host.control(0x0121, 0x100, 0x501, &rate.to_le_bytes());
    assert_eq!(
        host.control(0x01a1, 0x100, 0x501, &[0; 4]),
        rate.to_le_bytes()
    );
    host.control(0x0b01, 1, 2, &[]);
    assert_eq!(host.control(0x0a81, 0, 2, &[0]), [1]);
    assert_eq!(
        host.xfer(iso, [0; 4], &[0; 193])
            .unwrap_err()
            .raw_os_error(),
        Some(90) // EMSGSIZE
    );
    let mut pcm = capture(rate)?;
    // Read through a complete ALSA ring wrap and exercise both iAP2
    // endpoints while the streaming alternate is active.
    for block in 0..6u32 {
        let mut expected = Vec::new();
        for ms in block * 10..block * 10 + 10 {
            let mut packet = Vec::new();
            for i in ms * rate / 1000..(ms + 1) * rate / 1000 {
                let sample = (i * 97 + rate) as u16;
                packet.extend(sample.to_le_bytes());
                packet.extend((!sample).to_le_bytes());
            }
            host.xfer(iso, [0; 4], &packet)?;
            expected.extend(packet);
        }
        let message = [0xa5, block as u8, 0x77];
        host.xfer(output, [0; 4], &message)?;
        ready(port, 0x104, "g_iap2 host OUT");
        let mut received = [0; 3];
        port.read_exact(&mut received)?;
        assert_eq!(received, message);
        ready(port, 0x041, "g_iap2 device IN");
        port.write_all(&message)?;
        assert_eq!(host.xfer(input, [0; 4], &[0; 3])?, message);
        ready(&pcm, 1, "UAC2 ALSA capture");
        let mut actual = vec![0; expected.len()];
        pcm.read_exact(&mut actual)?;
        assert_eq!(actual, expected);
    }
    drop(pcm);
    host.control(0x0b01, 0, 2, &[]);
    assert_eq!(host.control(0x0a81, 0, 2, &[0]), [0]);
    assert_eq!(
        host.xfer(iso, [0; 4], &[0; 4]).unwrap_err().raw_os_error(),
        Some(19)
    );
    Ok(())
}

fn module(args: &[&str]) -> io::Result<()> {
    assert!(
        Command::new("/bin/busybox").args(args).status()?.success(),
        "{args:?}"
    );
    Ok(())
}

fn irq_count() -> io::Result<Option<u32>> {
    let irqs = fs::read_to_string("/proc/interrupts")?;
    Ok(irqs
        .lines()
        .find(|line| line.ends_with("avh-pan-ram"))
        .map(|line| {
            line.split_whitespace()
                .skip(1)
                .map_while(|word| word.parse::<u32>().ok())
                .sum()
        }))
}

fn bus_recovery(host: &Host, eps: (u8, u8, u8), port: &mut File) -> io::Result<()> {
    const RESET: c_ulong = 0x5002;
    const SUSPEND: c_ulong = 0x5003;
    const RESUME: c_ulong = 0x5004;
    let (input, _, iso) = eps;

    // A suspended bus retains the queued IN request for the next token.
    let pending = [0x33, 0x22, 0x11];
    port.write_all(&pending)?;
    host.bus_event(SUSPEND, "suspended")?;
    assert_eq!(
        host.xfer(input, [0; 4], &[0; 3])
            .unwrap_err()
            .raw_os_error(),
        Some(11)
    );
    host.bus_event(RESUME, "configured")?;
    assert_eq!(host.xfer(input, [0; 4], &[0; 3])?, pending);

    // A reset drains both bulk directions and the active ISO request pool,
    // returns to address zero and forces fresh enumeration.
    host.control(0x0b01, 1, 2, &[]);
    port.write_all(&pending)?;
    host.bus_event(RESET, "default")?;
    ready(port, 16, "iAP2 hangup on bus reset");
    for ep in [input, iso] {
        assert_eq!(
            host.xfer(ep, [0; 4], &[0; 3]).unwrap_err().raw_os_error(),
            Some(19)
        );
    }
    assert_eq!(host.enumerate(), eps);
    assert_eq!(
        host.xfer(input, [0; 4], &[0; 3])
            .unwrap_err()
            .raw_os_error(),
        Some(11)
    );
    ready(port, 0x041, "iAP2 ready after re-enumeration");
    Ok(())
}

fn cancel_iap(host: &Host, port: &mut File, input: u8, output: u8) -> io::Result<()> {
    port.write_all(&[0x33; 17])?;
    checked(unsafe { ioctl(host.file.as_raw_fd(), 0x5005, 0) });
    assert_eq!(
        host.xfer(input, [0; 4], &[0; 17])
            .unwrap_err()
            .raw_os_error(),
        Some(104)
    );
    ready(port, 0x041, "iAP2 IN reusable after host cancellation");
    port.write_all(&[0x44; 17])?;
    assert_eq!(host.xfer(input, [0; 4], &[0; 17])?, [0x44; 17]);
    host.xfer(output, [0; 4], &[0x55; 19])?;
    let mut reply = [0; 19];
    port.read_exact(&mut reply)?;
    assert_eq!(reply, [0x55; 19]);
    Ok(())
}

pub(super) fn ncm(host: &File, config: &[u8]) {
    let mut matched = 0;
    for d in descriptors(config) {
        match (d[1], d[2]) {
            (0x24, 0) => {
                assert_eq!(d, [5, 0x24, 0, 0x10, 1]);
                matched |= 1;
            }
            (0x24, 0x0f) => {
                assert_eq!(d[8..10], 1514u16.to_le_bytes());
                matched |= 2;
            }
            (0x24, 0x1a) => {
                assert_eq!(d, [6, 0x24, 0x1a, 0, 1, 0x11]);
                matched |= 4;
            }
            (5, _) if d[3] == 3 => {
                assert_eq!(d[4..7], [16, 0, 9]);
                matched |= 8;
            }
            _ => {}
        }
    }
    assert_eq!(matched, 15);
    // The virtual CDC host already exchanged Ethernet frames. Claim its
    // control interface now so usbfs can exercise the same class requests.
    let mut claim = [0u32; 66];
    claim[0] = 1;
    checked(unsafe { ioctl(host.as_raw_fd(), 0x8108551b, claim.as_mut_ptr()) });
    #[repr(C)]
    struct Control {
        setup: [u16; 4],
        timeout: u32,
        bytes: *mut u8,
    }
    const CASES: &[(u16, u16, &[u8])] = include!(env!("AVH_NCM_REQUESTS"));
    assert_eq!(CASES.len(), 9);
    for &(request, len, data) in CASES {
        let mut bytes = vec![0; len as usize];
        if request & 0x80 == 0 {
            bytes.copy_from_slice(data);
        }
        let mut ctrl = Control {
            setup: [request, 0, 1, len],
            timeout: 2000,
            bytes: bytes.as_mut_ptr(),
        };
        let n = checked(unsafe { ioctl(host.as_raw_fd(), 0xc0105500, &mut ctrl) });
        assert_eq!(&bytes[..n as usize], data);
    }
    println!("AVH-USB g_carplay descriptors and 9 ARM NCM requests PASS");
}

fn check_release() {
    let remaining = wait_for("Panasonic UDC release", || {
        let n = fs::read_to_string("/sys/module/panasonic_udc/parameters/requests_left")
            .unwrap()
            .trim()
            .parse::<i32>()
            .unwrap();
        (n != -1).then_some(n)
    });
    assert_eq!(remaining, 0, "unreleased USB requests");
}

// Moving the NCM netdev back to the virtual bus must release its old
// parent, including the sysfs class directory. Exercise both lifetimes
// and require the next open to acquire the same exclusive RAM controller.
fn ncm_reconnect() -> io::Result<()> {
    for unbind_first in [true, false] {
        let host = Host {
            file: File::open("/dev/avh-pan-host")?,
            speed: 3,
        };
        module(&[
            "insmod",
            "/lib/g_carplay.ko",
            "dev_addr=02:90:00:00:00:01",
            "host_addr=02:90:00:00:00:02",
        ])?;
        let device = host.control(0x0680, 0x0100, 0, &[0; 18]);
        assert_eq!(&device[8..12], &[0x25, 5, 0xa1, 0xa4]);
        host.control(0x0500, 4, 0, &[]);
        let header = host.control(0x0680, 0x0200, 0, &[0; 9]);
        let len = u16::from_le_bytes([header[2], header[3]]) as usize;
        let config = host.control(0x0680, 0x0200, 0, &vec![0; len]);
        verify_descriptors(&config, "ncm", 512);
        host.control(0x0900, 1, 0, &[]);
        let ntb = host.control(0x80a1, 0, 1, &[0; 28]);
        assert_eq!(&ntb[4..8], &2048u32.to_le_bytes());
        assert_eq!(&ntb[16..20], &3072u32.to_le_bytes());
        if unbind_first {
            module(&["rmmod", "g_carplay"])?;
        }
        drop(host);
        if !unbind_first {
            module(&["rmmod", "g_carplay"])?;
        }
        check_release();
        assert_eq!(irq_count()?, None);
        assert_eq!(fs::read_dir("/sys/class/udc")?.count(), 0);
    }
    println!("AVH-UDC-NCM-RELEASE-PASS");
    Ok(())
}

pub(super) fn exercise() -> io::Result<()> {
    // The legacy composite binds the first UDC, so leave exactly one
    // registered. Restore dummy_hcd for the following AOA guest tests.
    module(&["rmmod", "dummy_hcd"])?;
    ncm_reconnect()?;
    for speed in [2, 3] {
        assert_eq!(fs::read_dir("/sys/class/udc")?.count(), 0);
        assert_eq!(irq_count()?, None);
        let host = Host {
            file: File::open("/dev/avh-pan-host")?,
            speed,
        };
        assert_eq!(
            File::open("/dev/avh-pan-host").unwrap_err().raw_os_error(),
            Some(16)
        );
        assert!(fs::canonicalize("/sys/class/udc/avh-pan-host")?
            .starts_with("/sys/devices/virtual/misc/avh-pan-host"));
        module(&["insmod", "/lib/g_iap2.ko"])?;
        let eps = host.enumerate();
        host.clocks();
        let mut port = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(0x800)
            .open("/dev/iap2")?;
        cancel_iap(&host, &mut port, eps.0, eps.1)?;
        stream(&host, 44100, eps, &mut port)?;
        bus_recovery(&host, eps, &mut port)?;
        stream(&host, 48000, eps, &mut port)?;
        if speed == 2 {
            host.control(0x0900, 0, 0, &[]);
            ready(&port, 16, "deconfigured UAC2+iAP2");
        } else {
            // Unplug with ISO requests and an iAP2 write still queued.
            host.control(0x0b01, 1, 2, &[]);
            port.write_all(&[0x5a; 512])?;
        }
        let irqs = irq_count()?.expect("Panasonic software IRQ");
        assert!(irqs >= 120);
        drop(host);
        assert_eq!(irq_count()?, None);
        ready(&port, 16, "disconnected UAC2+iAP2");
        assert_eq!(port.write(&[1]).unwrap_err().raw_os_error(), Some(19));
        module(&["rmmod", "g_iap2"])?;
        check_release();
        let mbps = if speed == 2 { 12 } else { 480 };
        println!(
            "AVH-USB Panasonic RAM g_iap2 {mbps} Mbps, {irqs} IRQs, 17 ARM clock cases, \
             44100/48000 Hz stereo capture and iAP2 bulk PASS"
        );
    }
    module(&["rmmod", "panasonic_udc"])?;
    assert!(!Path::new("/sys/module/panasonic_udc").exists());
    println!("AVH-UDC-IRQ-PASS");
    module(&["insmod", "/lib/dummy_hcd.ko"])?;
    assert_eq!(fs::read_dir("/sys/class/udc")?.count(), 1);
    println!("AVH-UAC2-PASS");
    Ok(())
}
