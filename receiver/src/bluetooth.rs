//! Paired, security-checked RFCOMM transports. The platform owns user consent,
//! SDP advertisement, reconnect policy and hands-free audio.
use super::{aoa, require, Result};
use std::{
    fs::File,
    io,
    mem::size_of,
    os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
};
pub const ANDROID: u8 = 8;
pub const IAP2: u8 = 3;
pub const CARPLAY: u8 = 4;
const SOL_BLUETOOTH: i32 = 274;
const BT_SECURITY: i32 = 4;
const BT_SECURITY_MEDIUM: u8 = 2;
const BTPROTO_RFCOMM: i32 = 3;
#[repr(C)]
struct Address {
    family: libc::sa_family_t,
    mac: [u8; 6],
    channel: u8,
    pad: u8,
}
impl Address {
    fn new(mac: [u8; 6], channel: u8) -> Self {
        Self {
            family: libc::AF_BLUETOOTH as _,
            mac,
            channel,
            pad: 0,
        }
    }
}
fn checked(ret: i32) -> io::Result<i32> {
    if ret < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(ret)
    }
}
fn descriptor(fd: i32) -> io::Result<OwnedFd> {
    let fd = checked(fd)?;
    // SAFETY: called only for descriptors freshly allocated by socket/accept.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}
fn option<const N: usize>(fd: RawFd, level: i32, key: i32) -> Result<[u8; N]> {
    let mut data = [0u8; N];
    let mut length = N as libc::socklen_t;
    // SAFETY: pointer and length describe the same live, mutable buffer.
    checked(unsafe { libc::getsockopt(fd, level, key, data.as_mut_ptr().cast(), &mut length) })?;
    require(length >= 1, "Socket option unavailable")?;
    Ok(data)
}
fn endpoint(fd: RawFd, local: bool) -> Result<Address> {
    let mut addr = Address::new([0; 6], 0);
    let mut len = size_of::<Address>() as libc::socklen_t;
    let ptr = std::ptr::addr_of_mut!(addr).cast();
    // SAFETY: both syscalls cap output at len and set len to bytes returned.
    checked(unsafe {
        if local {
            libc::getsockname(fd, ptr, &mut len)
        } else {
            libc::getpeername(fd, ptr, &mut len)
        }
    })?;
    require(
        len >= 9 && addr.family as i32 == libc::AF_BLUETOOTH,
        "Invalid Bluetooth transport",
    )?;
    Ok(addr)
}

pub struct Session {
    pub stream: File,
    /// Network display order, matching the iAP2 transport component.
    pub local: [u8; 6],
    pub remote: [u8; 6],
}
impl Session {
    pub fn from_authorized_socket(fd: OwnedFd) -> Result<Self> {
        let n = fd.as_raw_fd();
        for (key, expected) in [
            (libc::SO_DOMAIN, libc::AF_BLUETOOTH),
            (libc::SO_PROTOCOL, BTPROTO_RFCOMM),
            (libc::SO_TYPE, libc::SOCK_STREAM),
        ] {
            require(
                i32::from_ne_bytes(option(n, libc::SOL_SOCKET, key)?) == expected,
                "Expected an authorized Bluetooth RFCOMM profile connection",
            )?;
        }
        let mut local = endpoint(n, true)?.mac;
        let mut remote = endpoint(n, false)?.mac;
        require(
            local != [0; 6] && remote != [0; 6] && local != remote,
            "No connected Bluetooth device",
        )?;
        let security = option::<2>(n, SOL_BLUETOOTH, BT_SECURITY)?;
        require(
            security[0] >= BT_SECURITY_MEDIUM,
            "Bluetooth link must use encryption",
        )?;
        local.reverse();
        remote.reverse();
        // SAFETY: only flags on the provided connected profile stream change.
        let flags = checked(unsafe { libc::fcntl(n, libc::F_GETFL) })?;
        checked(unsafe { libc::fcntl(n, libc::F_SETFL, flags & !libc::O_NONBLOCK) })?;
        let timeout = libc::timeval {
            tv_sec: 6,
            tv_usec: 0,
        };
        for key in [libc::SO_SNDTIMEO, libc::SO_RCVTIMEO] {
            checked(unsafe {
                libc::setsockopt(
                    n,
                    libc::SOL_SOCKET,
                    key,
                    std::ptr::addr_of!(timeout).cast(),
                    size_of::<libc::timeval>() as _,
                )
            })?;
        }
        Ok(Self {
            stream: File::from(fd),
            local,
            remote,
        })
    }
}
/// Local and peer addresses are in kernel (least significant byte first)
/// order. Use on a dedicated adapter with a platform-owned pairing agent and
/// a specific, previously authorized peer. Never accept a wildcard peer.
pub fn open(local: [u8; 6], peer: [u8; 6], channel: u8, listen: bool) -> Result<Session> {
    require(
        matches!(channel, ANDROID | CARPLAY | IAP2)
            && local != [0; 6]
            && peer != [0; 6]
            && local != peer,
        "Missing profile or paired Bluetooth device",
    )?;
    let addr = Address::new(local, if listen { channel } else { 0 });
    let size = size_of::<Address>() as libc::socklen_t;
    let sock = descriptor(unsafe {
        libc::socket(
            libc::AF_BLUETOOTH,
            libc::SOCK_STREAM | libc::SOCK_CLOEXEC,
            BTPROTO_RFCOMM,
        )
    })?;
    let n = sock.as_raw_fd();
    let security = [BT_SECURITY_MEDIUM, 0];
    // SAFETY: the RFCOMM address and option have Linux UAPI layouts.
    unsafe {
        checked(libc::bind(n, std::ptr::addr_of!(addr).cast(), size))?;
        checked(libc::setsockopt(
            n,
            SOL_BLUETOOTH,
            BT_SECURITY,
            security.as_ptr().cast(),
            2,
        ))?;
    }
    let fd = if listen {
        checked(unsafe { libc::listen(n, 1) })?;
        let mut fds = [aoa::ready(n, libc::POLLIN)];
        require(aoa::wait(&mut fds, 30000)?, "No paired RFCOMM connection")?;
        descriptor(unsafe {
            libc::accept4(
                n,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                libc::SOCK_CLOEXEC,
            )
        })?
    } else {
        let dest = Address::new(peer, channel);
        checked(unsafe { libc::connect(n, std::ptr::addr_of!(dest).cast(), size) })?;
        sock
    };
    require(
        endpoint(fd.as_raw_fd(), false)?.mac == peer,
        "Connected device differs from selected phone",
    )?;
    Session::from_authorized_socket(fd)
}

#[cfg(test)]
mod tests {
    #[test]
    fn plain_ipc_cannot_enter_phone_service() {
        let (a, _b) = std::os::unix::net::UnixStream::pair().unwrap();
        assert!(super::Session::from_authorized_socket(a.into()).is_err());
    }
}
