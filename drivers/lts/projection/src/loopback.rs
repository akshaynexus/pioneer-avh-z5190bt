// SPDX-License-Identifier: GPL-3.0-or-later

// Guest peers for TCP, emulated Wi-Fi and the dummy USB controller.
// Session credentials exist only in memory or the guest's private tmpfs.
#[path = "usb_check.rs"]
mod usb;
use crate::{Output, Result, Target, android, frame, tls};
use livi_aa_proto::{
    self as proto,
    consts::{ch, ctrl_msg as control, frame_flags as flags, input_msg, media_msg as media},
};
use prost::Message;
use rustls::{
    ClientConfig, RootCertStore, ServerConfig, ServerConnection, pki_types::PrivatePkcs8KeyDer,
    server::WebPkiClientVerifier,
};
use std::{
    io::{self, Read, Write},
    path::Path,
    sync::Arc,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream, UnixDatagram},
};
pub use usb::exercise as usb_phone;

fn identities() -> Result<(ServerConnection, ServerConnection)> {
    let head = rcgen::generate_simple_self_signed(vec!["headunit.invalid".into()])?;
    let phone = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()])?;
    let mut trusted = RootCertStore::empty();
    trusted.add(phone.cert.der().clone())?;
    let mut allowed = RootCertStore::empty();
    allowed.add(head.cert.der().clone())?;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let cfg = ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()?
        .with_root_certificates(trusted)
        .with_client_auth_cert(
            vec![head.cert.der().clone()],
            PrivatePkcs8KeyDer::from(head.signing_key.serialize_der()).into(),
        )?;
    tls::CLIENT
        .set(Arc::new(cfg))
        .map_err(|_| "duplicate lab identity")?;
    let build = |key: rcgen::CertifiedKey<rcgen::KeyPair>| -> Result<ServerConnection> {
        let auth = WebPkiClientVerifier::builder_with_provider(
            Arc::new(allowed.clone()),
            provider.clone(),
        )
        .build()?;
        let cfg = ServerConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(&[&rustls::version::TLS12])?
            .with_client_cert_verifier(auth)
            .with_single_cert(
                vec![key.cert.der().clone()],
                PrivatePkcs8KeyDer::from(key.signing_key.serialize_der()).into(),
            )?;
        Ok(ServerConnection::new(Arc::new(cfg))?)
    };
    Ok((
        build(phone)?,
        build(rcgen::generate_simple_self_signed(vec![
            "127.0.0.1".into(),
        ])?)?,
    ))
}

#[derive(Clone, Copy, PartialEq)]
enum Exit {
    Unplug,
    Home,
    MaterialHome,
}

struct Peer<T> {
    wire: T,
    parser: frame::FrameParser,
    crypto: ServerConnection,
}
impl Peer<TcpStream> {
    async fn open(crypto: ServerConnection) -> Result<(Self, TcpStream)> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let phone = TcpStream::connect(listener.local_addr()?).await?;
        let (hu, _) = listener.accept().await?;
        phone.set_nodelay(true)?;
        hu.set_nodelay(true)?;
        Ok((
            Self {
                wire: phone,
                parser: frame::FrameParser::default(),
                crypto,
            },
            hu,
        ))
    }
}

impl<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin> Peer<T> {
    async fn frame(&mut self) -> Result<frame::RawFrame> {
        let mut chunk = [0; 4096];
        loop {
            if let Some(f) = self.parser.next_frame() {
                return Ok(f);
            }
            let n = self.wire.read(&mut chunk).await?;
            if n == 0 {
                return Err("closed by head unit".into());
            }
            self.parser.push(&chunk[..n]);
        }
    }

    fn inject(&mut self, mut data: &[u8]) -> Result<()> {
        while !data.is_empty() {
            if self.crypto.read_tls(&mut data)? == 0 {
                return Err("TLS stalled".into());
            }
            self.crypto.process_new_packets()?;
        }
        Ok(())
    }

    fn take(&mut self) -> Result<Vec<u8>> {
        let mut buf = Vec::new();
        while self.crypto.wants_write() {
            self.crypto.write_tls(&mut buf)?;
        }
        Ok(buf)
    }

