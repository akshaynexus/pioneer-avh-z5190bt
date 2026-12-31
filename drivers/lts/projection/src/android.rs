// SPDX-License-Identifier: GPL-3.0-or-later

use crate::{Output, Result, level::Level, private_file, session, tls};
use livi_aa_stack::{
    commands::{Command, InputCommand, TouchAction},
    config::AaConfig,
    discovery::VideoCodec,
    driver::{self, SessionCmd},
    link,
    manager::AaEvent,
    media::{AaMedia, AudioKind, AudioOutput},
};
use livi_output_proto::feed;
use rustls::{
    ClientConfig, RootCertStore,
    pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
};
use std::{
    io,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::{
    io::AsyncReadExt,
    net::{TcpStream, UnixDatagram, UnixListener},
    sync::{Notify, broadcast, mpsc, watch},
};

pub fn configure(state: &Path) -> Result<()> {
    let load = |name: &str| private_file(&state.join(name));
    let mut roots = RootCertStore::empty();
    for cert in CertificateDer::pem_slice_iter(&load("phone-ca.pem")?) {
        roots.add(cert?)?;
    }
    if roots.is_empty() {
        return Err("empty phone trust store".into());
    }
    let certs = CertificateDer::pem_slice_iter(&load("receiver.pem")?)
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let key = PrivateKeyDer::from_pem_slice(&load("receiver.key")?)?;
    let cfg = ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()?
    .with_root_certificates(roots)
    .with_client_auth_cert(certs, key)?;
    tls::CLIENT
        .set(Arc::new(cfg))
        .map_err(|_| "identity already installed")?;
    Ok(())
}

const VIDEO: u32 = 1;
const MUSIC: u32 = 2;
const SPEECH: u32 = 3;
const ALERT: u32 = 4;

struct Media {
    output: Arc<Output>,
    path: String,
    enabled: AtomicBool,
    opened: broadcast::Sender<AudioOutput>,
    levels: Mutex<[Level; 2]>,
}

impl AaMedia for Media {
    async fn feed_path(&self) -> String {
        self.path.clone()
    }
    fn video_feed(&self, _: u64, _: bool) -> u32 {
        VIDEO
    }
    fn prime_video(&self, _: u64, cluster: bool, codec: VideoCodec) {
        if cluster || codec != VideoCodec::H264 {
            self.output
                .fail("unsupported Android Auto video configuration");
        }
    }
    fn video_started(&self, _: u64, _: bool, width: u32, height: u32) {
        println!("Android Auto video {width}x{height}");
    }
    fn audio_feed(&self, _: u64, stream: u32) -> u32 {
        stream
    }
    fn set_active(&self, _: u64, active: bool) {
        self.enabled.store(active, Ordering::Release);
    }
    fn release(&self, _: u64) {}
    fn audio_outputs(&self) -> Vec<AudioOutput> {
        [
            (MUSIC, "media", AudioKind::Media),
            (SPEECH, "speech", AudioKind::Alert),
            (ALERT, "system", AudioKind::Alert),
        ]
        .into_iter()
        .map(|(stream, tag, kind)| AudioOutput {
            kind,
            stream,
            tag: Some(tag.to_string()),
        })
        .collect()
    }
    fn audio_output_opened(&self) -> broadcast::Receiver<AudioOutput> {
        self.opened.subscribe()
    }
    fn prime_audio(&self, _: AudioKind, hz: u32, channels: u32, tag: &str) {
        if !matches!(
            (tag, hz, channels),
            ("media", 48000, 2) | ("speech" | "system", 16000, 1)
        ) {
            self.output
                .fail("unsupported Android Auto audio configuration");
        }
    }
    fn set_host_volume(&self, kind: AudioKind, level: f64, ramp_ms: u32) {
        let mut v = self.levels.lock().unwrap();
        let gain = &mut v[usize::from(kind != AudioKind::Media)];
        gain.set(level, ramp_ms);
    }
    fn open_mic_tap(&self, _: &str, _: u32, _: u32, _: &str) -> Option<u32> {
        None
    }
    fn close_mic_tap(&self, _: u32) {}
}

impl Media {
    fn push(&self, r: feed::Record) -> io::Result<()> {
        match (r.kind, r.id) {
            (feed::KIND_VIDEO_START, VIDEO) if r.payload == [0] => Ok(()),
            (feed::KIND_VIDEO, VIDEO) => {
                if self.enabled.load(Ordering::Acquire) {
                    self.output.video(&r.payload)
                } else {
                    Ok(())
                }
            }
            (feed::KIND_AUDIO, MUSIC | ALERT | SPEECH) => {
                let mono = r.id != MUSIC;
                let size = if mono { 2 } else { 4 };
                if !r.payload.len().is_multiple_of(size) || r.payload.len() > 65536 {
                    return Err(io::Error::other("invalid Android Auto audio packet"));
                }
                let mut levels = self.levels.lock().unwrap();
                let gain = &mut levels[usize::from(mono)];
                if !mono && gain.unity() {
                    return self.output.audio(&r.payload);
                }
                // Guidance and system alerts arrive as 16 kHz mono. Every
                // packet reaching the shared sink is 48 kHz stereo S16_LE.
                let mut pcm = Vec::with_capacity(12288);
                for f in r.payload.chunks_exact(size) {
                    let sample = |i| i16::from_le_bytes([f[i], f[i + 1]]) as f32;
                    for _ in 0..if mono { 3 } else { 1 } {
                        let g = gain.gain();
                        for offset in [0, size - 2] {
                            pcm.extend_from_slice(&((sample(offset) * g) as i16).to_le_bytes());
                        }
                        if pcm.len() == 12288 {
                            self.output.audio(&pcm)?;
                            pcm.clear();
                        }
                    }
                }
                self.output.audio(&pcm)
            }
            _ => Err(io::Error::other("unexpected Android Auto stream")),
        }
    }
}

async fn forward(listener: UnixListener, media: Arc<Media>) -> Result<()> {
    let (mut conn, _) = listener.accept().await?;
    let mut decoder = feed::Framer::new();
    let mut data = vec![0u8; 32768];
    loop {
        let len = conn.read(&mut data).await?;
        if len == 0 {
            return Ok(());
        }
        decoder.push(&data[..len]);
        while let Some(r) = decoder.next_record() {
            media.push(r.map_err(|_| "oversized media record")?)?;
        }
    }
}

fn command(packet: &[u8], touching: &mut bool) -> Option<SessionCmd> {
    let s = std::str::from_utf8(packet).ok()?;
    let words = s.split_ascii_whitespace().collect::<Vec<_>>();
    let cmd = match words.as_slice() {
        ["touch", x, y, down @ ("1" | "0")] => {
            let (x, y) = (x.parse::<u16>().ok()?, y.parse::<u16>().ok()?);
            if x >= 800 || y >= 480 {
                return None;
            }
            let action = match (*touching, *down) {
                (false, "1") => TouchAction::Down,
                (true, "1") => TouchAction::Move,
                (true, "0") => TouchAction::Up,
                _ => return None,
            };
            *touching = *down == "1";
            SessionCmd::Touch {
                action,
                x: x as f64 / 800.,
                y: y as f64 / 480.,
            }
        }
        ["key", "home"] => SessionCmd::Command(Command::Home),
        ["key", "back"] => SessionCmd::Command(Command::Back),
        ["key", key] => SessionCmd::Input(match *key {
            "play" => InputCommand::Play,
            "pause" => InputCommand::Pause,
            "toggle" => InputCommand::PlayPause,
            "prev" => InputCommand::Previous,
            "next" => InputCommand::Next,
            "vol+" => InputCommand::VolumeUp,
            "vol-" => InputCommand::VolumeDown,
            "mute" => InputCommand::Mute,
            _ => return None,
        }),
        ["keyframe"] => SessionCmd::Keyframe,
        ["stop"] => SessionCmd::Disconnect,
        _ => return None,
    };
    Some(cmd)
}

pub async fn run(socket: TcpStream, state: &Path, output: Arc<Output>) -> Result<()> {
    let ip = socket.peer_addr()?.ip();
    run_transport(socket, state, output, ip, ip.to_string()).await
}

pub async fn usb(state: &Path, output: Arc<Output>) -> Result<()> {
    let (stream, identity) = crate::usb::Accessory::open(state)?;
    run_transport(stream, state, output, identity, "usb-accessory".to_owned()).await
}

async fn run_transport<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + 'static>(
    socket: T,
    state: &Path,
    output: Arc<Output>,
    ip: std::net::IpAddr,
    label: String,
) -> Result<()> {
    let path = |name: &str| {
        state
            .join(name)
            .into_os_string()
            .into_string()
            .map_err(|_| "invalid socket path")
    };
    let node = path("aa-link.sock")?;
    let data = path("aa-feed.sock")?;
    let control = path("aa-control.sock")?;
    let sockets = crate::Sockets::new(&[&data, &node, &control])?;
    let video = UnixListener::bind(&data)?;
    let listener = UnixListener::bind(&node)?;
    let commands = UnixDatagram::bind(&control)?;
    sockets.protect()?;
    let media = Arc::new(Media {
        output,
        path: data,
        enabled: AtomicBool::new(true),
        opened: broadcast::channel(8).0,
        levels: Mutex::default(),
    });
    let remote = session::Peer { label, ip };
    let (link, reader) = link::connect(&node, &remote.label).await?;
    let cfg = AaConfig {
        hu_name: Some("AVH-Z5190BT".into()),
        display_width: 800,
        display_height: 480,
        video_width: Some(800),
        video_height: Some(480),
        video_dpi: Some(160),
        video_fps: Some(60),
        initial_night_mode: Some(true),
        ..AaConfig::default()
    };
    let (_config, rx) = watch::channel(cfg);
    let (tx, cmds) = mpsc::unbounded_channel();
    let (events, mut reports) = mpsc::unbounded_channel();
    let session = session::run(socket, remote, listener, node, Arc::new(Notify::new()));
    let driver = driver::run(1, link, reader, rx, media.clone(), false, cmds, events);
    let feed = forward(video, media);
    tokio::pin!(session, driver, feed);
    let mut seen = false;
    let mut returning = false;
    let mut touching = false;
    let mut buf = [0; 97];
    let mut eof = false;
    loop {
        tokio::select! {
            end=&mut session=>{
                if !end.running {return Err("Android Auto negotiation failed".into());}
                if end.closed_by_node {eprintln!("Android Auto session closed locally");}
                break;
            }
            ()=&mut driver=>break,
            result=&mut feed, if !eof => {result?; eof=true;}
            Some(event)=reports.recv()=>match event {
                AaEvent::Connected{..}=>{seen=true;println!("Android Auto media negotiated");}
                AaEvent::HostUiRequested{..} if seen && !returning => {
                    // Material and the peer cannot own the framebuffer at
                    // once. Drain this session, then release the panel lease.
                    returning=true;
                    tx.send(SessionCmd::Disconnect)?;
                }
                AaEvent::Disconnected{..}=>break,
                _=>{}
            },
            count=commands.recv(&mut buf), if !returning =>{
                let n=count?;
                if n<buf.len() && let Some(cmd)=command(&buf[..n], &mut touching) {
                    tx.send(cmd)?;
                }
            }
        }
    }
    if !seen {
        return Err("Android Auto closed before video setup".into());
    }
    Ok(())
}
