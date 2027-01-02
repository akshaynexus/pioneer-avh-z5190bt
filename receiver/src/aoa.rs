//! Android Open Accessory bulk transport on a private virtual root port.
//! The only bytes crossing the phone socket are the end-to-end AAP stream.
//! Pioneer's reader requires whole AAP frames in every USB transfer, so the
//! frame lengths are read here. Payloads stay encrypted end to end.
//! The local kernel's USB/IP requests and the descriptor table stay local.
//! References: Linux 3.14.19 drivers/staging/usbip, Linux 6.18 drivers/usb/usbip
//! and AOSP AOA 1.0.
use super::{require, Result};
use std::{
    collections::VecDeque,
    fs,
    io::{self, Read, Write},
    net::{Shutdown, TcpStream},
    os::{
        fd::{AsRawFd, RawFd},
        unix::net::UnixStream,
    },
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
const SUBMIT: u32 = 1;
const UNLINK: u32 = 2;
const RET_SUBMIT: u32 = 3;
const RET_UNLINK: u32 = 4;
const MAX_TRANSFER: usize = 256 * 1024;
/// Holds the largest possible frame (65543 bytes) and the start of the next.
const PHONE_BUFFER: usize = 128 * 1024;
const SHORT_NOT_OK: u32 = 1;
const DEVICE: [u8; 18] = [
    18, 1, 0, 2, 0, 0, 0, 64, 0xd1, 0x18, 0x00, 0x2d, 0x00, 1, 1, 2, 0, 1,
];
const CONFIG: [u8; 32] = [
    9, 2, 32, 0, 1, 1, 0, 0x80, 50, 9, 4, 0, 0, 2, 255, 255, 0, 0, 7, 5, 0x81, 2, 0, 2, 0, 7, 5,
    0x02, 2, 0, 2, 0,
];

fn string(value: &str) -> Vec<u8> {
    let mut v = vec![0, 3];
    for c in value.encode_utf16() {
        v.extend_from_slice(&c.to_le_bytes());
    }
    v[0] = v.len() as u8;
    v
}

#[derive(Default)]
struct Device {
    configured: bool,
}
impl Device {
    fn control(&mut self, setup: &[u8], size: usize) -> Option<Vec<u8>> {
        let req = setup[1];
        let hi = setup[3];
        let lo = setup[2];
        let mut data = match (setup[0], req, hi, lo) {
            (0x80, 6, 1, 0) => DEVICE.to_vec(),
            (0x80, 6, 2, 0) => CONFIG.to_vec(),
            (0x80, 6, 3, 0) => vec![4, 3, 0x09, 0x04],
            (0x80, 6, 3, 1) => string("AVH"),
            (0x80, 6, 3, 2) => string("Wireless AOA transport"),
            (0x80, 6, 6, 0) => vec![10, 6, 0, 2, 0, 0, 0, 64, 1, 0],
            (0x80, 6, 7, 0) => {
                let mut alt = CONFIG.to_vec();
                alt[1] = 7;
                alt[22..24].copy_from_slice(&[64, 0]);
                alt[29..31].copy_from_slice(&[64, 0]);
                alt
            }
            (0x80..=0x82, 0, 0, 0) => vec![0, 0],
            (0x80, 8, 0, 0) => vec![u8::from(self.configured)],
            (0x81, 10, 0, 0) => vec![0],
            (0, 9, 0, 0..=1) => {
                self.configured = lo == 1;
                Vec::new()
            }
            (0, 5, 0, _) | (1, 11, 0, 0) | (2, 1, 0, 0) => Vec::new(),
            _ => return None,
        };
        data.truncate(size.min(u16::from_le_bytes([setup[6], setup[7]]) as usize));
        Some(data)
    }
}

fn field(header: &[u8; 48], n: usize) -> u32 {
    u32::from_be_bytes(header[4 * n..][..4].try_into().unwrap())
}
fn complete(
    w: &mut impl Write,
    cmd: u32,
    seq: u32,
    status: i32,
    len: usize,
    body: &[u8],
) -> io::Result<()> {
    let mut response = [0u8; 48];
    for (i, word) in [(0, cmd), (1, seq), (5, status as u32), (6, len as u32)] {
        response[4 * i..][..4].copy_from_slice(&word.to_be_bytes());
    }
    w.write_all(&response)?;
    w.write_all(body)
}

pub fn ready(fd: RawFd, events: i16) -> libc::pollfd {
    libc::pollfd {
        fd,
        events,
        revents: 0,
    }
}

pub fn wait(fds: &mut [libc::pollfd], ms: i32) -> io::Result<bool> {
    loop {
        // SAFETY: the slice is writable and lives for the complete poll call.
        let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, ms) };
        if n >= 0 {
            return Ok(n != 0);
        }
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
}

