// SPDX-License-Identifier: GPL-3.0-or-later
//! Wired and wireless handoff to the GPL media process on Linux 6. The default
//! configuration continues to use the receiver's external transports.
use avh_receiver::{
    bonjour::PublicService,
    panel::PanelLease,
    wifi::{self, AccessPoint},
    Result,
};
use avh_state::connection::Mode;
use serde::Deserialize;
use std::{
    ffi::CString,
    io,
    net::{SocketAddr, SocketAddrV6, TcpListener, TcpStream},
    os::{
        fd::OwnedFd,
        unix::{net::UnixDatagram, process::CommandExt},
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    state: PathBuf,
    #[serde(default)]
    android_auto: bool,
    #[serde(default)]
    carplay: bool,
    #[serde(default)]
    material_panel: bool,
}

impl Settings {
    pub fn enabled(&self, mode: Mode) -> bool {
        match mode {
            Mode::Android => self.android_auto,
            Mode::Apple => self.carplay,
        }
    }

    pub fn validate(&self, usb_bridge: bool, apple_profile: bool) -> Result<()> {
        if !self.state.is_absolute() || self.state.parent().is_none() {
            return Err("Expected an absolute private projection directory".into());
        }
        if !self.carplay && !self.android_auto {
            return Err("Select a local projection service".into());
        }
        if self.carplay && !apple_profile {
            return Err("An authorized CarPlay accessory profile is required".into());
        }
        if self.android_auto && usb_bridge {
            return Err("Choose either local Android Auto or the USB bridge".into());
        }
        Ok(())
    }

    pub fn readiness(&self, wifi: avh_state::wireless::WirelessState) -> Result<serde_json::Value> {
        let child = service("status", &self.state)?
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()?;
        if !child.status.success() {
            return Err("Projection is busy or its private directory is unavailable".into());
        }
        let local: serde_json::Value = serde_json::from_slice(&child.stdout)?;
        // Deliberately omit interface names, SSIDs, peer addresses, paths
        // and any raw messages returned by the helper.
        let field = |name: &str, values: &[&'static str]| -> Result<&'static str> {
            values
                .iter()
                .copied()
                .find(|v| local[name].as_str() == Some(*v))
                .ok_or_else(|| "Unexpected receiver status".into())
        };
        let panel = if !self.material_panel {
            "external"
        } else if avh_state::boot::Command::Status.request().is_ok() {
            "responding"
        } else {
            "unavailable"
        };
        Ok(serde_json::json!({
            "wifi": wifi,
            "material": panel,
            "android_auto_enabled": self.android_auto,
            "android_auto": field("android_auto", &["identity_loaded","identity_unavailable"])?,
            "android_usb": field("android_usb", &["unconfigured","invalid_config","driver_unavailable","device_absent","invalid_device","enumerated"])?,
            "carplay_enabled": self.carplay,
            "carplay": field("carplay", &["helper_absent","invalid_helper","helper_timeout","helper_rejected","certificate_available","pioneer_unavailable","pioneer_certificate_available"])?,
        }))
    }

    pub fn check_accessory(&self, auth: avh_receiver::carplay::Authentication) -> Result<()> {
        if self.carplay
            && auth != avh_receiver::carplay::Authentication::PioneerWired
            && self.state.join("pioneer-mfi.json").try_exists()?
        {
            return Err("The local Pioneer accessory requires pioneer_wired for iAP2".into());
        }
        Ok(())
    }

    pub fn check_android(&self) -> Result<()> {
        let status = service("android-info", &self.state)?
            .stdin(Stdio::null())
            .status()?;
        if !status.success() {
            return Err("Check Android Auto trust store and receiver identity".into());
        }
        Ok(())
    }

    pub fn android(
        &self,
        phone: TcpStream,
        mut health: impl FnMut() -> Result<()>,
        mut connected: impl FnMut(),
    ) -> Result<()> {
        let mut media = Process::launch(
            "android-auto",
            &self.state,
            phone,
            self.material_panel,
            None,
        )?;
        let mut reported = false;
        loop {
            health()?;
            match media.poll()? {
                State::Done => return Ok(()),
                State::Playing if !reported => {
                    connected();
                    reported = true;
                }
                _ => {}
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    pub fn invite(
        &self,
        ap: &AccessPoint,
        bluetooth: [u8; 6],
    ) -> Result<(Invitation, PublicService)> {
        if bluetooth == [0; 6] || bluetooth == [0xff; 6] {
            return Err("Missing local Bluetooth adapter address".into());
        }
        // Do not offer a service when the helper has no accessory certificate.
        // The information command returns only the advertised public values.
        let info = service("carplay-info", &self.state)?
            .stdin(Stdio::null())
            .stderr(Stdio::inherit())
            .output()?;
        if !info.status.success() {
            return Err("Check the local CarPlay MFi helper".into());
        }
        let name = CString::new(ap.interface())?;
        // SAFETY: name is a live NUL-terminated interface name.
        let scope = unsafe { libc::if_nametoindex(name.as_ptr()) };
        if scope == 0 {
            return Err(io::Error::last_os_error().into());
        }
        let ip = wifi::link_local(ap.interface())?;
        if !ip.is_unicast_link_local() {
            return Err("Expected the AP link-local address".into());
        }
        let listener = TcpListener::bind(SocketAddrV6::new(ip, 0, 0, scope))?;
        listener.set_nonblocking(true)?;
        let service = announcement(&info.stdout, listener.local_addr()?.port())?;
        Ok((
            Invitation {
                listener,
                bluetooth,
                scope,
                state: self.state.clone(),
                material_panel: self.material_panel,
                media: None,
            },
            service,
        ))
    }
}

fn announcement(info: &[u8], port: u16) -> Result<PublicService> {
    let mut values = std::str::from_utf8(info)?
        .lines()
        .filter_map(|line| line.strip_prefix("AVH-SERVICE "));
    let data = values.next().ok_or("CarPlay service unavailable")?;
    let mut fields = data.split_ascii_whitespace();
    let service = PublicService {
        port,
        device_id: fields.next().ok_or("No accessory ID")?.into(),
        public_key: fields.next().ok_or("No accessory key")?.into(),
        source_version: fields.next().ok_or("No source version")?.into(),
    };
    if port == 0
        || values.next().is_some()
        || fields.next().is_some()
        || !service.complete()
        || service.source_version.len() > 32
        || !service
            .source_version
            .bytes()
            .all(|b| b.is_ascii_digit() || b == b'.')
    {
        return Err("Invalid CarPlay announcement".into());
    }
    Ok(service)
}

pub struct Invitation {
    bluetooth: [u8; 6],
    listener: TcpListener,
    scope: u32,
    state: PathBuf,
    material_panel: bool,
    media: Option<Process>,
}

impl Invitation {
    /// Only called by the iAP2 engine following authenticated invitation.
    pub fn poll(&mut self) -> Result<bool> {
        if self.media.is_none() {
            let (phone, peer) = match self.listener.accept() {
                Ok(v) => v,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(false),
                Err(e) => return Err(e.into()),
            };
            if !matches!(peer,SocketAddr::V6(addr) if addr.ip().is_unicast_link_local() && addr.scope_id()==self.scope)
            {
                return Err("CarPlay peer outside the wireless interface".into());
            }
            self.media = Some(Process::launch(
                "carplay",
                &self.state,
                phone,
                self.material_panel,
                Some(self.bluetooth),
            )?);
        }
        Ok(matches!(
            self.media
                .as_mut()
                .ok_or("CarPlay receiver missing")?
                .poll()?,
            State::Playing
        ))
    }
}

fn service(mode: &str, state: &Path) -> Result<Command> {
    let mut cmd = Command::new(std::env::current_exe()?.with_file_name("avh-projection"));
    cmd.arg(mode)
        .arg(state)
        .env_remove("LD_PRELOAD")
        .env_remove("AVH_CARPLAY_LOCAL_BT")
        .env_remove("AVH_MATERIAL_VIDEO");
    Ok(cmd)
}

#[derive(Debug, PartialEq)]
enum State {
    Opening,
    Playing,
    Done,
}

struct Process {
    child: Child,
    events: UnixDatagram,
    start: Instant,
    frame: bool,
    panel: Option<PanelLease>,
}

/// One wired accessory. Leave Bluetooth, access points and the legacy
/// Android virtual USB bridge alone. Hold the same display lease as Wi-Fi.
pub fn usb(state: &Path) -> Result<()> {
    if !state.is_absolute() {
        return Err("Use an absolute USB projection state directory".into());
    }
    let mut media = Process::start("android-usb", state, Stdio::null(), true, None)?;
    loop {
        match media.poll()? {
            State::Done => return Ok(()),
            State::Opening | State::Playing => thread::sleep(Duration::from_millis(50)),
        }
    }
}

impl Process {
    fn launch(
        mode: &str,
        state: &Path,
        phone: TcpStream,
        material: bool,
        bluetooth: Option<[u8; 6]>,
    ) -> Result<Self> {
        Self::start(
            mode,
            state,
            Stdio::from(OwnedFd::from(phone)),
            material,
            bluetooth,
        )
    }

    fn start(
        mode: &str,
        state: &Path,
        input: Stdio,
        material: bool,
        bluetooth: Option<[u8; 6]>,
    ) -> Result<Self> {
        let (events, log) = UnixDatagram::pair()?;
        events.set_nonblocking(true)?;
        let mut program = service(mode, state)?;
        let panel = material
            .then(|| PanelLease::acquire(state, mode, &mut program))
            .transpose()?;
        // Session::local was read from the authorized RFCOMM socket and
        // converted from bdaddr_t to display order. Never send the phone's
        // address or use a persistent accessory ID as the Bluetooth radio.
        if let Some([a, b, c, d, e, f]) = bluetooth {
            program.env(
                "AVH_CARPLAY_LOCAL_BT",
                format!("{a:02X}:{b:02X}:{c:02X}:{d:02X}:{e:02X}:{f:02X}"),
            );
        }
        let child = program
            .process_group(0)
            .stdin(input)
            .stdout(Stdio::from(OwnedFd::from(log)))
            .spawn()?;
        Ok(Self {
            child,
            events,
            start: Instant::now(),
            frame: false,
            panel,
        })
    }

    // Never treat a TCP connection or a log line mentioning a frame as proof
    // of successful projection. The sink writes this record after drawing.
    fn read_frames(&mut self) -> Result<()> {
        let mut data = [0u8; 256];
        for _ in 0..128 {
            match self.events.recv(&mut data) {
                Ok(n) if &data[..n] == b"AVH-PROJECTION-FRAME\n" => self.frame = true,
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }
    fn poll(&mut self) -> Result<State> {
        let was_playing = self.frame;
        self.read_frames()?;
        if let Some(status) = self.child.try_wait()? {
            // A final presentation can arrive between recv and waitpid.
            self.read_frames()?;
            if !status.success() || !self.frame {
                return Err("Projection stopped before a clean media shutdown".into());
            }
            return Ok(if was_playing {
                State::Done
            } else {
                State::Playing
            });
        }
        if !self.frame && self.start.elapsed() > Duration::from_secs(45) {
            return Err("Timed out waiting for projection video".into());
        }
        if let Some(panel) = &mut self.panel {
            panel.pump(self.frame)?;
        }
        Ok(if self.frame {
            State::Playing
        } else {
            State::Opening
        })
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // On a disconnect, stop both sinks before returning the display.
        // The unreaped child is the leader of its own process group.
        if matches!(self.child.try_wait(), Ok(None)) {
            let pid = self.child.id() as libc::pid_t;
            if pid > 1 {
                // SAFETY: the group is owned by this launch and is still live.
                unsafe {
                    libc::kill(-pid, libc::SIGKILL);
                }
            }
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;
    fn config(data: &str) -> bool {
        serde_json::from_str::<Config>(data).is_ok_and(|cfg| cfg.validate().is_ok())
    }
    #[test]
    fn local_transport_is_explicit_and_unambiguous() {
        assert!(config(
            r#"{"ssid":"Test","channel":36,"projection":{"state":"/data/phone","android_auto":true}}"#
        ));
        assert!(config(
            r#"{"ssid":"Test","channel":36,"carplay":"pioneer_wired","projection":{"state":"/data/phone","android_auto":true,"carplay":true}}"#
        ));
        for bad in [
            r#"{"ssid":"Test","channel":36,"projection":{"state":"tmp","android_auto":true}}"#,
            r#"{"ssid":"Test","channel":36,"projection":{"state":"/data/phone","carplay":true}}"#,
            r#"{"ssid":"Test","channel":36,"android_virtual_port":1,"projection":{"state":"/data/phone","android_auto":true}}"#,
            r#"{"ssid":"Test","channel":36,"projection":{"state":"/data/phone","unknown":true}}"#,
        ] {
            assert!(!config(bad), "{bad}");
        }
    }
    #[test]
    fn announcement_needs_one_complete_record() {
        let ok = format!(
            "AVH-SERVICE 1A:02:03:04:05:06 {} 950.7.1\n",
            "42".repeat(32)
        );
        assert!(announcement(ok.as_bytes(), 7000).is_ok());
        assert!(announcement(ok.as_bytes(), 0).is_err());
        assert!(announcement(format!("{ok}{ok}").as_bytes(), 7000).is_err());
        assert!(announcement(&ok.as_bytes()[..30], 7000).is_err());
    }
}
