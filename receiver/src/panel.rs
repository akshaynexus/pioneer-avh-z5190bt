// SPDX-License-Identifier: GPL-3.0-or-later
//! Display ownership shared by live sessions and the isolated media fixture.

use crate::Result;
use std::{
    io::{self, Read, Write},
    net::Shutdown,
    os::{
        fd::AsRawFd,
        unix::net::{UnixDatagram, UnixStream},
    },
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};

/// Material stays the only display writer. A one-use ticket pairs its video
/// buffer to this receiver session. Only a presented frame enables input.
pub struct PanelLease {
    control: UnixStream,
    commands: PathBuf,
    worker: Option<thread::JoinHandle<io::Result<()>>>,
}

impl PanelLease {
    /// Bind the child process to the panel's private video buffer.
    pub fn acquire(state: &Path, mode: &str, program: &mut Command) -> Result<Self> {
        let commands = state.join(match mode {
            "android-auto" | "android-usb" => "aa-control.sock",
            "carplay" => "cp-control.sock",
            _ => return Err("Unknown projection owner".into()),
        });
        let mut control = avh_state::boot::Command::ProjectManaged.send()?;
        let mut grant = [0];
        control.read_exact(&mut grant)?;
        if grant != [1] {
            return Err("Material display is unavailable or suspended".into());
        }
        let mut ticket = [0; 16];
        control.read_exact(&mut ticket)?;
        program.env(
            "AVH_MATERIAL_VIDEO",
            format!("{:032x}", u128::from_be_bytes(ticket)),
        );
        control.set_read_timeout(None)?;
        Ok(Self {
            control,
            commands,
            worker: None,
        })
    }
    /// Accept touch events only once the decoder has presented live video.
    pub fn pump(&mut self, playing: bool) -> Result<()> {
        if let Some(worker) = &self.worker {
            if worker.is_finished() {
                return Err("Material reclaimed display or input closed".into());
            }
            return Ok(());
        }
        if !playing {
            let mut pfd = libc::pollfd {
                fd: self.control.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: poll borrows one valid descriptor for this call.
            if unsafe { libc::poll(&mut pfd, 1, 0) } != 0 {
                return Err("Material revoked projection focus".into());
            }
            return Ok(());
        }
        let commands = UnixDatagram::unbound()?;
        commands.connect(&self.commands)?;
        commands.set_write_timeout(Some(Duration::from_millis(80)))?;
        let mut input = self.control.try_clone()?;
        self.control.write_all(&[1])?;
        self.worker = Some(thread::Builder::new().name("material-input".into()).spawn(
            move || loop {
                let mut data = [0; 5];
                input.read_exact(&mut data)?;
                let command = avh_state::projection_input::Input::decode(data)
                    .ok_or(io::ErrorKind::InvalidData)?
                    .command();
                if commands.send(command.as_bytes())? != command.len() {
                    return Err(io::ErrorKind::WriteZero.into());
                }
            },
        )?);
        Ok(())
    }
}
impl Drop for PanelLease {
    fn drop(&mut self) {
        let _ = self.control.shutdown(Shutdown::Both);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    #[test]
    fn lease_forwards_only_live_panel_input_and_honors_revocation() {
        use avh_state::projection_input::Input;
        use std::{fs, os::unix::fs::DirBuilderExt};
        let root = std::env::temp_dir().join(format!("avh-focus-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        for name in ["aa-control.sock", "cp-control.sock"] {
            let commands = root.join(name);
            let conn = UnixDatagram::bind(&commands).unwrap();
            conn.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let (control, mut server) = UnixStream::pair().unwrap();
            let mut lease = PanelLease {
                control,
                commands,
                worker: None,
            };
            server
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            lease.pump(false).unwrap();
            assert!(lease.worker.is_none());
            lease.pump(true).unwrap();
            let mut ready = [0];
            server.read_exact(&mut ready).unwrap();
            assert_eq!(ready, [1]);
            let mut buf = [0; 64];
            for event in [
                Input::Touch {
                    x: 384,
                    y: 200,
                    down: true,
                },
                Input::Touch {
                    x: 384,
                    y: 200,
                    down: false,
                },
                Input::Next,
            ] {
                server.write_all(&event.packet()).unwrap();
                let n = conn.recv(&mut buf).unwrap();
                assert_eq!(&buf[..n], event.command().as_bytes());
            }
            drop(server);
            let start = Instant::now();
            while lease.pump(true).is_ok() {
                assert!(start.elapsed() < Duration::from_secs(2));
                thread::yield_now();
            }
        }
        fs::remove_dir_all(root).unwrap();
        let (control, server) = UnixStream::pair().unwrap();
        drop(server);
        let mut lease = PanelLease {
            control,
            commands: PathBuf::new(),
            worker: None,
        };
        assert!(lease.pump(false).is_err());
    }
}
