// SPDX-License-Identifier: GPL-3.0-or-later
//! Real RTSP and binary plist round trips, restricted to private loopback.
use super::*;
use livi_cp::bplist::{Value, decode};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::time::timeout;

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

async fn pair() -> Result<(TcpStream, TcpStream)> {
    let listen = TcpListener::bind(("127.0.0.1", 0)).await?;
    let (client, (server, _)) =
        tokio::try_join!(TcpStream::connect(listen.local_addr()?), listen.accept())?;
    Ok((client, server))
}

async fn request(
    client: &mut BufReader<TcpStream>,
    action: &str,
    cseq: u8,
    body: &[u8],
    status: u16,
) -> Result<Vec<u8>> {
    let header = format!(
        "{action} RTSP/1.0\r\nCSeq: {cseq}\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    client.get_mut().write_all(header.as_bytes()).await?;
    client.get_mut().write_all(body).await?;
    let mut line = String::new();
    client.read_line(&mut line).await?;
    if !line.starts_with(&format!("RTSP/1.0 {status} ")) {
        return Err(format!("unexpected response to {action}: {line}").into());
    }
    let mut length = None;
    let mut seq = None;
    loop {
        line.clear();
        if client.read_line(&mut line).await? == 0 {
            return Err("truncated RTSP response".into());
        }
        if line == "\r\n" {
            break;
        }
        if let Some(value) = line.strip_prefix("Content-Length: ") {
            length = Some(value.trim().parse::<usize>()?);
        }
        if let Some(value) = line.strip_prefix("CSeq: ") {
            seq = Some(value.trim().parse::<u8>()?);
        }
    }
    if seq != Some(cseq) {
        return Err("RTSP sequence mismatch".into());
    }
    let size = length
        .filter(|n| *n <= 65536)
        .ok_or("unexpected RTSP response size")?;
    let mut reply = vec![0; size];
    client.read_exact(&mut reply).await?;
    Ok(reply)
}

const LOCAL_RADIO: &str = "02:00:02:03:04:05";

async fn probe(client: TcpStream, dir: &Path) -> Result<()> {
    let mut client = BufReader::new(client);
    request(&mut client, "OPTIONS *", 1, &[], 200).await?;
    let body = request(&mut client, "GET /info", 2, &[], 200).await?;
    let info = decode(&body)?;
    let Some([display]) = info.get("displays").and_then(Value::as_array) else {
        return Err("expected one CarPlay display".into());
    };
    let Some([music]) = info.get("audioFormats").and_then(Value::as_array) else {
        return Err("expected one CarPlay music format".into());
    };
    let Some([radio]) = info.get("bluetoothIDs").and_then(Value::as_array) else {
        return Err("expected one local Bluetooth adapter".into());
    };
    if radio.as_str() != Some(LOCAL_RADIO)
        || info.get("deviceID").and_then(Value::as_str) == Some(LOCAL_RADIO)
        || info.get("hevcInfo").is_some()
        || display.get("widthPixels").and_then(Value::as_int) != Some(u64::from(WIDTH))
        || display.get("heightPixels").and_then(Value::as_int) != Some(u64::from(HEIGHT))
        || music.get("type").and_then(Value::as_int) != Some(100)
        || music.get("audioType").and_then(Value::as_str) != Some("media")
        || music.get("audioOutputFormats").and_then(Value::as_int) != Some(0x8000)
        || music.get("audioInputFormats").is_some()
    {
        return Err("incompatible CarPlay discovery response".into());
    }
    // LIVI's own auth-setup request format, with a fresh ephemeral public
    // value. The test owns no certificate, signing service or pairing.
    let ephemeral = livi_crypto::X25519::generate();
    let auth = [&[1u8][..], &ephemeral.public].concat();
    if !request(&mut client, "POST /auth-setup", 3, &auth, 500)
        .await?
        .is_empty()
    {
        return Err("unexpected authorization payload without MFi".into());
    }
    request(&mut client, "SETUP /stream", 4, &[], 470).await?;
    request(&mut client, "RECORD /stream", 5, &[], 470).await?;
    let path = dir.join("cp-control.sock");
    if fs::metadata(&path)?.permissions().mode() & 0o777 != 0o600 {
        return Err("CarPlay control socket permissions".into());
    }
    let input = UnixDatagram::unbound()?;
    for cmd in [
        "touch 799 479 1",
        "touch 799 479 0",
        "key next",
        "keyframe",
        "stop",
    ] {
        input.send_to(cmd.as_bytes(), &path).await?;
    }
    if client.read(&mut [0]).await? != 0 {
        return Err("stop did not close the RTSP socket".into());
    }
    Ok(())
}

pub async fn check(state: &Path, media: Arc<Output>) -> Result<()> {
    private_dir(state)?;
    let path = state.join(format!("cp-test-{}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&path)?;
    let dir = Scratch(path);
    let (_peer, inherited) = pair().await?;
    if run(inherited, &dir.0, media.clone()).await.is_ok() || dir.0.join("identity.json").exists() {
        return Err("CarPlay accepted an unprovisioned helper".into());
    }
    let (client, server) = pair().await?;
    let missing = HelperSock::new(dir.0.join("mfi.sock"));
    timeout(Duration::from_secs(10), async {
        tokio::try_join!(
            serve(server, &dir.0, media, missing, radio(LOCAL_RADIO)?),
            probe(client, &dir.0)
        )
    })
    .await??;
    if dir.0.join("pairings.json").exists() || dir.0.join("cp-control.sock").exists() {
        return Err("CarPlay test left a pairing or control socket".into());
    }
    println!(
        "CarPlay RTSP OPTIONS + /info, 800x480 H.264, stereo PCM and missing-MFi refusal verified"
    );
    Ok(())
}

// This is a separate wire-format test. It never establishes an RTSP session
// or provisions a helper. The throwaway media secrets exist only in RAM.
pub async fn check_media(output: Arc<Output>, annex_b: &[u8], s16le: &[u8]) -> Result<()> {
    use livi_cp::media::{AudioCodec, AudioRequest, Media};
    use livi_crypto::{TAG_LEN, chacha_seal, nonce64, random_bytes};
    use tokio::net::UdpSocket;

    if annex_b.len() > 1 << 20
        || !annex_b.starts_with(&[0, 0, 0, 1])
        || s16le.is_empty()
        || !s16le.len().is_multiple_of(4)
        || s16le.len() > 65468
    {
        return Err("invalid CarPlay media fixture".into());
    }
    let (peer, socket) = pair().await?;
    let host = peer.local_addr()?.ip();
    let adapter = media::Backend::new(&socket, output.clone())?;
    let transfer = async {
        let screen_key = random_bytes();
        let (port, id) = adapter.open_screen(false, screen_key).await;
        if port == 0 {
            return Err("CarPlay screen port unavailable".into());
        }
        adapter.set_screen_active(id, true);
        let mut sender = TcpStream::connect((host, port)).await?;
        let mut header = [0u8; 128];
        header[..4].copy_from_slice(&((annex_b.len() + TAG_LEN) as u32).to_le_bytes());
        let frame = chacha_seal(&screen_key, &nonce64(0), annex_b, &header);
        sender.write_all(&header).await?;
        for chunk in frame.chunks(4096) {
            sender.write_all(chunk).await?;
        }
        sender.shutdown().await?;
        // EOF on the return direction follows the receiver's final push.
        if sender.read(&mut [0]).await? != 0 {
            return Err("unexpected screen response".into());
        }
        adapter.close_screen(id);

        let audio_key = random_bytes();
        let mut ready = adapter.audio_started();
        let music = adapter
            .open_audio(
                audio_key,
                AudioRequest {
                    codec: AudioCodec::Pcm,
                    payload_type: 100,
                    clock_rate: 48000,
                    channels: 2,
                    latency_ms: 0,
                    realtime: true,
                    device: "hw:0,0".into(),
                    resend_port: 0,
                },
            )
            .await;
        if music.data_port == 0 || music.control_port == 0 {
            return Err("CarPlay music ports unavailable".into());
        }
        adapter.set_audio_active(music.id, true);
        let sender = UdpSocket::bind((host, 0)).await?;
        let mut samples = s16le.to_vec();
        for word in samples.as_chunks_mut::<2>().0 {
            word.swap(0, 1);
        }
        let mut packet = vec![0x80, 100, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1];
        let payload = chacha_seal(&audio_key, &nonce64(0), &samples, &packet[4..]);
        packet.extend_from_slice(&payload);
        packet.extend_from_slice(&0u64.to_le_bytes());
        if sender.send_to(&packet, (host, music.data_port)).await? != packet.len()
            || ready.recv().await? != (music.id, 1)
        {
            return Err("unexpected CarPlay music result".into());
        }
        adapter.close_audio(music.id);
        println!("CarPlay media loopback passed through LIVI screen and stereo PCM receivers");
        Ok(())
    };
    tokio::select! {
        result = timeout(Duration::from_secs(10), transfer) => result?,
        err = output.failed() => Err(err.into()),
    }
}

// Drive the same Material, decoder, ALSA and input paths as a live receiver.
// Only ephemeral lab media ever enter this function. No identity, external
// connection, pairing or RTSP session is created.
pub async fn check_material(state: &Path) -> Result<()> {
    use livi_cp::hid::{Contact, media_report, touch_report};

    if std::env::var_os("AVH_MATERIAL_VIDEO").is_none()
        || !fs::read_to_string("/proc/cmdline")?
            .split_ascii_whitespace()
            .any(|token| token == "avh_lts_projection=1")
    {
        return Err("expected isolated Material guest".into());
    }
    let dir = state.parent().ok_or("missing media directory")?;
    let video = fs::read(dir.join("main.h264"))?;
    let audio = fs::read(dir.join("stereo.raw"))?;
    let (_sockets, control) = control_socket(state)?;
    let output = Output::new("carplay", crate::Target::Panel);
    check_media(output.clone(), &video, &audio).await?;
    let mut event = [0u8; 128];
    for down in [true, false] {
        let n = control.recv(&mut event).await?;
        let Some(StackCmd::Touches(contacts)) = command(&event[..n]) else {
            return Err("missing CarPlay touch command".into());
        };
        let [point] = contacts.as_slice() else {
            return Err("unexpected number of CarPlay contacts".into());
        };
        let report = touch_report(&[Contact {
            x: point.x * f64::from(WIDTH),
            y: point.y * f64::from(HEIGHT),
            down: point.down,
        }]);
        if report[..6] != [0, u8::from(down), 0x80, 1, 200, 0] {
            return Err("incorrect CarPlay HID touch report".into());
        }
    }
    let n = control.recv(&mut event).await?;
    let Some(StackCmd::Media(key)) = command(&event[..n]) else {
        return Err("missing CarPlay media key".into());
    };
    if media_report(key) != [media_button::NEXT] {
        return Err("wrong CarPlay media key".into());
    }
    if output.finish()? != [video.len(), audio.len()] {
        return Err("incomplete Material CarPlay media".into());
    }
    Ok(())
}