    async fn handshake(&mut self) -> Result<()> {
        let req = self.frame().await?;
        if req.ch != ch::CONTROL || req.message().map(|m| m.0) != Some(control::VERSION_REQUEST) {
            return Err("missing Android Auto version request".into());
        }
        // Version 4.1 requests explicit audio AND video ACKs.
        let response = frame::encode(
            ch::CONTROL,
            flags::PLAINTEXT,
            control::VERSION_RESPONSE,
            &[0, 4, 0, 1, 0, 0],
        );
        self.wire.write_all(&response).await?;
        loop {
            let f = self.frame().await?;
            let (id, body) = f.message().ok_or("empty handshake")?;
            if f.ch != ch::CONTROL || f.flags != flags::PLAINTEXT {
                return Err("unexpected setup frame".into());
            }
            if id == control::AUTH_COMPLETE && !self.crypto.is_handshaking() {
                if proto::AuthCompleteNotification::decode(body)?.status != 0
                    || self.crypto.peer_certificates().is_none()
                {
                    return Err("failed mutual TLS".into());
                }
                return Ok(());
            }
            if id != control::ENCAPSULATED_SSL {
                return Err("missing TLS handshake".into());
            }
            self.inject(body)?;
            let reply = self.take()?;
            if !reply.is_empty() {
                self.wire
                    .write_all(&frame::encode(0, flags::PLAINTEXT, id, &reply))
                    .await?;
            }
        }
    }

    async fn send(&mut self, ch: u8, id: u16, body: &[u8]) -> Result<()> {
        let mut buf = id.to_be_bytes().to_vec();
        buf.extend_from_slice(body);
        self.crypto.writer().write_all(&buf)?;
        let flag = if id == control::CHANNEL_OPEN_REQUEST {
            flags::ENC_CONTROL
        } else {
            flags::ENC_SIGNAL
        };
        let packet = frame::encode_records(ch, flag, &self.take()?);
        self.wire.write_all(&packet).await?;
        Ok(())
    }

    async fn recv<M: Message + Default>(&mut self, channel: u8, id: u16) -> Result<M> {
        for _ in 0..24 {
            let packet = self.frame().await?;
            if packet.flags & flags::ENCRYPTED == 0 {
                return Err("plaintext data after authentication".into());
            }
            self.inject(&packet.payload)?;
            let mut msg = Vec::new();
            match self.crypto.reader().read_to_end(&mut msg) {
                Err(e) if e.kind() != io::ErrorKind::WouldBlock => return Err(e.into()),
                _ => {}
            }
            let (got, payload) = frame::split_message(&msg).ok_or("missing message")?;
            if (packet.ch, got) == (channel, id) {
                return Ok(M::decode(payload)?);
            }
        }
        Err(format!("missing response on {channel} for {id:#x}").into())
    }

    async fn channel(&mut self, id: u8) -> Result<()> {
        let request = proto::ChannelOpenRequest {
            priority: 0,
            service_id: i32::from(id),
        };
        self.send(id, control::CHANNEL_OPEN_REQUEST, &request.encode_to_vec())
            .await?;
        let opened: proto::ChannelOpenResponse =
            self.recv(id, control::CHANNEL_OPEN_RESPONSE).await?;
        if opened.status != 0 {
            return Err("session refused the channel".into());
        }
        Ok(())
    }

    async fn play(&mut self, channel: u8, codec: proto::MediaCodecType, data: &[u8]) -> Result<()> {
        self.channel(channel).await?;
        self.send(
            channel,
            media::SETUP,
            &proto::MediaSetupRequest {
                codec_type: codec as i32,
            }
            .encode_to_vec(),
        )
        .await?;
        let cfg: proto::MediaConfigResponse = self.recv(channel, media::CONFIG).await?;
        if cfg.status != proto::MediaConfigStatus::Ready as i32 {
            return Err("stream not ready".into());
        }
        let start = proto::MediaStartNotification {
            session_id: i32::from(channel) + 40,
            ..Default::default()
        };
        self.send(channel, media::START, &start.encode_to_vec())
            .await?;
        let mut timed = 1_000_000_u64.to_be_bytes().to_vec();
        timed.extend_from_slice(data);
        self.send(channel, media::DATA, &timed).await?;
        let ack: proto::MediaAckNotification = self.recv(channel, media::ACK).await?;
        if ack.session_id != start.session_id || ack.acked_frame_count != Some(1) {
            return Err("incorrect media acknowledgement".into());
        }
        Ok(())
    }

