// SPDX-License-Identifier: GPL-3.0-or-later
//! Based on LIVI by Lasse Heitgres (https://github.com/f-io/LIVI).
//! One inherited, authorized control connection. Pairing and MFi operations
//! remain in the pinned livi-cp stack and the provisioned helper.
use std::fs;
use std::io;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::Path;
use std::sync::Arc;

use livi_cp::helper_sock::HelperSock;
use livi_cp::hid::{KnobState, media_button};
use livi_cp::identity;
use livi_cp::info::{DisplayConfig, InfoConfig};
use livi_cp::pairings::Pairings;
use livi_cp::stack::{self, StackCmd, StackConfig, StackCtx, Touch};
use tokio::net::{TcpStream, UnixDatagram};
use tokio::sync::{mpsc, watch};

use crate::{Output, Result, Sockets, private_dir, private_file};

#[path = "cp_wired.rs"]
mod wired;

#[path = "cp_media.rs"]
mod media;

#[cfg(feature = "loopback")]
#[path = "cp_check.rs"]
mod loopback;
#[cfg(feature = "loopback")]
pub use loopback::{check, check_material, check_media};

const WIDTH: u16 = 800;
const HEIGHT: u16 = 480;
const VERSION: &str = "950.7.1"; // LIVI's pinned default

fn radio(address: &str) -> Result<String> {
    let b = address.as_bytes();
    if b.len() != 17
        || !b.iter().enumerate().all(|(i, c)| {
            if i % 3 == 2 {
                *c == b':'
            } else {
                c.is_ascii_hexdigit()
            }
        })
        || matches!(
            address.to_ascii_uppercase().as_str(),
            "00:00:00:00:00:00" | "FF:FF:FF:FF:FF:FF"
        )
    {
        return Err("invalid local Bluetooth address".into());
    }
    Ok(address.to_ascii_uppercase())
}

fn config(accessory: String, bt_mac: String) -> StackConfig {
    StackConfig {
        info: InfoConfig {
            device_name: "AVH Projection".into(),
            // The paired Bluetooth adapter and stable accessory identity
            // describe different things, even when the phone sees both.
            bt_mac,
            device_id: accessory,
            source_version: VERSION.into(),
            hevc: false,
            video_playback: false,
            main: DisplayConfig {
                width_pixels: WIDTH.into(),
                height_pixels: HEIGHT.into(),
                fps: Some(30),
                primary_input_device: Some(1),
                ..DisplayConfig::default()
            },
            cluster: None,
            entertainment_sample_rate: 48000,
            disable_audio_output: false,
            oem_label: String::new(),
            icons: vec![],
            right_hand_drive: false,
            theme_displays: None,
            appearance_setting: 0,
        },
        audio_device: "hw:0,0".into(),
        audio_input_device: String::new(),
        vehicle_climate: false,
        app_version: env!("CARGO_PKG_VERSION").into(),
        app_build_date: String::new(),
        cluster_url: String::new(),
        vehicle_variant: String::new(),
        engines: Default::default(),
        cluster_content: None,
        images: vec![],
    }
}

fn touch(words: &[&str]) -> Option<Touch> {
    let [x, y, down @ ("0" | "1")] = words else {
        return None;
    };
    let (x, y) = (x.parse::<u16>().ok()?, y.parse::<u16>().ok()?);
    (x < WIDTH && y < HEIGHT).then_some(Touch {
        x: f64::from(x) / f64::from(WIDTH),
        y: f64::from(y) / f64::from(HEIGHT),
        down: *down == "1",
    })
}

