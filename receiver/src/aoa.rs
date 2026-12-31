//! Android Open Accessory bulk transport on a private virtual root port.
//! The only bytes crossing the phone socket are the end-to-end AAP stream.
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

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub from_phone: u64,
    pub to_phone: u64,
}

/// Handle the local USB control pipe and transfer bytes both ways with
/// backpressure. Never interpret, proxy authentication or alter AAP payloads.
fn relay(
    kernel: &mut UnixStream,
    mut phone: TcpStream,
    mut health: impl FnMut() -> Result<()>,
    connected: impl FnOnce(),
) -> Result<Counts> {
    phone.set_nodelay(true)?;
    phone.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut incoming = VecDeque::<(u32, usize)>::new();
    let mut data = vec![0u8; MAX_TRANSFER];
    let mut stats = Counts::default();
    let mut dev = Device::default();
    let mut h = [0u8; 48];
    let mut draining = false;
    let mut last_event = Instant::now();
    let mut next_check = last_event;
    let started = last_event;
    let mut handoff = Some(connected);
    loop {
        let notify = if incoming.is_empty() {
            if draining {
                0
            } else {
                libc::POLLRDHUP
            }
        } else {
            libc::POLLIN
        };
        let mut fds = [
            ready(kernel.as_raw_fd(), libc::POLLIN),
            ready(phone.as_raw_fd(), notify),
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
                let status = if let Some(i) = incoming.iter().position(|p| p.0 == prior) {
                    incoming.remove(i);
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
                        require(incoming.len() < 64, "Too many outstanding bulk reads")?;
                        incoming.push_back((seq, len));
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
            // An unlink on the other socket may have cancelled this read.
            if let Some((seq, len)) = incoming.pop_front() {
                let n = phone.read(&mut data[..len])?;
                if n == 0 {
                    break;
                }
                complete(kernel, RET_SUBMIT, seq, 0, n, &data[..n])?;
                stats.from_phone += n as u64;
                draining = false;
            }
        }
        // Neither a TCP accept nor USB descriptor traffic demonstrates that
        // the stock sink is exchanging AAP data. This confirms transport only.
        if stats.to_phone != 0 && stats.from_phone != 0 {
            if let Some(notify) = handoff.take() {
                notify();
            }
        }
        if fds[1].revents & libc::POLLRDHUP != 0 {
            if phone.peek(&mut data[..1])? == 0 {
                break;
            }
            draining = true;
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
        submit(&mut host, 7, 1, 1, 12, &[], &[]);
        phone.shutdown(Shutdown::Both).unwrap();
        assert_eq!(
            worker.join().unwrap(),
            Counts {
                from_phone: 10,
                to_phone: 10
            }
        );
    }
}