    async fn exercise(&mut self, state: &Path, video: &[u8], pcm: &[u8], exit: Exit) -> Result<()> {
        let wait_display = exit == Exit::MaterialHome;
        self.handshake().await?;
        self.send(ch::CONTROL, control::SERVICE_DISCOVERY_REQUEST, &[])
            .await?;
        let services: proto::ServiceDiscoveryResponse = self
            .recv(ch::CONTROL, control::SERVICE_DISCOVERY_RESPONSE)
            .await?;
        for channel in [ch::VIDEO, ch::MEDIA_AUDIO, ch::INPUT] {
            if !services.services.iter().any(|s| s.id == i32::from(channel)) {
                return Err("incomplete Android Auto service list".into());
            }
        }
        println!("Android Auto mutual TLS and service discovery passed");
        self.play(ch::VIDEO, proto::MediaCodecType::VideoH264Bp, video)
            .await?;
        self.play(ch::MEDIA_AUDIO, proto::MediaCodecType::AudioPcm, pcm)
            .await?;
        println!("Android Auto acknowledged H.264 and 48 kHz stereo");
        self.channel(ch::INPUT).await?;
        // A network phone may only consume input. In that test the guest
        // drives the same evdev devices that the Material panel reads.
        let controls = if wait_display {
            std::fs::write(state.join("input-ready"), [])?;
            None
        } else {
            let controls = UnixDatagram::unbound()?;
            controls.connect(state.join("aa-control.sock"))?;
            Some(controls)
        };
        for (command, action) in [("touch 384 200 1", 0), ("touch 384 200 0", 1)] {
            if let Some(ref controls) = controls {
                controls.send(command.as_bytes()).await?;
            }
            let report: proto::InputReportNotification =
                self.recv(ch::INPUT, input_msg::INPUT_REPORT).await?;
            let touch = report.touchscreen_event.ok_or("no touch report")?;
            if touch.action != Some(action)
                || touch.pointers.len() != 1
                || touch.pointers[0].x != 384
                || touch.pointers[0].y != 200
            {
                return Err(format!("incorrect touch response {touch:?}").into());
            }
        }
        if let Some(ref controls) = controls {
            controls.send(b"key next").await?;
        }
        for pressed in [true, false] {
            let r: proto::InputReportNotification =
                self.recv(ch::INPUT, input_msg::INPUT_REPORT).await?;
            let keys = r.key_event_batch.ok_or("missing key report")?;
            if keys.key_events.len() != 1
                || keys.key_events[0].keycode != 87
                || keys.key_events[0].down != pressed
            {
                return Err(format!("incorrect key report {keys:?}").into());
            }
        }
        println!("Android Auto touch coordinates and next-track down/up verified");
        if wait_display {
            // The station holds its Wi-Fi connection until the parent sees
            // the receiver publish a real frame, not merely a TCP session.
            while !state.join("presented").try_exists()? {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        }
        // Exercise an explicit phone Home action over the negotiated
        // channel. Keep abrupt unplug coverage for the USB-only test.
        if exit != Exit::Unplug {
            for mode in [
                proto::VideoFocusMode::NativeTransient,
                proto::VideoFocusMode::Native,
            ] {
                let request = proto::VideoFocusRequest {
                    mode: Some(mode as i32),
                    reason: None,
                };
                self.send(
                    ch::VIDEO,
                    media::VIDEO_FOCUS_REQUEST,
                    &request.encode_to_vec(),
                )
                .await?;
                let _: proto::VideoFocusNotification = self
                    .recv(ch::VIDEO, media::VIDEO_FOCUS_NOTIFICATION)
                    .await?;
            }
            let bye: proto::ByeByeRequest = self.recv(ch::CONTROL, control::BYEBYE_REQUEST).await?;
            if bye.reason != 1 {
                return Err("unexpected Android Auto exit reason".into());
            }
            self.send(ch::CONTROL, control::BYEBYE_RESPONSE, &[])
                .await?;
            println!("AVH-AA-PHONE-HOME-PASS");
        }
        self.wire.shutdown().await?;
        Ok(())
    }
}

/// Ephemeral credentials for the two network namespaces in the disposable
/// wireless guest. They are never part of either binary or any image.
pub fn generate(state: &Path) -> Result<()> {
    use pem_rfc7468::{LineEnding, encode_string};
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let receiver = state.join("receiver");
    std::fs::DirBuilder::new().mode(0o700).create(&receiver)?;
    let store = |file: &Path, data: &[u8]| -> io::Result<()> {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(file)?
            .write_all(data)
    };
    let head = rcgen::generate_simple_self_signed(vec!["headunit.invalid".into()])?;
    let phone = rcgen::generate_simple_self_signed(
        (2..=15)
            .map(|n| format!("192.168.50.{n}"))
            .collect::<Vec<_>>(),
    )?;
    let cert = |der: &[u8]| {
        encode_string("CERTIFICATE", LineEnding::LF, der)
            .map_err(|_| io::Error::other("cannot encode test certificate"))
    };
    let key = encode_string(
        "PRIVATE KEY",
        LineEnding::LF,
        &head.signing_key.serialize_der(),
    )
    .map_err(|_| io::Error::other("cannot encode test key"))?;
    store(
        &receiver.join("phone-ca.pem"),
        cert(phone.cert.der())?.as_bytes(),
    )?;
    store(
        &receiver.join("receiver.pem"),
        cert(head.cert.der())?.as_bytes(),
    )?;
    store(&receiver.join("receiver.key"), key.as_bytes())?;
    store(&state.join("lab-phone.der"), phone.cert.der())?;
    store(
        &state.join("lab-phone.key"),
        &phone.signing_key.serialize_der(),
    )?;
    store(&state.join("lab-receiver.der"), head.cert.der())?;
    Ok(())
}

fn server(state: &Path) -> Result<ServerConnection> {
    let load = |name: &str| crate::private_file(&state.join(name));
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut anchors = RootCertStore::empty();
    anchors.add(load("lab-receiver.der")?.into())?;
    let server = ServerConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS12])?
        .with_client_cert_verifier(
            WebPkiClientVerifier::builder_with_provider(Arc::new(anchors), provider).build()?,
        )
        .with_single_cert(
            vec![load("lab-phone.der")?.into()],
            PrivatePkcs8KeyDer::from(load("lab-phone.key")?).into(),
        )?;
    Ok(ServerConnection::new(Arc::new(server))?)
}