fn command(packet: &[u8]) -> Option<StackCmd> {
    let words = std::str::from_utf8(packet)
        .ok()?
        .split_ascii_whitespace()
        .collect::<Vec<_>>();
    Some(match words.as_slice() {
        ["touch", coords @ ..] if matches!(coords.len(), 3 | 6) => StackCmd::Touches(
            coords
                .as_chunks::<3>()
                .0
                .iter()
                .map(|point| touch(point))
                .collect::<Option<Vec<_>>>()?,
        ),
        ["key", key @ ("home" | "back" | "select")] => StackCmd::Knob {
            state: KnobState {
                home: *key == "home",
                back: *key == "back",
                select: *key == "select",
                ..Default::default()
            },
            momentary: true,
        },
        ["key", key] => StackCmd::Media(match *key {
            "play" => media_button::PLAY,
            "pause" => media_button::PAUSE,
            "toggle" => media_button::PLAY_PAUSE,
            "next" => media_button::NEXT,
            "prev" => media_button::PREV,
            _ => return None,
        }),
        ["keyframe"] => StackCmd::Keyframe,
        ["stop"] => StackCmd::Stop,
        _ => return None,
    })
}

fn load_identity(state: &Path) -> Result<(identity::Identity, String)> {
    // Existing files must pass the same ownership and size checks as the
    // parent. New accessory identity and pairings use LIVI's private writer.
    for name in ["identity.json", "pairings.json", "accessory-id"] {
        let path = state.join(name);
        match fs::symlink_metadata(&path) {
            Ok(_) => {
                private_file(&path)?;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    let identity = identity::load_or_create(&state.join("identity.json"));
    let accessory =
        identity::accessory_id(&state.join("accessory-id"), &identity.pairing_id, || None);
    private_file(&state.join("identity.json"))?;
    private_file(&state.join("accessory-id"))?;
    Ok((identity, accessory))
}

fn context(
    socket: &TcpStream,
    state: &Path,
    output: Arc<Output>,
    helper: HelperSock,
    bluetooth: String,
) -> Result<(Arc<StackCtx<media::Backend>>, watch::Sender<StackConfig>)> {
    let (identity, accessory) = load_identity(state)?;
    let (settings, config) = watch::channel(config(accessory, bluetooth));
    let ctx = StackCtx {
        identity,
        pairings: Pairings::new(state.join("pairings.json")),
        helper,
        config,
        media: Arc::new(media::Backend::new(socket, output)?),
        refresh: None,
        debug: false,
        video_capture: None,
    };
    Ok((Arc::new(ctx), settings))
}

// Keep phone volume, media trim and a temporary navigation duck independent.
// Only stereo music is advertised in this build. Ignore changes to other
// streams and leave amplifier and steering controls under receiver ownership.
struct Playback {
    master: f64,
    music: f64,
    duck: f64,
}

impl Default for Playback {
    fn default() -> Self {
        Self {
            master: 1.,
            music: 1.,
            duck: 1.,
        }
    }
}

impl Playback {
    fn event(&mut self, event: stack::StackEvent) -> Option<StackCmd> {
        use stack::{AudioKind, StackEvent};
        let ramp_ms = match event {
            StackEvent::MainScreenReady => return Some(StackCmd::Keyframe),
            StackEvent::HostUiRequested => return Some(StackCmd::Stop),
            StackEvent::Duck { level, duration_ms } if level.is_finite() => {
                self.duck = level.clamp(0., 1.);
                duration_ms.min(2000)
            }
            StackEvent::Volume { name, level } if level.is_finite() => {
                let target = match name {
                    "volume" => &mut self.master,
                    "audioVolume" => &mut self.music,
                    _ => return None,
                };
                *target = level.clamp(0., 1.);
                20
            }
            StackEvent::AudioActive {
                profile,
                active: true,
            } if profile.kind == AudioKind::Media => 0,
            _ => return None,
        };
        Some(StackCmd::StreamVolume {
            kind: AudioKind::Media,
            level: self.master * self.music * self.duck,
            ramp_ms,
        })
    }
}

fn control_socket(state: &Path) -> Result<(Sockets, UnixDatagram)> {
    let path = state.join("cp-control.sock");
    let sockets = Sockets::new(&[path.to_str().ok_or("invalid control socket path")?])?;
    let control = UnixDatagram::bind(path)?;
    sockets.protect()?;
    Ok((sockets, control))
}

async fn serve(
    socket: TcpStream,
    state: &Path,
    output: Arc<Output>,
    helper: HelperSock,
    bluetooth: String,
) -> Result<()> {
    let (ctx, _settings) = context(&socket, state, output, helper, bluetooth)?;
    let (_sockets, control) = control_socket(state)?;

    let (commands, rx) = mpsc::unbounded_channel();
    let (tx, mut events) = mpsc::unbounded_channel();
    // The stock stack only opens the requested media after pair verification.
    commands.send(StackCmd::VideoActive(true))?;
    commands.send(StackCmd::AudioActive(true))?;
    let stack = stack::run(socket.into(), ctx, rx, tx);
    tokio::pin!(stack);
    let mut playback = Playback::default();
    let mut buf = [0u8; 128];
    loop {
        tokio::select! {
            _ = &mut stack => return Ok(()),
            Some(event) = events.recv() => {
                if let Some(cmd) = playback.event(event) {
                    commands.send(cmd)?;
                }
            }
            n = control.recv(&mut buf) => {
                let n = n?;
                if n < buf.len() && let Some(cmd) = command(&buf[..n]) {
                    commands.send(cmd)?;
                }
            }
        }
    }
}

fn helper_socket(info: &fs::Metadata) -> bool {
    // The parent is a private, owner-only directory. Disallow a socket
    // replaced by another account, even if the filename is correct.
    // SAFETY: geteuid has no arguments or preconditions.
    info.file_type().is_socket() && info.uid() == unsafe { libc::geteuid() }
}

async fn provisioned_helper(state: &Path) -> Result<(HelperSock, Option<wired::Lease>)> {
    private_dir(state)?;
    if let Some(address) = wired::configured(state)? {
        let (helper, lease) = wired::Accessory::open(address).await?.serve(state)?;
        // Exercise LIVI's actual request path before publishing this service.
        if helper.certificate().await?.is_empty() || helper.protocol_major().await? != 2 {
            return Err("Pioneer accessory unavailable".into());
        }
        return Ok((helper, Some(lease)));
    }
    let path = state.join("mfi.sock");
    if !fs::symlink_metadata(&path).is_ok_and(|m| helper_socket(&m)) {
        return Err("expected a provisioned LIVI MFi helper socket".into());
    }
    let helper = HelperSock::new(path);
    // Check availability before writing identity state or accepting a session.
    // LIVI still performs the real per-session authorization with this helper.
    if helper.certificate().await?.is_empty() || helper.protocol_major().await? == 0 {
        return Err("MFi helper has no accessory certificate or protocol".into());
    }
    Ok((helper, None))
}

// A check must never create an identity, change a pairing database or
// request a signature. Only the session calls announcement and serve.
pub async fn status(state: &Path) -> &'static str {
    if private_dir(state).is_err() {
        return "invalid_helper";
    }
    match wired::configured(state) {
        Err(_) => return "invalid_helper",
        Ok(Some(addr)) => {
            return match tokio::time::timeout(
                std::time::Duration::from_secs(6),
                wired::Accessory::open(addr),
            )
            .await
            {
                Ok(Ok(_)) => "pioneer_certificate_available",
                Ok(Err(_)) => "pioneer_unavailable",
                Err(_) => "helper_timeout",
            };
        }
        Ok(None) => {}
    }
    let path = state.join("mfi.sock");
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return "helper_absent",
        Ok(info) if helper_socket(&info) => {}
        _ => return "invalid_helper",
    }
    match tokio::time::timeout(std::time::Duration::from_secs(3), provisioned_helper(state)).await {
        Ok(Ok(_)) => "certificate_available",
        Ok(Err(_)) => "helper_rejected",
        Err(_) => "helper_timeout",
    }
}

pub async fn announcement(state: &Path) -> Result<()> {
    // A missing accessory must not result in an advertised service. Release
    // the helper before the Bluetooth bootstrap uses the coprocessor.
    provisioned_helper(state).await?;
    let (identity, accessory) = load_identity(state)?;
    println!(
        "AVH-SERVICE {} {} {}",
        accessory,
        identity.pk_hex(),
        VERSION
    );
    Ok(())
}

pub async fn run(socket: TcpStream, state: &Path, media: Arc<Output>) -> Result<()> {
    let (helper, _lease) = provisioned_helper(state).await?;
    let bt = radio(&std::env::var("AVH_CARPLAY_LOCAL_BT")?)?;
    serve(socket, state, media, helper, bt).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bluetooth_address_is_independent_of_the_persistent_accessory() {
        let cfg = config(
            "02:01:02:03:04:05".into(),
            radio("0c:17:42:5e:ff:21").unwrap(),
        );
        assert_eq!(cfg.info.device_id, "02:01:02:03:04:05");
        assert_eq!(cfg.info.bt_mac, "0C:17:42:5E:FF:21");
        for bad in [
            "",
            "00:00:00:00:00:00",
            "FF:FF:FF:FF:FF:FF",
            "aa:bb:cc:dd:ee!",
            "GG:BB:CC:DD:EE:FF",
            "0A-0B-0C-0D-0E-0F",
        ] {
            assert!(radio(bad).is_err());
        }
    }
    #[test]
    fn phone_requests_restore_media_level_after_duck_and_return_to_material() {
        use stack::{AudioKind, StackEvent};
        let mut playback = Playback::default();
        let volume = |level, ramp_ms| {
            Some(StackCmd::StreamVolume {
                kind: AudioKind::Media,
                level,
                ramp_ms,
            })
        };
        assert_eq!(
            playback.event(StackEvent::Volume {
                name: "audioVolume",
                level: 0.5
            }),
            volume(0.5, 20)
        );
        assert_eq!(
            playback.event(StackEvent::Volume {
                name: "callVolume",
                level: 0.0
            }),
            None
        );
        assert_eq!(
            playback.event(StackEvent::Duck {
                level: 0.25,
                duration_ms: 60
            }),
            volume(0.125, 60)
        );
        assert_eq!(
            playback.event(StackEvent::Volume {
                name: "volume",
                level: 0.5
            }),
            volume(0.0625, 20)
        );
        assert_eq!(
            playback.event(StackEvent::Duck {
                level: f64::NAN,
                duration_ms: 20
            }),
            None
        );
        assert_eq!(
            playback.event(StackEvent::Duck {
                level: 1.,
                duration_ms: u32::MAX
            }),
            volume(0.25, 2000)
        );
        assert_eq!(
            playback.event(StackEvent::HostUiRequested),
            Some(StackCmd::Stop)
        );
    }

    #[test]
    fn private_controls_accept_only_known_commands_and_panel_coordinates() {
        let Some(StackCmd::Touches(contacts)) = command(b"touch 799 479 1 0 0 0") else {
            panic!("expected two contacts");
        };
        assert_eq!(contacts.len(), 2);
        assert_eq!(
            (contacts[0].x * 800.0, contacts[0].y * 480.0),
            (799.0, 479.0)
        );
        assert!(contacts[0].down);
        assert!(!contacts[1].down);
        assert_eq!(
            command(b"key next"),
            Some(StackCmd::Media(media_button::NEXT))
        );
        assert_eq!(command(b"stop"), Some(StackCmd::Stop));
        for invalid in [
            "touch 800 0 1",
            "touch 0 480 0",
            "touch -1 0 1",
            "touch 0 0 2",
            "touch 0 0 0 1",
            "key volume",
            "stop now",
        ] {
            assert!(command(invalid.as_bytes()).is_none());
        }
    }
}
