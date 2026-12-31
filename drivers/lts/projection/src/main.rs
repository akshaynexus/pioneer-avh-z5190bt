// SPDX-License-Identifier: GPL-3.0-or-later

mod adapter;
mod android;
mod av;
mod consts;
mod cp;
mod frame;
mod level;
#[cfg(feature = "loopback")]
mod loopback;
mod output;
mod session;
mod tls;
mod usb;
mod wired_mfi;

use output::{Output, Target};
use std::{
    fs,
    io::{self, Read},
    net,
    os::{
        fd::{AsFd, AsRawFd},
        unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    },
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::net::TcpStream;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

fn private_dir(path: &Path) -> Result<()> {
    let m = fs::symlink_metadata(path)?;
    // SAFETY: geteuid has no arguments or preconditions.
    if !m.is_dir() || m.mode() & 0o777 != 0o700 || m.uid() != unsafe { libc::geteuid() } {
        return Err("private 0700 receiver directory required".into());
    }
    Ok(())
}

fn private_file(path: &Path) -> Result<Vec<u8>> {
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let m = file.metadata()?;
    // SAFETY: geteuid has no arguments or preconditions.
    if !m.is_file() || m.mode() & 0o077 != 0 || m.uid() != unsafe { libc::geteuid() } {
        return Err("private receiver file required".into());
    }
    let mut bytes = Vec::new();
    file.take(1048577).read_to_end(&mut bytes)?;
    if bytes.len() > 1048576 {
        return Err("receiver file over 1 MiB".into());
    }
    Ok(bytes)
}

// A per-directory process lock prevents two sessions from replacing each
// other's sockets. Never unlink a non-socket at a well-known service path.
struct Sockets(Vec<PathBuf>);
impl Sockets {
    fn new(paths: &[&str]) -> Result<Self> {
        let mut owned = Vec::new();
        for path in paths {
            match fs::symlink_metadata(path) {
                Ok(m) if m.file_type().is_socket() => fs::remove_file(path)?,
                Ok(_) => return Err("expected a receiver socket".into()),
                Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                Err(e) => return Err(e.into()),
            }
            owned.push(PathBuf::from(path));
        }
        Ok(Self(owned))
    }
    fn protect(&self) -> Result<()> {
        for path in &self.0 {
            fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        }
        Ok(())
    }
}
impl Drop for Sockets {
    fn drop(&mut self) {
        for path in &self.0 {
            if fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_socket()) {
                let _ = fs::remove_file(path);
            }
        }
    }
}

fn socket() -> Result<TcpStream> {
    // A single TCP stream inherited from the receiver. No listening port here.
    let s = net::TcpStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    s.peer_addr()?;
    s.set_nonblocking(true)?;
    s.set_nodelay(true)?;
    Ok(TcpStream::from_std(s)?)
}

async fn live(app: &'static str, state: &Path, media: Arc<Output>) -> Result<()> {
    match app {
        "android-auto" => {
            android::configure(state)?;
            android::run(socket()?, state, media).await
        }
        "android-usb" => {
            android::configure(state)?;
            android::usb(state, media).await
        }
        "carplay" => cp::run(socket()?, state, media).await,
        _ => Err("unknown projection protocol".into()),
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.as_slice() == ["--about"] {
        println!(
            "Based on LIVI by Lasse Heitgres (https://github.com/f-io/LIVI)\nGPL-3.0-or-later"
        );
        return Ok(());
    }
    let [mode, dir] = args.as_slice() else {
        return Err(
            "usage: avh-projection android-auto|android-usb|carplay|android-info|carplay-info|status STATE".into(),
        );
    };
    let state = Path::new(dir);
    private_dir(state)?;
    let lock = fs::File::open(state)?;
    // SAFETY: lock is an open directory FD and lives through the entire run.
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err("receiver already in use".into());
    }
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .map_err(|_| "TLS initialization failed")?;
    #[cfg(feature = "loopback")]
    match mode.as_str() {
        "--lab-cp-media" => {
            return tokio::time::timeout(
                std::time::Duration::from_secs(40),
                cp::check_material(state),
            )
            .await?;
        }
        "--lab-identities" => return loopback::generate(state),
        "--lab-usb" | "--lab-usb-material" => {
            return tokio::time::timeout(
                std::time::Duration::from_secs(50),
                loopback::usb_phone(state, mode == "--lab-usb-material"),
            )
            .await?;
        }
        "--lab-phone" => {
            return tokio::time::timeout(
                std::time::Duration::from_secs(50),
                loopback::wireless_phone(state, socket()?),
            )
            .await?;
        }
        _ => {}
    }
    #[cfg(feature = "loopback")]
    if mode == "--loopback" || mode == "--loopback-panel" {
        return tokio::time::timeout(
            std::time::Duration::from_secs(75),
            loopback::check(
                state,
                if mode == "--loopback-panel" {
                    Target::Panel
                } else {
                    Target::Verify
                },
            ),
        )
        .await?;
    }
    if mode == "status" {
        // Only report local prerequisites. There is no phone connection,
        // discovery broadcast, USB open or access to pairing identities.
        let android = if android::configure(state).is_ok() {
            "identity_loaded"
        } else {
            "identity_unavailable"
        };
        println!(
            "{}",
            serde_json::json!({
                "android_auto": android,
                "android_usb": usb::status(state),
                "carplay": cp::status(state).await,
            })
        );
        return Ok(());
    }
    if mode == "carplay-info" {
        return tokio::time::timeout(std::time::Duration::from_secs(5), cp::announcement(state))
            .await?;
    }
    if mode == "android-info" {
        return android::configure(state);
    }
    let app = match mode.as_str() {
        "android-auto" => "android-auto",
        "android-usb" => "android-usb",
        "carplay" => "carplay",
        _ => return Err("unknown projection protocol".into()),
    };
    let output = Output::new(
        if app == "android-usb" {
            "android-auto"
        } else {
            app
        },
        Target::Panel,
    );
    let result = tokio::select! {
        result=live(app,state,output.clone())=>result,
        error=output.failed()=>Err(error.into()),
    };
    output.finish()?;
    result
}