// The installed library is insufficient if a stock or fallback process is
// running. Confirm that the real AAP manager loaded the adapter executable.
fn aap_bus_adapter_loaded(procfs: &Path) -> bool {
    let Ok(entries) = fs::read_dir(procfs) else {
        return false;
    };
    entries.flatten().any(|entry| {
        if entry.file_name().to_string_lossy().parse::<u32>().is_err() {
            return false;
        }
        let dir = entry.path();
        fs::read_link(dir.join("exe"))
            .is_ok_and(|p| p == Path::new("/usr/lib/avh/real/aap_manager"))
            && fs::read_to_string(dir.join("maps")).is_ok_and(|maps| {
                maps.lines().any(|line| {
                    let mut fields = line.split_ascii_whitespace();
                    fields.nth(1).is_some_and(|perms| perms.contains('x'))
                        && fields.nth(3) == Some("/usr/lib/avh/libavh_aap_bus.so")
                })
            })
    })
}

// The root-hub port is not the libusb bus number. The two selectors in
// PipeTransport::initDevice apply to the bus. A third bus cannot work simply
// by attaching to port zero on it. Check before advertising the service.
fn pioneer_bus(controller: &Path) -> Result<u8> {
    let mut selected = None;
    for child in fs::read_dir(controller)? {
        let child = child?;
        let Some(n) = child
            .file_name()
            .to_str()
            .and_then(|name| name.strip_prefix("usb")?.parse::<u8>().ok())
        else {
            continue;
        };
        let bus = fs::read_to_string(child.path().join("busnum"))?
            .trim()
            .parse::<u8>()?;
        require(n == bus, "VHCI root hub name and busnum disagree")?;
        // VHCI on 6.18 exposes a high-speed hub and a SuperSpeed companion.
        // The virtual device below is USB 2.0 (speed 3). Match the Linux
        // root-hub descriptor, never enumeration order or a preferred bus.
        let vendor = fs::read_to_string(child.path().join("idVendor"))?;
        let product = fs::read_to_string(child.path().join("idProduct"))?;
        require(vendor.trim() == "1d6b", "Unrecognized virtual root hub")?;
        match product.trim() {
            "0002" => {}
            "0003" => continue,
            _ => return Err("Unsupported virtual root hub speed".into()),
        }
        if !matches!(bus, 1 | 2) && !aap_bus_adapter_loaded(Path::new("/proc")) {
            // Root hubs expose the HCD in their product or manufacturer text.
            let ehci = controller.parent().is_some_and(|platform| {
                (1..=2).all(|n| {
                    let hub = platform.join(format!("../../bus/usb/devices/usb{n}"));
                    ["product", "manufacturer"].iter().any(|attr| {
                        fs::read_to_string(hub.join(attr))
                            .is_ok_and(|s| s.to_ascii_lowercase().contains("ehci"))
                    })
                })
            });
            let reason = if ehci {
                "EHCI occupies USB buses 1 and 2."
            } else {
                "Check whether EHCI already occupies both buses."
            };
            return Err(format!("VHCI is on USB bus {bus}. Pioneer accepts buses 1 and 2 only. {reason} Changing the virtual port cannot change the bus.").into());
        }
        require(
            selected.replace(bus).is_none(),
            "Ambiguous virtual root hubs",
        )?;
    }
    selected.ok_or_else(|| "Virtual controller has no active bus".into())
}
fn locate() -> Result<PathBuf> {
    [
        "/sys/devices/platform/vhci_hcd",
        "/sys/devices/platform/vhci_hcd.0",
    ]
    .into_iter()
    .map(Path::new)
    .find(|p| p.join("attach").exists())
    .map(Path::to_owned)
    .ok_or_else(|| "Linux vhci-hcd needs to be active".into())
}
pub fn bus_number() -> Result<u8> {
    pioneer_bus(&locate()?)
}

fn free_port(status: &str, index: u8) -> bool {
    // Stock 3.14 starts rows with a zero-based port number. Newer VHCI
    // drivers prefix high-speed rows with "hs" and also list "ss" ports.
    let mut matching = status.lines().filter_map(|line| {
        let mut fields = line.split_ascii_whitespace();
        let first = fields.next()?;
        let port = if first == "hs" { fields.next()? } else { first };
        (port.parse::<u8>().ok()? == index).then(|| fields.next()?.parse::<u8>().ok())
    });
    matching.next() == Some(Some(4)) && matching.next().is_none()
}

