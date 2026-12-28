//! A private virtual Bluetooth pair. Only available to PID 1 in the VExpress
//! test VM. BlueZ's two local controllers have fixed synthetic addresses.
//! No device discovery or interaction with real controllers.
use super::{require_guest, wait_for, Result, Service};
use avh_receiver::{aoa, bluetooth};
use std::{
    fs::{self, File},
    io::{self, Read},
    os::fd::{AsRawFd, FromRawFd},
    path::Path,
    process::{self, Command},
    thread,
    time::{Duration, Instant},
};

const ADDRS: [[u8; 6]; 2] = [[0, 0, 0, 1, 0xaa, 0], [1, 0, 1, 1, 0xaa, 0]];
const CONTROL: u16 = 3;
pub struct Controllers {
    _service: Service,
    _mgmt: Management,
}
struct Management(File);

fn check(ok: bool, why: &'static str) -> Result<()> {
    if !ok {
        return Err(why.into());
    }
    Ok(())
}
fn u16le(v: &[u8]) -> u16 {
    u16::from_le_bytes([v[0], v[1]])
}
impl Management {
    fn open() -> Result<Self> {
        require_guest()?;
        check(
            process::id() == 1,
            "Controller management requires isolated guest PID 1",
        )?;
        // SAFETY: the Bluetooth Linux management address is three native u16s.
        let addr = [libc::AF_BLUETOOTH as u16, u16::MAX, CONTROL];
        let raw =
            unsafe { libc::socket(libc::AF_BLUETOOTH, libc::SOCK_RAW | libc::SOCK_CLOEXEC, 1) };
        if raw < 0 {
            return Err(
                format!("Bluetooth controller socket {}", io::Error::last_os_error()).into(),
            );
        }
        let file = unsafe { File::from_raw_fd(raw) };
        if unsafe { libc::bind(raw, addr.as_ptr().cast(), 6) } < 0 {
            return Err(format!("Bluetooth management bind {}", io::Error::last_os_error()).into());
        }
        Ok(Self(file))
    }
    fn send(&mut self, index: u16, op: u16, data: &[u8]) -> Result<()> {
        let mut v = Vec::from(op.to_le_bytes());
        v.extend(index.to_le_bytes());
        v.extend((data.len() as u16).to_le_bytes());
        v.extend(data);
        let n = unsafe { libc::send(self.0.as_raw_fd(), v.as_ptr().cast(), v.len(), 0) };
        if n < 0 {
            return Err(format!(
                "Controller {index} op {op:#x} send {}",
                io::Error::last_os_error()
            )
            .into());
        }
        check(n as usize == v.len(), "Incomplete management command")
    }
    fn command(&mut self, index: u16, op: u16, data: &[u8]) -> Result<Vec<u8>> {
        self.send(index, op, data)?;
        let time = Instant::now();
        while time.elapsed() < Duration::from_secs(9) {
            let mut fds = [aoa::ready(self.0.as_raw_fd(), libc::POLLIN)];
            if !aoa::wait(&mut fds, 500)? {
                continue;
            }
            let mut b = [0u8; 1024];
            let n = self
                .0
                .read(&mut b)
                .map_err(|e| format!("BT management read {e}"))?;
            check(
                n >= 6 && u16le(&b[4..]) as usize + 6 == n,
                "Malformed guest management event",
            )?;
            let event = u16le(&b);
            let dev = u16le(&b[2..]);
            let body = &b[6..n];
            match event {
                1 | 2 if dev == index && body.len() >= 3 && u16le(body) == op => {
                    if body[2] != 0 {
                        return Err(format!(
                            "Virtual controller {dev} command {op:#x} failed, status {}",
                            body[2]
                        )
                        .into());
                    }
                    return Ok(body[3..].to_vec());
                }
                // In this VM the only possible partners are this fixed pair.
                15 if op == 0x19
                    && dev <= 1
                    && body.len() >= 7
                    && body[..6] == ADDRS[1 - dev as usize]
                    && body[6] == 0 =>
                {
                    self.send(dev, 0x1c, &body[..7])?;
                }
                0x11 => return Err("Virtual controller pairing failed".into()),
                _ => (),
            }
        }
        Err(format!("Guest Bluetooth management timeout {index} {op:#x}").into())
    }
}
impl Controllers {
    pub fn start() -> Result<Self> {
        let mut m = Management::open()?;
        let before = m.command(0xffff, 3, &[])?;
        println!("Guest virtual Bluetooth management channel ready");
        check(
            before == [0, 0],
            "VM should have no pre-existing Bluetooth controllers",
        )?;
        let mut service = Service(
            Command::new(super::fixture("radios"))
                .spawn()
                .map_err(|e| format!("Unable to start virtual Bluetooth {e}"))?,
        );
        wait_for(
            || {
                Path::new("/tmp/avh-bt-ready").is_file()
                    || service.0.try_wait().ok().flatten().is_some()
            },
            "BlueZ virtual controllers",
        )?;
        println!("Guest BlueZ virtual pair started");
        if let Some(status) = service.0.try_wait()? {
            return Err(format!("Virtual Bluetooth exited {status}").into());
        }
        wait_for(
            || {
                m.command(0xffff, 3, &[])
                    .is_ok_and(|v| v.len() == 6 && v[0..2] == [2, 0])
            },
            "two Bluetooth controllers",
        )?;
        println!("AVH-LAB virtual Bluetooth adapters initialized");
        for i in 0..=1 {
            let device = fs::canonicalize(format!("/sys/class/bluetooth/hci{i}"))?;
            check(
                device.starts_with("/sys/devices/virtual/"),
                "Expected a virtual controller",
            )?;
            let info = m.command(i, 4, &[])?;
            check(
                info.get(..6) == Some(&ADDRS[i as usize]),
                "Unexpected Bluetooth address",
            )?;
            m.command(i, 0x0b, &[1])?;
            m.command(i, 0x18, &[3])?;
            m.command(i, 0x05, &[1])?;
            m.command(i, 0x07, &[1])?;
            m.command(i, 0x09, &[1])?;
        }
        println!("AVH-LAB two isolated BlueZ BR/EDR controllers online");
        let mut pair = ADDRS[0].to_vec();
        pair.extend([0, 3]);
        m.command(1, 0x19, &pair)?;
        println!("AVH-LAB virtual Bluetooth pairing completed");
        Ok(Self {
            _service: service,
            _mgmt: m,
        })
    }
    pub fn channel(&self, channel: u8) -> Result<(File, File)> {
        let client = thread::spawn(move || {
            thread::sleep(Duration::from_millis(120));
            bluetooth::open(ADDRS[1], ADDRS[0], channel, false).map_err(|e| e.to_string())
        });
        let receiver = bluetooth::open(ADDRS[0], ADDRS[1], channel, true)?;
        let phone = client.join().map_err(|_| "Virtual phone exited")??;
        check(
            receiver.local == phone.remote && phone.local == receiver.remote,
            "Wrong Bluetooth peers",
        )?;
        println!("AVH-LAB encrypted RFCOMM channel {channel} ready");
        Ok((receiver.stream, phone.stream))
    }
}
