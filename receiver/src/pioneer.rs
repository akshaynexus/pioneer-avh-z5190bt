//! Local endpoint for the vendor Bluetooth application's linked SPP adapter.
//! The Linux kernel cannot attest to link-level Bluetooth security for this
//! userspace stack. Require the actual platform peer and its event flags.
use super::{Config, Gateway, Mode, Result, Session};
use std::{
    fs::{self, File},
    io::Read,
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::{
            fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt},
            net::{UnixListener, UnixStream},
        },
    },
    path::Path,
    time::Duration,
};
#[allow(dead_code)]
#[path = "../platform/profiles.rs"]
mod profiles;
const DIR: &str = "/var/run/avh-rcv";

fn peer(s: &UnixStream) -> Result<()> {
    let mut creds = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = std::mem::size_of_val(&creds) as libc::socklen_t;
    // SAFETY: credentials and length are live writable parameters.
    let result = unsafe {
        libc::getsockopt(
            s.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            std::ptr::addr_of_mut!(creds).cast(),
            &mut len,
        )
    };
    if result != 0
        || len as usize != std::mem::size_of_val(&creds)
        || creds.pid <= 1
        || creds.uid != unsafe { libc::geteuid() }
    {
        return Err("Unknown SPP peer".into());
    }
    let actual = fs::metadata(format!("/proc/{}/exe", creds.pid))?;
    // The DAP wrapper execs the relocated daemon. Check the mount and
    // permissions of the matching inode, never those of the other path.
    for app in [c"/usr/bin/bluetooth", c"/usr/lib/avh/real/bluetooth"] {
        let Ok(expected) = fs::metadata(app.to_str()?) else {
            continue;
        };
        if (actual.dev(), actual.ino()) != (expected.dev(), expected.ino()) {
            continue;
        }
        // Stock SquashFS records the application as 1000:1000, mode 0775.
        let mut volume: libc::statvfs = unsafe { std::mem::zeroed() };
        // SAFETY: app is NUL-terminated and volume is a complete statvfs record.
        let mounted_read_only = unsafe { libc::statvfs(app.as_ptr(), &mut volume) } == 0
            && volume.f_flag & libc::ST_RDONLY != 0;
        let system_owned = expected.uid() == 0 && expected.mode() & 0o022 == 0;
        if mounted_read_only || system_owned {
            return Ok(());
        }
    }
    Err("SPP client must be the installed Bluetooth application".into())
}
fn decode(bytes: [u8; 18]) -> Result<(Mode, [u8; 6], [u8; 6])> {
    if bytes[..4] != profiles::HEADER || bytes[5] != profiles::TRUSTED {
        return Err("Pairing or approval missing".into());
    }
    let mode = match bytes[4] {
        profiles::AA => Mode::Android,
        profiles::IAP | profiles::CP => Mode::Apple,
        _ => return Err("Unknown SPP service".into()),
    };
    let local = bytes[6..12].try_into()?;
    let remote = bytes[12..].try_into()?;
    if local == remote
        || [local, remote]
            .iter()
            .any(|x| *x == [0; 6] || *x == [255; 6])
    {
        return Err("Invalid SPP peer address".into());
    }
    Ok((mode, local, remote))
}
fn connection(mut s: UnixStream) -> Result<(Mode, Session)> {
    peer(&s)?;
    let wait = Some(Duration::from_secs(6));
    s.set_read_timeout(wait)?;
    s.set_write_timeout(wait)?;
    let mut buf = [0; 18];
    s.read_exact(&mut buf)?;
    let (mode, local, remote) = decode(buf)?;
    Ok((
        mode,
        Session {
            stream: File::from(OwnedFd::from(s)),
            local,
            remote,
        },
    ))
}
// A process exit releases the directory lock but leaves the socket name.
// Only the current owner may reclaim a stale socket in this private directory.
fn bind_spp(path: &Path) -> Result<(File, UnixListener)> {
    let owner = File::open(path.parent().ok_or("Missing SPP directory")?)?;
    owner.try_lock()?;
    match fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_socket() => fs::remove_file(path)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Ok(_) => return Err("Unexpected file at SPP endpoint".into()),
        Err(e) => return Err(e.into()),
    }
    Ok((owner, UnixListener::bind(path)?))
}

pub fn serve(config: Config, gateway: Gateway) -> Result<()> {
    if !Path::new(DIR).try_exists()? {
        fs::DirBuilder::new().mode(0o700).create(DIR)?
    }
    let directory = fs::symlink_metadata(DIR)?;
    if !directory.is_dir()
        || directory.uid() != unsafe { libc::geteuid() }
        || directory.mode() & 0o077 != 0
    {
        return Err("Receiver requires its own private runtime directory".into());
    }
    let path = std::ffi::CStr::from_bytes_with_nul(profiles::PATH)?.to_str()?;
    let _control = gateway.listen_if_configured()?;
    let (_owner, server) = bind_spp(Path::new(path))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    println!("Waiting for authorized SPP notifications from the Pioneer Bluetooth application.");
    let mut worker: Option<std::thread::JoinHandle<()>> = None;
    let mut idle = None;
    loop {
        if worker.as_ref().is_none_or(|w| w.is_finished()) {
            config.refresh_idle(&mut idle);
        }
        let mut fds = [avh_receiver::aoa::ready(server.as_raw_fd(), libc::POLLIN)];
        if !avh_receiver::aoa::wait(&mut fds, 3000)? {
            continue;
        }
        let (stream, _) = server.accept()?;
        if worker.as_ref().is_some_and(|w| !w.is_finished()) {
            continue;
        }
        if let Some(join) = worker.take() {
            join.join().map_err(|_| "Receiver session stopped")?;
        }
        let Ok((mode, session)) = connection(stream) else {
            if let Some(mut status) = idle.clone() {
                if status.state == avh_receiver::radio::WirelessState::BtAuthRequired {
                    status.platform = 0;
                    status.error = avh_state::wireless::ERR_BT;
                    status.publish(status.state, Some("Bluetooth handoff refused".into()));
                }
            }
            continue;
        };
        let config = config.clone();
        let gateway = gateway.clone();
        worker = Some(std::thread::spawn(move || {
            if let Err(e) = config.handle(mode, session, &gateway) {
                eprintln!("{mode:?} connection ended. {e}")
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restart_reclaims_only_an_abandoned_socket() {
        let dir = std::env::temp_dir().join(format!("avh-spp-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let path = dir.join("spp");
        let live = bind_spp(&path).unwrap();
        assert!(bind_spp(&path).is_err());
        assert!(UnixStream::connect(&path).is_ok());
        drop(live);
        drop(bind_spp(&path).unwrap());
        fs::remove_file(&path).unwrap();
        fs::write(&path, b"keep").unwrap();
        assert!(bind_spp(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"keep");
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn trusted_application_and_authorization_are_both_required() {
        let mut packet = [0; 18];
        packet[..4].copy_from_slice(&profiles::HEADER);
        packet[4] = profiles::AA;
        packet[6..12].copy_from_slice(&[2, 1, 1, 1, 1, 1]);
        packet[12..].copy_from_slice(&[2, 1, 1, 1, 1, 2]);
        for flag in 0..7 {
            packet[5] = flag;
            assert!(decode(packet).is_err())
        }
        packet[5] = 7;
        assert_eq!(decode(packet).unwrap().0, Mode::Android);
        packet[4] = profiles::IAP;
        assert_eq!(decode(packet).unwrap().0, Mode::Apple);
        packet[4] = 0;
        assert!(decode(packet).is_err());
        let (a, _) = UnixStream::pair().unwrap();
        assert!(peer(&a).is_err());
    }
}