fn available_port(number: u8) -> Result<(PathBuf, u8)> {
    require((1..=2).contains(&number), "Select virtual port 1 or 2")?;
    let controller = locate()?;
    let bus = pioneer_bus(&controller)?;
    let status = fs::read_to_string(controller.join("status"))?;
    require(free_port(&status, number - 1), "Virtual root port is busy")?;
    Ok((controller, bus))
}

/// The virtual root port (one-based) is local to the controller. A private
/// socket pair leaves no reachable USB/IP port, even on the access point.
pub struct Port {
    kernel: UnixStream,
}
impl Port {
    /// Check before offering network details. Recheck at attach because
    /// another client could have taken the port during phone negotiation.
    pub fn available_bus(number: u8) -> Result<u8> {
        Ok(available_port(number)?.1)
    }

    pub fn attach(number: u8) -> Result<Self> {
        let (controller, _) = available_port(number)?;
        let index = number - 1;
        let (local, kernel) = UnixStream::pair()?;
        kernel.set_read_timeout(Some(Duration::from_secs(8)))?;
        kernel.set_write_timeout(Some(Duration::from_secs(8)))?;
        fs::write(
            controller.join("attach"),
            format!("{index} {} 65537 3\n", local.as_raw_fd()),
        )?;
        Ok(Self { kernel })
    }

    pub fn project(self, phone: TcpStream) -> Result<Counts> {
        self.project_monitored(phone, || Ok(()))
    }
    pub fn project_monitored(
        self,
        phone: TcpStream,
        health: impl FnMut() -> Result<()>,
    ) -> Result<Counts> {
        self.project_with_handoff(phone, health, || {})
    }

    pub fn project_with_handoff(
        mut self,
        phone: TcpStream,
        health: impl FnMut() -> Result<()>,
        connected: impl FnOnce(),
    ) -> Result<Counts> {
        let res = relay(&mut self.kernel, phone, health, connected);
        // The final IN completion can still be queued in the kernel when
        // the remote closes its write half. Let the host controller consume
        // it before teardown. Closing the read half immediately loses it.
        let _ = self.kernel.shutdown(Shutdown::Write);
        self.kernel
            .set_read_timeout(Some(Duration::from_millis(400)))?;
        let mut drain = [0; 256];
        let _ = self.kernel.read(&mut drain);
        res
    }
}
impl Drop for Port {
    fn drop(&mut self) {
        // Both 3.14 and 6.18 vhci_rx queue VDEV_EVENT_DOWN on EOF.
        // Signal only this socket. A delayed sysfs detach by port number
        // could disconnect the next session after the kernel released ours.
        let _ = self.kernel.shutdown(Shutdown::Both);
    }
}

/// Length of the whole AAP frames at the start of `data` that fit in `room`.
/// Header: channel, flags, big-endian payload length. The first of several
/// fragments also has a 4-byte total.
fn whole_frames(data: &[u8], room: usize) -> Result<usize> {
    let mut end = 0;
    while let Some(h) = data.get(end..end + 4) {
        let extra = if h[1] & 3 == 1 { 4 } else { 0 };
        let size = 4 + extra + usize::from(u16::from_be_bytes([h[2], h[3]]));
        if end + size > room {
            require(end > 0, "Android Auto frame is larger than the USB read")?;
            break;
        }
        if end + size > data.len() {
            break;
        }
        end += size;
    }
    Ok(end)
}

