//! Exercise the serial adapter in a full-duplex link using two virtual devices.
//! The guest supplies encrypted RFCOMM as the socket endpoint and consumes
//! the PTY bytes in the real setup codecs. No platform application is faked.
use super::{require_guest, Result, Service};
use std::{
    fs::File,
    io,
    os::fd::FromRawFd,
    process::{Command, Stdio},
    ptr,
};

pub fn connect(rfcomm: File) -> Result<(File, Service)> {
    require_guest()?;
    if std::process::id() != 1 {
        return Err("Guest init only".into());
    }
    let mut master = -1;
    let mut slave = -1;
    // SAFETY: openpty returns a pair of independent descriptors on success.
    // All state changes affect only this dedicated pair in the VExpress guest.
    unsafe {
        if libc::openpty(
            &mut master,
            &mut slave,
            ptr::null_mut(),
            ptr::null(),
            ptr::null(),
        ) != 0
        {
            return Err(io::Error::last_os_error().into());
        }
        let input = File::from_raw_fd(master);
        let serial = File::from_raw_fd(slave);
        let mut term = std::mem::zeroed();
        if libc::tcgetattr(slave, &mut term) != 0 {
            return Err(io::Error::last_os_error().into());
        }
        libc::cfmakeraw(&mut term);
        let flags = libc::fcntl(master, libc::F_GETFL);
        if flags < 0
            || libc::tcsetattr(slave, libc::TCSANOW, &term) != 0
            || libc::fcntl(master, libc::F_SETFL, flags | libc::O_NONBLOCK) < 0
            || libc::fcntl(master, libc::F_SETFD, libc::FD_CLOEXEC) < 0
            || libc::fcntl(slave, libc::F_SETFD, libc::FD_CLOEXEC) < 0
        {
            return Err(io::Error::last_os_error().into());
        }
        let proc = Command::new(super::fixture("spp-check"))
            .stdin(Stdio::from(rfcomm))
            .stdout(Stdio::from(input))
            .spawn()?;
        Ok((serial, Service(proc)))
    }
}
