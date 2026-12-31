// SPDX-License-Identifier: GPL-3.0-or-later
//! AOA bulk transport. The owner explicitly selects one already enumerated
//! accessory and the certificate identity to authenticate over that cable.
use crate::{Result, private_file};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    net::IpAddr,
    os::{
        fd::AsRawFd,
        unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt},
    },
    path::Path,
    pin::Pin,
    task::{Context, Poll, ready},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf, unix::AsyncFd};

pub struct Accessory(AsyncFd<File>);

fn parse(bytes: &[u8]) -> Result<(u8, IpAddr)> {
    let config: serde_json::Value = serde_json::from_slice(bytes)?;
    let index = config["index"]
        .as_u64()
        .ok_or("missing USB accessory index")?;
    let phone: IpAddr = config["phone_ip"]
        .as_str()
        .ok_or("missing USB phone identity")?
        .parse()?;
    if phone.is_unspecified() || phone.is_multicast() {
        return Err("invalid USB phone identity".into());
    }
    Ok((index.try_into()?, phone))
}

// Inspect sysfs without opening a USB endpoint. Opening the device starts
// transfers and could steal the first packet from the session owner.
struct Node {
    path: std::path::PathBuf,
    entry: std::path::PathBuf,
    info: fs::Metadata,
}
const DRIVER: &str = "/sys/bus/usb/drivers/aoa_accessory";
impl Node {
    fn inspect(index: u8) -> Result<Self> {
        let name = format!("aoaACS{index}");
        let entry = Path::new("/sys/class/usbmisc").join(&name);
        if fs::canonicalize(entry.join("device/driver"))? != Path::new(DRIVER) {
            return Err("unexpected USB accessory driver".into());
        }
        let path = Path::new("/dev").join(name);
        let info = fs::symlink_metadata(&path)?;
        let id = format!("{}:{}", libc::major(info.rdev()), libc::minor(info.rdev()));
        if !info.file_type().is_char_device()
            || libc::major(info.rdev()) != 180
            || fs::read_to_string(entry.join("dev"))?.trim() != id
        {
            return Err("invalid USB accessory node".into());
        }
        Ok(Self { path, entry, info })
    }
}

pub fn status(state: &Path) -> &'static str {
    let path = state.join("usb-accessory.json");
    if fs::symlink_metadata(&path).is_err_and(|e| e.kind() == io::ErrorKind::NotFound) {
        return "unconfigured";
    }
    let Ok((index, _)) = private_file(&path).and_then(|data| parse(&data)) else {
        return "invalid_config";
    };
    if !Path::new(DRIVER).is_dir() {
        return "driver_unavailable";
    }
    match Node::inspect(index) {
        Ok(_) => "enumerated",
        Err(e)
            if e.downcast_ref::<io::Error>()
                .is_some_and(|e| e.kind() == io::ErrorKind::NotFound) =>
        {
            "device_absent"
        }
        Err(_) => "invalid_device",
    }
}

impl Accessory {
    pub fn open(state: &Path) -> Result<(Self, IpAddr)> {
        let (index, peer) = parse(&private_file(&state.join("usb-accessory.json"))?)?;
        let Node { path, entry, info } = Node::inspect(index)?;
        let file = File::options()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW | libc::O_NOCTTY)
            .open(path)?;
        let opened = file.metadata()?;
        if !opened.file_type().is_char_device()
            || (opened.dev(), opened.ino(), opened.rdev()) != (info.dev(), info.ino(), info.rdev())
            || fs::canonicalize(entry.join("device/driver"))? != Path::new(DRIVER)
        {
            return Err("USB accessory changed during open".into());
        }
        // SAFETY: The file owns this fd for the lifetime of the stream.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err(io::Error::last_os_error().into());
        }
        // SAFETY: File is moved into the private AsyncFd and never replaced.
        // No operation exposes or closes its descriptor until AsyncFd drops.
        let stream = unsafe { AsyncFd::register(file) }.map_err(io::Error::from)?;
        Ok((Self(stream), peer))
    }
}

impl AsyncRead for Accessory {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if buf.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        loop {
            let mut ready = ready!(self.0.poll_read_ready(cx))?;
            match ready.try_io(|fd| fd.get_ref().read(buf.initialize_unfilled())) {
                Ok(Ok(n)) => {
                    buf.advance(n);
                    return Poll::Ready(Ok(()));
                }
                Ok(Err(e)) if e.kind() != io::ErrorKind::Interrupted => return Poll::Ready(Err(e)),
                _ => continue,
            }
        }
    }
}

impl AsyncWrite for Accessory {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        if buf.is_empty() {
            return Poll::Ready(Ok(0));
        }
        loop {
            let mut ready = ready!(self.0.poll_write_ready(cx))?;
            match ready.try_io(|fd| fd.get_ref().write(buf)) {
                Ok(Err(e)) if e.kind() == io::ErrorKind::Interrupted => continue,
                Ok(result) => return Poll::Ready(result),
                Err(_) => continue,
            }
        }
    }
    // No userspace write buffer or independent half-close on an AOA device.
    // The ACS driver's close path drains queued transfers.
    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.poll_flush(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_acs_device_and_authenticated_peer_are_required() {
        assert_eq!(
            parse(br#"{"index":0,"phone_ip":"192.0.2.2"}"#).unwrap(),
            (0, "192.0.2.2".parse().unwrap())
        );
        for invalid in [
            r#"{"index":"../x","phone_ip":"192.0.2.2"}"#,
            r#"{"index":256,"phone_ip":"192.0.2.2"}"#,
            r#"{"index":0}"#,
            r#"{"index":1,"phone_ip":"::"}"#,
            r#"{"index":1,"phone_ip":"224.0.0.1"}"#,
        ] {
            assert!(parse(invalid.as_bytes()).is_err());
        }
    }
}