struct Urb {
    seq: u32,
    len: usize,
    /// None once its transfer has ended. Linux then unlinks it.
    transfer: Option<u32>,
}
/// Outstanding bulk reads. libusb splits one transfer into several URBs and
/// marks all but the last SHORT_NOT_OK. A short URB ends the transfer, and
/// Linux cancels the rest, so data must never be put in those.
#[derive(Default)]
struct Reads {
    urbs: VecDeque<Urb>,
    /// The transfer still being submitted. Earlier ones are complete.
    open: u32,
}
impl Reads {
    fn submit(&mut self, seq: u32, len: usize, flags: u32) -> Result<()> {
        require(self.urbs.len() < 64, "Too many outstanding bulk reads")?;
        let transfer = Some(self.open);
        self.urbs.push_back(Urb { seq, len, transfer });
        if flags & SHORT_NOT_OK == 0 {
            self.open = self.open.wrapping_add(1);
        }
        Ok(())
    }
    fn end(&mut self, transfer: u32) {
        for urb in &mut self.urbs {
            if urb.transfer == Some(transfer) {
                urb.transfer = None;
            }
        }
        if transfer == self.open {
            self.open = self.open.wrapping_add(1);
        }
    }
    fn unlink(&mut self, seq: u32) -> bool {
        let Some(i) = self.urbs.iter().position(|u| u.seq == seq) else {
            return false;
        };
        if let Some(transfer) = self.urbs.remove(i).and_then(|u| u.transfer) {
            self.end(transfer);
        }
        true
    }
    /// Move whole frames into the next complete transfer. Returns the bytes
    /// moved, or 0 when a frame or a transfer is still incomplete.
    fn deliver(&mut self, w: &mut impl Write, data: &mut Vec<u8>) -> Result<usize> {
        let Some(transfer) = self.urbs.iter().find_map(|u| u.transfer) else {
            return Ok(0);
        };
        if transfer == self.open {
            return Ok(0);
        }
        let mine = |u: &&Urb| u.transfer == Some(transfer);
        let room = self.urbs.iter().filter(mine).map(|u| u.len).sum();
        let total = whole_frames(data, room)?;
        if total == 0 {
            return Ok(0);
        }
        let mut at = 0;
        // An exact multiple of the URB size ends with an empty URB.
        while let Some(i) = self.urbs.iter().position(|u| mine(&u)) {
            let Some(urb) = self.urbs.remove(i) else {
                break;
            };
            let n = urb.len.min(total - at);
            complete(w, RET_SUBMIT, urb.seq, 0, n, &data[at..at + n])?;
            at += n;
            if n < urb.len {
                break;
            }
        }
        self.end(transfer);
        data.drain(..total);
        Ok(total)
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub from_phone: u64,
    pub to_phone: u64,
}

/// Handle the local USB control pipe and transfer bytes both ways with
/// backpressure. Only AAP frame lengths are read. Never interpret, proxy
/// authentication or alter AAP payloads.
fn relay(
    kernel: &mut UnixStream,
    mut phone: TcpStream,
    mut health: impl FnMut() -> Result<()>,
    connected: impl FnOnce(),
) -> Result<Counts> {
    phone.set_nodelay(true)?;
    phone.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut reads = Reads::default();
    let mut from_phone = Vec::with_capacity(PHONE_BUFFER);
    let mut data = vec![0u8; MAX_TRANSFER];
    let mut stats = Counts::default();
    let mut dev = Device::default();
    let mut h = [0u8; 48];
    let mut phone_closed = false;
    let mut last_event = Instant::now();
    let mut next_check = last_event;
    let started = last_event;
    let mut handoff = Some(connected);
    loop {
        // poll ignores a negative descriptor. Leave the phone's data in its
        // socket while the buffer is full.
        let phone_fd = if phone_closed || from_phone.len() == PHONE_BUFFER {
            -1
        } else {
            phone.as_raw_fd()
        };
        let mut fds = [
            ready(kernel.as_raw_fd(), libc::POLLIN),
            ready(phone_fd, libc::POLLIN),
        ];
        if Instant::now() >= next_check {
            health()?;
            require(
                handoff.is_none() || started.elapsed() < Duration::from_secs(45),
                "Android Auto sink did not exchange data with the phone",
            )?;
            next_check = Instant::now() + Duration::from_millis(500);
        }
        if !wait(&mut fds, 500)? {
            require(
                last_event.elapsed() < Duration::from_secs(45),
                "No wired or wireless traffic for 45 seconds",
            )?;
            continue;
        }
        last_event = Instant::now();
        if fds[0].revents & libc::POLLIN != 0 {
            kernel.read_exact(&mut h)?;
            let cmd = field(&h, 0);
            let seq = field(&h, 1);
            if cmd == UNLINK {
                let prior = field(&h, 5);
                let status = if reads.unlink(prior) {
                    -libc::ECONNRESET
                } else {
                    0
                };
                complete(kernel, RET_UNLINK, seq, status, 0, &[])?;
            } else {
                let dir = field(&h, 3);
                let ep = field(&h, 4);
                let len = field(&h, 6) as usize;
                require(
                    cmd == SUBMIT && dir <= 1 && len <= MAX_TRANSFER && field(&h, 8) == 0,
                    "Unexpected request on the local virtual USB bus",
                )?;
                if dir == 0 {
                    kernel.read_exact(&mut data[..len])?;
                }
                match (ep, dir) {
                    (0, _) => {
                        if let Some(reply) = dev.control(&h[40..], len) {
                            complete(
                                kernel,
                                RET_SUBMIT,
                                seq,
                                0,
                                if dir == 1 { reply.len() } else { len },
                                &reply,
                            )?;
                        } else {
                            complete(kernel, RET_SUBMIT, seq, -libc::EPIPE, 0, &[])?;
                        }
                    }
                    (1, 1) if dev.configured && len > 0 => {
                        reads.submit(seq, len, field(&h, 5))?;
                    }
                    (2, 0) if dev.configured => {
                        phone.write_all(&data[..len])?;
                        stats.to_phone += len as u64;
                        complete(kernel, RET_SUBMIT, seq, 0, len, &[])?;
                    }
                    _ => complete(kernel, RET_SUBMIT, seq, -libc::EPIPE, 0, &[])?,
                }
            }
        }
        if fds[1].revents & libc::POLLIN != 0 {
            let n = phone.read(&mut data[..PHONE_BUFFER - from_phone.len()])?;
            from_phone.extend_from_slice(&data[..n]);
            phone_closed = n == 0;
        }
        loop {
            let n = reads.deliver(kernel, &mut from_phone)?;
            if n == 0 {
                break;
            }
            stats.from_phone += n as u64;
        }
        // Neither a TCP accept nor USB descriptor traffic demonstrates that
        // the stock sink is exchanging AAP data. This confirms transport only.
        if stats.to_phone != 0 && stats.from_phone != 0 {
            if let Some(notify) = handoff.take() {
                notify();
            }
        }
        // Hand over the remaining whole frames before ending the session.
        if phone_closed && whole_frames(&from_phone, PHONE_BUFFER)? == 0 {
            break;
        }
        if fds.iter().any(|f| {
            f.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0
                && f.revents & libc::POLLIN == 0
        }) {
            break;
        }
    }
    require(handoff.is_none(), "Android Auto closed before sink handoff")?;
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{net::TcpListener, thread};
    #[test]
    fn only_an_unambiguous_free_high_speed_port_is_eligible() {
        assert!(free_port("port sta spd\n000 004 000\n001 006 003", 0));
        assert!(free_port("hs 001 004 000\nss 001 006 004", 1));
        for status in ["", "ss 000 004", "000 006", "001 004", "000 004\n000 006"] {
            assert!(!free_port(status, 0));
        }
    }
    #[test]
    fn only_a_live_aap_process_with_the_adapter_can_use_high_buses() {
        let root = std::env::temp_dir().join(format!("avh-aap-{}", std::process::id()));
        let dir = root.join("123");
        fs::create_dir_all(&dir).unwrap();
        let entry = "1000-2000 r-xp 00000000 01:00 12 /usr/lib/avh/libavh_aap_bus.so\n";
        fs::write(dir.join("maps"), entry).unwrap();
        assert!(!aap_bus_adapter_loaded(&root));
        std::os::unix::fs::symlink("/usr/lib/avh/real/aap_manager", dir.join("exe")).unwrap();
        assert!(aap_bus_adapter_loaded(&root));
        fs::write(dir.join("maps"), entry.replace("r-xp", "r--p")).unwrap();
        assert!(!aap_bus_adapter_loaded(&root));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn bus_and_root_port_must_not_be_confused() {
        let dir = std::env::temp_dir().join(format!("avh-hub-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        assert!(pioneer_bus(&dir).is_err());
        for id in [1u8, 2, 3] {
            let hub = dir.join(format!("usb{id}"));
            fs::create_dir(&hub).unwrap();
            fs::write(hub.join("busnum"), format!("{id}\n")).unwrap();
            fs::write(hub.join("idVendor"), "1d6b\n").unwrap();
            fs::write(hub.join("idProduct"), "0002\n").unwrap();
            assert_eq!(pioneer_bus(&dir).ok(), (id <= 2).then_some(id));
            if id == 3 {
                let message = pioneer_bus(&dir).unwrap_err().to_string();
                assert!(
                    message.contains("VHCI")
                        && message.contains("bus 3")
                        && message.contains("EHCI")
                );
            }
            fs::remove_dir_all(hub).unwrap();
        }
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn high_speed_hub_is_distinct_from_its_superspeed_companion() {
        let dir = std::env::temp_dir().join(format!("avh-companion-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        for (id, product) in [(1, "0003"), (2, "0002")] {
            let hub = dir.join(format!("usb{id}"));
            fs::create_dir(&hub).unwrap();
            fs::write(hub.join("busnum"), id.to_string()).unwrap();
            fs::write(hub.join("idVendor"), "1d6b").unwrap();
            fs::write(hub.join("idProduct"), product).unwrap();
            if id == 1 {
                assert!(pioneer_bus(&dir).is_err());
            }
        }
        assert_eq!(pioneer_bus(&dir).unwrap(), 2);
        fs::write(dir.join("usb1/idProduct"), "0002").unwrap();
        assert!(pioneer_bus(&dir).is_err());
        fs::write(dir.join("usb2/idProduct"), "0003").unwrap();
        assert_eq!(pioneer_bus(&dir).unwrap(), 1);
        fs::write(dir.join("usb2/idVendor"), "1234").unwrap();
        assert!(pioneer_bus(&dir).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn reports_confirmed_ehci_conflict() {
        let root = std::env::temp_dir().join(format!("avh-ehci-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let vhci = root.join("devices/platform/vhci_hcd.0");
        fs::create_dir_all(vhci.join("usb3")).unwrap();
        fs::write(vhci.join("usb3/busnum"), "3").unwrap();
        fs::write(vhci.join("usb3/idVendor"), "1d6b").unwrap();
        fs::write(vhci.join("usb3/idProduct"), "0002").unwrap();
        for bus in 1..=2 {
            let node = root.join(format!("bus/usb/devices/usb{bus}"));
            fs::create_dir_all(&node).unwrap();
            fs::write(node.join("product"), "EHCI Host Controller").unwrap();
        }
        let error = pioneer_bus(&vhci).unwrap_err().to_string();
        assert!(error.contains("EHCI occupies USB buses 1 and 2.") && error.contains("bus 3"));
        fs::remove_dir_all(root).unwrap();
    }
    fn frame(flags: u8, n: usize, fill: u8) -> Vec<u8> {
        let mut f = vec![2, flags];
        f.extend((n as u16).to_be_bytes());
        f.resize(4 + n + if flags & 3 == 1 { 4 } else { 0 }, fill);
        f
    }
    /// The URBs of one libusb transfer, as Linux sends them.
    fn transfer(reads: &mut Reads, first: u32, sizes: &[usize]) {
        for (i, len) in sizes.iter().enumerate() {
            let flags = u32::from(i + 1 < sizes.len());
            reads.submit(first + i as u32, *len, flags).unwrap();
        }
    }
    /// (sequence number, body) of every completion.
    fn completions(mut w: &[u8]) -> Vec<(u32, Vec<u8>)> {
        let mut out = Vec::new();
        while !w.is_empty() {
            let h: &[u8; 48] = w[..48].try_into().unwrap();
            assert_eq!((field(h, 0), field(h, 5)), (RET_SUBMIT, 0));
            let n = field(h, 6) as usize;
            out.push((field(h, 1), w[48..48 + n].to_vec()));
            w = &w[48 + n..];
        }
        out
    }
    const URB: usize = 16384;

    #[test]
    fn only_whole_frames_are_measured() {
        let first = frame(1, 10, 0);
        assert_eq!(first.len(), 18);
        for n in 0..18 {
            assert_eq!(whole_frames(&first[..n], 100).unwrap(), 0);
        }
        assert_eq!(whole_frames(&first, 18).unwrap(), 18);
        assert!(whole_frames(&first, 17).is_err());
        // Only the value 1 of the two fragment bits has a total length.
        for flags in [0, 2, 3, 8, 11] {
            assert_eq!(whole_frames(&frame(flags, 10, 0), 99).unwrap(), 14);
        }
        let two = [frame(9, 10, 0), frame(3, 5, 0)].concat();
        assert_eq!(whole_frames(&two, 99).unwrap(), 27);
        assert_eq!(whole_frames(&two, 26).unwrap(), 18);
        assert_eq!(
            whole_frames(&frame(1, 65535, 0), PHONE_BUFFER).unwrap(),
            65543
        );
    }
    #[test]
    fn split_and_joined_chunks_become_whole_frames() {
        let mut reads = Reads::default();
        transfer(&mut reads, 1, &[URB; 4]);
        let (a, b, c) = (frame(3, 50, 1), frame(1, 60, 2), frame(2, 9, 3));
        let (mut w, mut data) = (Vec::new(), a[..30].to_vec());
        assert_eq!(reads.deliver(&mut w, &mut data).unwrap(), 0);
        assert!(w.is_empty());
        data.extend([&a[30..], &b, &c[..5]].concat());
        assert_eq!(reads.deliver(&mut w, &mut data).unwrap(), a.len() + b.len());
        assert_eq!(completions(&w), [(1, [a, b].concat())]);
        assert_eq!(data, &c[..5]);
        // The other three URBs are cancelled and must stay empty.
        data.extend(&c[5..]);
        w.clear();
        assert_eq!(reads.deliver(&mut w, &mut data).unwrap(), 0);
        assert!(w.is_empty() && reads.unlink(4) && reads.unlink(3) && !reads.unlink(1));
        // A new transfer does not wait for the last unlink.
        transfer(&mut reads, 5, &[URB; 4]);
        assert_eq!(reads.deliver(&mut w, &mut data).unwrap(), c.len());
        assert_eq!(completions(&w), [(5, c)]);
        assert!(reads.unlink(2));
    }
    #[test]
    fn large_frames_span_reads_and_exact_multiples_end_empty() {
        for (n, sizes) in [
            (20000, vec![URB, 20004 - URB]),
            (URB - 4, vec![URB, 0]),
            (3 * URB - 4, vec![URB, URB, URB, 0]),
            (4 * URB - 4, vec![URB; 4]),
        ] {
            let mut reads = Reads::default();
            let (mut w, mut data) = (Vec::new(), frame(3, n, 7));
            let sent = data.clone();
            // Nothing may complete before the whole transfer is submitted.
            for seq in 1..4 {
                reads.submit(seq, URB, SHORT_NOT_OK).unwrap();
                assert_eq!(reads.deliver(&mut w, &mut data).unwrap(), 0);
            }
            reads.submit(4, URB, 0).unwrap();
            assert_eq!(reads.deliver(&mut w, &mut data).unwrap(), n + 4);
            let done = completions(&w);
            assert_eq!(done.iter().map(|d| d.1.len()).collect::<Vec<_>>(), sizes);
            assert!(done.iter().map(|d| d.0).eq(1..=sizes.len() as u32));
            assert_eq!(done.into_iter().flat_map(|d| d.1).collect::<Vec<_>>(), sent);
            assert_eq!(reads.urbs.len(), 4 - sizes.len());
        }
        let mut reads = Reads::default();
        transfer(&mut reads, 1, &[URB; 2]);
        let mut data = frame(3, 2 * URB, 0);
        assert!(reads.deliver(&mut Vec::new(), &mut data).is_err());
    }
    #[test]
    fn unlink_ends_the_whole_transfer_without_losing_data() {
        for submitted in [2, 4] {
            for victim in 1..=submitted {
                let mut reads = Reads::default();
                for seq in 1..=submitted {
                    reads.submit(seq, URB, u32::from(seq < 4)).unwrap();
                }
                assert!(reads.unlink(victim));
                let (mut w, mut data) = (Vec::new(), frame(3, 20000, 7));
                let sent = data.clone();
                assert_eq!(reads.deliver(&mut w, &mut data).unwrap(), 0);
                assert!(w.is_empty());
                transfer(&mut reads, 5, &[URB; 4]);
                assert_eq!(reads.deliver(&mut w, &mut data).unwrap(), sent.len());
                let done = completions(&w);
                assert_eq!((done[0].0, done[1].0, done.len()), (5, 6, 2));
                assert_eq!([&done[0].1[..], &done[1].1].concat(), sent);
            }
        }
    }
    #[test]
    fn random_stream_reaches_the_sink_in_whole_frames() {
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut random = move |n: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 16) as usize % n
        };
        let mut sent = Vec::new();
        for i in 0..3000 {
            let n = match random(20) {
                0 => URB * (1 + random(3)) - 4,
                1..=3 => random(65000),
                _ => random(2000),
            };
            sent.extend(frame([0, 1, 2, 3, 8, 9, 10, 11][random(8)], n, i as u8));
        }
        let (mut reads, mut data, mut got) = (Reads::default(), Vec::new(), Vec::new());
        let (mut at, mut seq) = (0, 1);
        while got.len() < sent.len() {
            let n = random(40000)
                .min(sent.len() - at)
                .min(PHONE_BUFFER - data.len());
            data.extend(&sent[at..at + n]);
            at += n;
            if !reads.urbs.iter().any(|u| u.transfer.is_some()) {
                // Linux has unlinked the previous transfer by now.
                while let Some(old) = reads.urbs.back().map(|u| u.seq) {
                    assert!(reads.unlink(old));
                }
                transfer(&mut reads, seq, &[URB; 4]);
                seq += 4;
            }
            if random(4) == 0 {
                let live = reads.urbs[random(reads.urbs.len())].seq;
                assert!(reads.unlink(live)); // the 500 ms read timeout
            }
            let mut w = Vec::new();
            let n = reads.deliver(&mut w, &mut data).unwrap();
            let body: Vec<u8> = completions(&w).into_iter().flat_map(|d| d.1).collect();
            assert_eq!(body.len(), n);
            // Pioneer walks the frames until it reaches the exact end.
            assert_eq!(whole_frames(&body, 4 * URB).unwrap(), n);
            got.extend(body);
        }
        assert!(got == sent);
    }
    fn submit(s: &mut UnixStream, seq: u32, ep: u32, dir: u32, n: u32, setup: &[u8], body: &[u8]) {
        let mut h = [0u8; 48];
        for (i, w) in [(0, SUBMIT), (1, seq), (3, dir), (4, ep), (6, n)] {
            h[i * 4..][..4].copy_from_slice(&w.to_be_bytes())
        }
        h[40..][..setup.len()].copy_from_slice(setup);
        s.write_all(&h).unwrap();
        s.write_all(body).unwrap();
    }
    fn reply(s: &mut UnixStream, seq: u32, n: u32) {
        let mut h = [0; 48];
        s.read_exact(&mut h).unwrap();
        assert_eq!(
            (field(&h, 0), field(&h, 1), field(&h, 5), field(&h, 6)),
            (RET_SUBMIT, seq, 0, n)
        );
    }
    #[test]
    fn idle_relay_observes_service_failure() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let _remote = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (_host, mut kernel) = UnixStream::pair().unwrap();
        let mut checks = 0;
        let result = relay(
            &mut kernel,
            listener.accept().unwrap().0,
            || {
                checks += 1;
                require(checks < 2, "DHCP stopped")?;
                Ok(())
            },
            || panic!("Idle relay claimed a connection"),
        );
        assert_eq!(result.unwrap_err().to_string(), "DHCP stopped");
    }
    #[test]
    fn closing_before_bulk_exchange_never_confirms_handoff() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let remote = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (host, mut kernel) = UnixStream::pair().unwrap();
        drop(host);
        let result = relay(
            &mut kernel,
            listener.accept().unwrap().0,
            || Ok(()),
            || panic!("Closed relay claimed a connection"),
        );
        assert!(result.is_err());
        drop(remote);
    }

    #[test]
    fn endpoints_flow_both_ways_and_cancel() {
        let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let mut phone = TcpStream::connect(server.local_addr().unwrap()).unwrap();
        let (mut host, mut local) = UnixStream::pair().unwrap();
        host.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        phone
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = thread::spawn(move || {
            relay(
                &mut local,
                server.accept().unwrap().0,
                || Ok(()),
                || tx.send(()).unwrap(),
            )
            .unwrap()
        });
        submit(&mut host, 1, 0, 1, 18, &[0x80, 6, 0, 1, 0, 0, 18, 0], &[]);
        reply(&mut host, 1, 18);
        let mut d = [0; 18];
        host.read_exact(&mut d).unwrap();
        assert_eq!(d, DEVICE);
        submit(&mut host, 2, 0, 0, 0, &[0, 9, 1, 0], &[]);
        reply(&mut host, 2, 0);
        submit(&mut host, 3, 1, 1, 64, &[], &[]);
        let mut u = [0u8; 48];
        u[3] = 2;
        u[7] = 4;
        u[23] = 3;
        host.write_all(&u).unwrap();
        host.read_exact(&mut u).unwrap();
        assert_eq!(field(&u, 0), RET_UNLINK);
        assert_eq!(field(&u, 5) as i32, -libc::ECONNRESET);
        let version = [0, 3, 0, 6, 0, 1, 0, 1, 0, 1];
        submit(&mut host, 5, 2, 0, 10, &[], &version);
        reply(&mut host, 5, 10);
        let mut from = [0u8; 10];
        phone.read_exact(&mut from).unwrap();
        assert_eq!(from, version);
        assert!(rx.try_recv().is_err());
        submit(&mut host, 6, 1, 1, 200, &[], &[]);
        phone.write_all(&version).unwrap();
        reply(&mut host, 6, 10);
        host.read_exact(&mut from).unwrap();
        assert_eq!(from, version);
        rx.recv_timeout(Duration::from_secs(2)).unwrap();
        // Whole frames sent just before closing still arrive, a cut one does not.
        let last = [frame(3, 20, 1), frame(3, 30, 2)[..12].to_vec()].concat();
        phone.write_all(&last[..3]).unwrap();
        thread::sleep(Duration::from_millis(50));
        phone.write_all(&last[3..]).unwrap();
        phone.shutdown(Shutdown::Write).unwrap();
        thread::sleep(Duration::from_millis(50));
        submit(&mut host, 7, 1, 1, 200, &[], &[]);
        reply(&mut host, 7, 24);
        let mut end = [0u8; 24];
        host.read_exact(&mut end).unwrap();
        assert_eq!(end, last[..24]);
        assert_eq!(
            worker.join().unwrap(),
            Counts {
                from_phone: 34,
                to_phone: 10
            }
        );
    }
}