pub async fn wireless_phone(state: &Path, tcp: TcpStream) -> Result<()> {
    let mut phone = Peer {
        wire: tcp,
        parser: frame::FrameParser::default(),
        crypto: server(state)?,
    };
    let video = std::fs::read(state.join("main.h264"))?;
    let pcm = std::fs::read(state.join("stereo.raw"))?;
    phone
        .exercise(&state.join("receiver"), &video, &pcm, Exit::MaterialHome)
        .await
}

pub async fn check(state: &Path, target: Target) -> Result<()> {
    let video = std::fs::read(state.join("main.h264"))?;
    let pcm = std::fs::read(state.join("stereo.raw"))?;
    let (valid, invalid) = identities()?;
    let (mut unknown, hu) = Peer::open(invalid).await?;
    let output = Output::new("android-auto", target);
    let (receiver, phone) =
        tokio::join!(android::run(hu, state, output.clone()), unknown.handshake());
    if receiver.is_ok() || phone.is_ok() || output.finish()? != [0, 0] {
        return Err("unexpected session with untrusted phone".into());
    }
    println!("AVH-AA-REJECT-PASS");
    let (mut phone, hu) = Peer::open(valid).await?;
    tokio::try_join!(
        android::run(hu, state, output.clone()),
        phone.exercise(state, &video, &pcm, Exit::Home)
    )?;
    if output.finish()? != [video.len(), pcm.len()] {
        return Err("incomplete Android Auto media".into());
    }
    verify_panel(state, target)?;
    println!("AVH-AA-SESSION-PASS");
    let cp = Output::new("carplay", target);
    crate::cp::check(state, cp.clone()).await?;
    if cp.finish()? != [0, 0] {
        return Err("unauthorized CarPlay started media".into());
    }
    println!("AVH-CP-DISCOVERY-PASS");
    // A stale last frame from Android Auto must never pass the CarPlay check.
    if matches!(target, Target::Panel) {
        std::fs::OpenOptions::new()
            .write(true)
            .open("/dev/fb0")?
            .write_all(&vec![0; 840 * 480 * 2])?;
    }
    crate::cp::check_media(cp.clone(), &video, &pcm).await?;
    if cp.finish()? != [video.len(), pcm.len()] {
        return Err("incomplete CarPlay media".into());
    }
    verify_panel(state, target)?;
    println!("AVH-CP-MEDIA-PASS");
    Ok(())
}

fn verify_panel(state: &Path, target: Target) -> Result<()> {
    if matches!(target, Target::Panel) {
        let mut pixels = vec![0; 840 * 480 * 2];
        std::fs::File::open("/dev/fb0")?.read_exact(&mut pixels)?;
        let reference = std::fs::read(state.join("main.rgb565"))?;
        if reference.len() != pixels.len() {
            return Err("wrong panel reference size".into());
        }
        if let Some(i) = pixels.iter().zip(&reference).position(|(a, b)| a != b) {
            return Err(format!(
                "projected pixel differs from host decode at {},{}",
                i / 2 % 840,
                i / (840 * 2)
            )
            .into());
        }
    }
    Ok(())
}
