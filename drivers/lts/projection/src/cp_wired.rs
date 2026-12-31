// SPDX-License-Identifier: GPL-3.0-or-later
//! Optional bridge for a provisioned 8.11 wired accessory. An administrator
//! supplies the actual seven-bit chip address. Do not scan the bus, reset the
//! chip or infer a protocol from a certificate. All certificate and challenge
//! operations go through the same stock helper as Bluetooth iAP2.
use crate::{Result, private_file, wired_mfi::Wired};
use base64::{Engine, engine::general_purpose::STANDARD};
use iap2_mfi::{AuthCoprocessor, DEV_ADDR_CANDIDATES, REG_PROTOCOL_MAJOR};
use livi_core_proto::helper_requests::CpRequest;
use livi_cp::helper_sock::HelperSock;
use std::{
    fs,
    io::{self, Read, Write},
    os::{
        fd::AsRawFd,
        unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    },
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream},
    task::JoinHandle,
    time::timeout,
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    i2c_address: u16,
}

fn address(bytes: &[u8]) -> Result<u16> {
    let profile: Profile = serde_json::from_slice(bytes)?;
    if !DEV_ADDR_CANDIDATES.contains(&profile.i2c_address) {
        return Err("unsupported accessory address".into());
    }
    Ok(profile.i2c_address)
}

pub(super) fn configured(state: &Path) -> Result<Option<u16>> {
    let path = state.join("pioneer-mfi.json");
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Ok(m) if m.is_file() && m.len() <= 256 => {}
        _ => return Err("expected a private Pioneer accessory profile".into()),
    }
    match fs::symlink_metadata(state.join("mfi.sock")) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        _ => return Err("select only one CarPlay accessory provider".into()),
    }
    address(&private_file(&path)?).map(Some)
}

// The factory helper accepts exactly one 20-byte request. Only version 2
// of the supported LIVI interface matches that contract. Do not convert,
// truncate or substitute any other protocol's challenge.
fn supported(major: u8) -> Result<()> {
    if major != 2 {
        return Err("accessory protocol incompatible with Pioneer 8.11".into());
    }
    Ok(())
}

fn idle() -> Result<()> {
    if !cfg!(all(target_os = "linux", target_arch = "arm"))
        || Path::new("/tmp/avh-bypass").try_exists()?
        || Path::new("/sys/class/net/usb0").try_exists()?
    {
        return Err("Pioneer accessory is unavailable or in wired use".into());
    }
    Ok(())
}

fn check_version(address: u16) -> Result<u8> {
    idle()?;
    let mut bus = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open("/dev/i2c-3")?;
    let meta = bus.metadata()?;
    if !meta.file_type().is_char_device()
        || libc::major(meta.rdev()) != 89
        || libc::minor(meta.rdev()) != 3
    {
        return Err("wrong Pioneer I2C device".into());
    }
    let fd = bus.as_raw_fd();
    // SAFETY: bus holds a verified i2c-dev FD for the nonblocking lock.
    if unsafe { libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(io::Error::last_os_error().into());
    }
    // SAFETY: I2C_SLAVE takes the validated seven-bit address by value.
    // It refuses an already claimed address. Never force the selection.
    if unsafe { libc::ioctl(fd, 0x0703, libc::c_ulong::from(address)) } != 0 {
        return Err(io::Error::last_os_error().into());
    }
    idle()?;
    // As in iap2-mfi, select the read-only version register, then read
    // one byte. Dropping the file releases the lock before the helper runs.
    bus.write_all(&[REG_PROTOCOL_MAJOR])?;
    let mut version = [0];
    bus.read_exact(&mut version)?;
    supported(version[0])?;
    Ok(version[0])
}

pub(super) struct Accessory {
    address: u16,
    version: u8,
    certificate: Vec<u8>,
}
impl Accessory {
    pub(super) async fn open(address: u16) -> Result<Self> {
        tokio::task::spawn_blocking(move || {
            let version = check_version(address)?;
            let certificate = Wired::default().read_certificate()?;
            Ok(Self {
                address,
                version,
                certificate,
            })
        })
        .await?
    }

    fn respond(&self, challenge: &[u8]) -> Result<Vec<u8>> {
        if challenge.len() != 20 {
            return Err("invalid Pioneer request length".into());
        }
        if check_version(self.address)? != self.version {
            return Err("Pioneer accessory protocol changed during the session".into());
        }
        let mut device = Wired::default();
        if device.read_certificate()? != self.certificate {
            return Err("Pioneer accessory changed during the session".into());
        }
        Ok(device.generate_challenge_response(challenge)?)
    }

    async fn handle(self: Arc<Self>, stream: &mut UnixStream) -> Result<()> {
        // Only this exact process may use the in-process LIVI adapter.
        // An unrelated application under the same account is still refused.
        if stream.peer_cred()?.pid() != Some(std::process::id() as i32) {
            return Err("foreign accessory client".into());
        }
        let mut line = String::new();
        BufReader::new((&mut *stream).take(80))
            .read_line(&mut line)
            .await?;
        let request = line
            .strip_suffix('\n')
            .ok_or("incomplete accessory request")?;
        let parsed = CpRequest::parse(request)?;
        if parsed.to_string() != request {
            return Err("malformed accessory request".into());
        }
        let response = match parsed {
            CpRequest::Certificate => serde_json::json!({
                "ok": true, "data": STANDARD.encode(&self.certificate), "protocolMajor": self.version,
            }),
            CpRequest::Sign(challenge) if challenge.len() == 20 => {
                let response =
                    tokio::task::spawn_blocking(move || self.respond(&challenge)).await??;
                serde_json::json!({"ok": true, "data": STANDARD.encode(response)})
            }
            _ => return Err("unsupported accessory request".into()),
        };
        stream.write_all(format!("{response}\n").as_bytes()).await?;
        Ok(())
    }

    pub(super) fn serve(self, state: &Path) -> Result<(HelperSock, Lease)> {
        let path = state.join(format!(".cp-{}.sock", std::process::id()));
        let listener = UnixListener::bind(&path)?;
        let id = fs::symlink_metadata(&path)?.ino();
        let mut lease = Lease {
            path,
            worker: None,
            id,
        };
        fs::set_permissions(&lease.path, fs::Permissions::from_mode(0o600))?;
        let accessory = Arc::new(self);
        lease.worker = Some(tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                if !matches!(
                    timeout(
                        Duration::from_secs(7),
                        accessory.clone().handle(&mut stream)
                    )
                    .await,
                    Ok(Ok(()))
                ) {
                    let _ = stream
                        .write_all(b"{\"ok\":false,\"error\":\"accessory unavailable\"}\n")
                        .await;
                }
            }
        }));
        Ok((HelperSock::new(lease.path.clone()), lease))
    }
}

pub(super) struct Lease {
    path: PathBuf,
    worker: Option<JoinHandle<()>>,
    id: u64,
}
impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            worker.abort();
        }
        if fs::symlink_metadata(&self.path)
            .is_ok_and(|m| m.file_type().is_socket() && m.ino() == self.id)
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_address_scan_or_protocol_guess() {
        assert_eq!(address(br#"{"i2c_address":16}"#).unwrap(), 16);
        assert_eq!(address(br#"{"i2c_address":17}"#).unwrap(), 17);
        for raw in [
            "{}",
            r#"{"i2c_address":18}"#,
            r#"{"i2c_address":16,"major":2}"#,
            r#"{"i2c_address":16,"i2c_address":17}"#,
        ] {
            assert!(address(raw.as_bytes()).is_err());
        }
        for major in 0..=u8::MAX {
            assert_eq!(supported(major).is_ok(), major == 2);
        }
    }

    #[tokio::test]
    async fn local_transport_checks_profile_and_releases_socket() {
        use std::os::unix::fs::{DirBuilderExt, symlink};
        // Use a short path to stay within sun_path even on long build roots.
        let dir = PathBuf::from(format!("/tmp/avh-cp-test-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        assert_eq!(configured(&dir).unwrap(), None);
        let profile = dir.join("pioneer-mfi.json");
        let source = dir.join("profile");
        fs::write(&source, br#"{"i2c_address":16}"#).unwrap();
        symlink(&source, &profile).unwrap();
        assert!(configured(&dir).is_err());
        fs::remove_file(&profile).unwrap();
        fs::rename(&source, &profile).unwrap();
        fs::set_permissions(&profile, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(configured(&dir).is_err());
        fs::set_permissions(&profile, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(configured(&dir).unwrap(), Some(16));
        let external = dir.join("mfi.sock");
        let listener = UnixListener::bind(&external).unwrap();
        assert!(configured(&dir).is_err());
        drop(listener);
        fs::remove_file(&external).unwrap();
        // Exercise the private transport only. No successful signing path,
        // I2C access, or substitute for session authorization in this test.
        let (client, lease) = Accessory {
            address: 16,
            version: 2,
            certificate: b"transport test".to_vec(),
        }
        .serve(&dir)
        .unwrap();
        let path = lease.path.clone();
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
        assert_eq!(client.certificate().await.unwrap(), b"transport test");
        assert_eq!(client.protocol_major().await.unwrap(), 2);
        assert!(client.sign(&[0; 1]).await.is_err());
        assert!(client.drop_iap2().await.is_err());
        let mut peer = UnixStream::connect(&path).await.unwrap();
        peer.write_all(b"invalid\n").await.unwrap();
        let mut reply = String::new();
        BufReader::new(peer).read_line(&mut reply).await.unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&reply).unwrap()["ok"],
            false
        );
        drop(lease);
        assert!(!path.try_exists().unwrap());
        fs::remove_file(profile).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
