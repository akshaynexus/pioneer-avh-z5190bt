// SPDX-License-Identifier: GPL-3.0-or-later
//! Transport adapters for LIVI's screen and music parsers. Only the control
//! peer can feed the ephemeral media sockets. No desktop audio or video stack.
use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use livi_cp::media::{
    AudioCodec, AudioRequest, AudioStream, Media, MicRequest, VideoStatus, VideoTrackWish,
};
use tokio::io::AsyncReadExt;
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::broadcast;
use tokio::task::JoinHandle;

use crate::{Output, level::Level};

// prepare-cp.sh extracts these three modules from the pinned LIVI commit.
#[allow(dead_code)]
#[path = "cp_audio.rs"]
mod audio;
#[allow(dead_code)]
#[path = "cp_nal.rs"]
mod nal;
#[path = "cp_screen.rs"]
mod screen;

const START: &[u8] = &[0, 0, 0, 1];
const MAX_BODY: usize = 1 << 20; // Output bounds each Annex B access unit.

// Extract every AVC parameter set. The avcC length field applies to future
// access units, while the SPS and PPS records here always use 16-bit lengths.
fn avcc(config: &[u8]) -> Option<(usize, Vec<u8>)> {
    let ([1, _, _, _, flags, count], mut rest) = config.split_first_chunk::<6>()? else {
        return None;
    };
    let width = usize::from(flags & 3) + 1;
    if width == 3 {
        return None;
    }
    let mut params = Vec::new();
    for kind in [7, 8] {
        let n = if kind == 7 {
            count & 31
        } else {
            let (n, tail) = rest.split_first()?;
            rest = tail;
            *n
        };
        if n == 0 {
            return None;
        }
        for _ in 0..n {
            let (length, tail) = rest.split_first_chunk::<2>()?;
            let (nal, next) = tail.split_at_checked(u16::from_be_bytes(*length).into())?;
            if nal.first()? & 0x1f != kind {
                return None;
            }
            params.extend_from_slice(START);
            params.extend_from_slice(nal);
            rest = next;
        }
    }
    Some((width, params))
}

fn annex_b(mut bytes: &[u8], width: usize) -> Option<std::borrow::Cow<'_, [u8]>> {
    if bytes.is_empty() {
        return None;
    }
    if bytes.starts_with(START) || (width == 0 && bytes.starts_with(&[0, 0, 1])) {
        return Some(std::borrow::Cow::Borrowed(bytes));
    }
    let width = if width == 0 { 4 } else { width };
    let mut out = Vec::with_capacity(bytes.len());
    while !bytes.is_empty() {
        let (len, tail) = bytes.split_at_checked(width)?;
        let n = len.iter().fold(0usize, |n, b| (n << 8) | usize::from(*b));
        let (nal, next) = tail.split_at_checked(n)?;
        if nal.is_empty() || out.len() + START.len() + n > MAX_BODY {
            return None;
        }
        out.extend_from_slice(START);
        out.extend_from_slice(nal);
        bytes = next;
    }
    Some(std::borrow::Cow::Owned(out))
}

struct Picture {
    output: Arc<Output>,
    enabled: Arc<AtomicBool>,
    width: usize,
    config: Vec<u8>,
}

impl screen::ScreenSink for Picture {
    fn on_config(&mut self, codec: nal::CpCodec, atom: &[u8]) {
        if codec != nal::CpCodec::H264 {
            self.output.fail("unsupported CarPlay screen codec");
        } else if let Some((width, params)) = avcc(atom) {
            self.width = width;
            self.config = params;
        } else {
            self.output.fail("malformed CarPlay AVC configuration");
        }
    }

    fn on_frame(&mut self, nal: &[u8]) {
        if !self.enabled.load(Ordering::Acquire) {
            return;
        }
        let Some(data) = annex_b(nal, self.width) else {
            self.output.fail("malformed CarPlay H.264 access unit");
            return;
        };
        if !self.config.is_empty() {
            if let Err(e) = self.output.video(&self.config) {
                self.output
                    .fail(&format!("CarPlay screen configuration: {e}"));
                return;
            }
            self.config.clear();
        }
        if let Err(e) = self.output.video(&data) {
            self.output.fail(&format!("CarPlay H.264 output: {e}"));
        }
    }
}

fn decode_stereo(pcm: &mut Vec<u8>, payload: &[u8], level: &mut Level) {
    pcm.clear();
    pcm.reserve(payload.len());
    if level.unity() {
        for word in payload.as_chunks::<2>().0 {
            pcm.extend_from_slice(&[word[1], word[0]]);
        }
        return;
    }
    for [a, b, c, d] in payload.as_chunks::<4>().0 {
        let gain = level.gain();
        for word in [[*a, *b], [*c, *d]] {
            let value = (i16::from_be_bytes(word) as f32 * gain) as i16;
            pcm.extend_from_slice(&value.to_le_bytes());
        }
    }
}

struct Music {
    level: Arc<Mutex<Level>>,
    output: Arc<Output>,
    enabled: Arc<AtomicBool>,
    started: broadcast::Sender<(u32, u32)>,
    id: u32,
    first: Option<u32>,
    next: Option<u32>,
    pcm: Vec<u8>,
}

impl audio::AudioSink for Music {
    fn on_started(&mut self, sample: u32) {
        self.first = Some(sample);
    }

    fn on_rtp(&mut self, rtp: &[u8], sample: u32) {
        // LIVI has already verified and opened the RTP payload. The CarPlay
        // wire samples are S16BE. avh-phone-audio consumes interleaved S16LE.
        if !self.enabled.load(Ordering::Acquire)
            || self
                .next
                .is_some_and(|n| (sample.wrapping_sub(n) as i32) < 0)
        {
            return;
        }
        let payload = &rtp[audio::RTP_HEADER_LEN..];
        if payload.is_empty() || !payload.len().is_multiple_of(4) {
            self.output.fail("invalid CarPlay stereo frame length");
            return;
        }
        self.next = Some(sample.wrapping_add((payload.len() / 4) as u32));
        decode_stereo(&mut self.pcm, payload, &mut self.level.lock().unwrap());
        if let Err(e) = self.output.audio(&self.pcm) {
            self.output.fail(&format!("CarPlay PCM output: {e}"));
        } else if let Some(first) = self.first.take() {
            let _ = self.started.send((self.id, first));
        }
    }
}

fn same_peer(a: SocketAddr, b: SocketAddr) -> bool {
    match (a, b) {
        (SocketAddr::V6(a), SocketAddr::V6(b)) => a.ip() == b.ip() && a.scope_id() == b.scope_id(),
        _ => a.ip() == b.ip(),
    }
}

async fn screen_input(
    listener: TcpListener,
    peer: SocketAddr,
    mut stream: screen::ScreenStream,
) -> io::Result<()> {
    let mut header = [0u8; screen::HEADER_LEN];
    let mut chunk = vec![0; 65536];
    loop {
        let (mut input, from) = listener.accept().await?;
        if !same_peer(from, peer) {
            continue;
        }
        stream.reset();
        loop {
            match input.read_exact(&mut header).await {
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
                Err(e) => return Err(e),
            }
            let mut left = u32::from_le_bytes(header[..4].try_into().unwrap()) as usize;
            if left > MAX_BODY + livi_crypto::TAG_LEN
                || (header[4] == 0 && left < livi_crypto::TAG_LEN)
            {
                return Err(io::ErrorKind::InvalidData.into());
            }
            stream
                .push(&header)
                .map_err(|_| io::ErrorKind::InvalidData)?;
            while left > 0 {
                let n = left.min(chunk.len());
                input.read_exact(&mut chunk[..n]).await?;
                stream
                    .push(&chunk[..n])
                    .map_err(|_| io::ErrorKind::InvalidData)?;
                left -= n;
            }
        }
    }
}

async fn music_input(
    data: UdpSocket,
    control: UdpSocket,
    peer: SocketAddr,
    mut stream: audio::AudioStream,
) -> io::Result<()> {
    let mut payload = vec![0; 65536];
    let mut rtcp = vec![0; 65536];
    loop {
        tokio::select! {
            packet = data.recv_from(&mut payload) => {
                let (n, from) = packet?;
                if same_peer(from, peer) {
                    stream.push(&payload[..n]);
                    // Realtime type 100 has no resend port. Retire expired
                    // sequence gaps in the upstream receiver nonetheless.
                    let _ = stream.resend_requests(std::time::Instant::now());
                }
            }
            packet = control.recv_from(&mut rtcp) => {
                let (n, from) = packet?;
                if same_peer(from, peer) && n > 4 + audio::RTP_HEADER_LEN + audio::TAIL_LEN && rtcp[1] == 0xd6 {
                    stream.push_resent(&rtcp[4..n]);
                }
            }
        }
    }
}

struct Worker {
    id: u32,
    level: Option<Arc<Mutex<Level>>>,
    enabled: Arc<AtomicBool>,
    task: JoinHandle<()>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.enabled.store(false, Ordering::Release);
        self.task.abort();
    }
}

#[derive(Default)]
struct Slot(Mutex<Option<Worker>>);

impl Slot {
    fn install(&self, worker: Worker) -> bool {
        let mut slot = self.0.lock().unwrap();
        if slot.is_some() {
            return false;
        }
        *slot = Some(worker);
        true
    }

    fn enable(&self, id: u32, active: bool) {
        if let Some(worker) = self.0.lock().unwrap().as_ref().filter(|w| w.id == id) {
            worker.enabled.store(active, Ordering::Release);
        }
    }

    fn close(&self, id: u32) {
        self.0.lock().unwrap().take_if(|w| w.id == id);
    }
}

pub(super) struct Backend {
    local: SocketAddr,
    peer: SocketAddr,
    output: Arc<Output>,
    video: Slot,
    audio: Slot,
    started: broadcast::Sender<(u32, u32)>,
    next: AtomicU32,
}

impl Backend {
    pub(super) fn new(control: &TcpStream, output: Arc<Output>) -> io::Result<Self> {
        let mut local = control.local_addr()?;
        local.set_port(0);
        Ok(Self {
            local,
            peer: control.peer_addr()?,
            output,
            video: Slot::default(),
            audio: Slot::default(),
            started: broadcast::channel(8).0,
            next: AtomicU32::new(1),
        })
    }
}

impl Media for Backend {
    async fn open_screen(&self, cluster: bool, key: [u8; 32]) -> (u16, u32) {
        if cluster {
            return (0, 0);
        }
        let Ok(listener) = TcpListener::bind(self.local).await else {
            return (0, 0);
        };
        let Ok(addr) = listener.local_addr() else {
            return (0, 0);
        };
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let enabled = Arc::new(AtomicBool::new(false));
        let stream = screen::ScreenStream::new(
            key,
            Box::new(Picture {
                output: self.output.clone(),
                enabled: enabled.clone(),
                width: 0,
                config: Vec::new(),
            }),
        );
        let output = self.output.clone();
        let peer = self.peer;
        let task = tokio::spawn(async move {
            if let Err(e) = screen_input(listener, peer, stream).await {
                output.fail(&format!("CarPlay screen input: {e}"));
            }
        });
        if self.video.install(Worker {
            id,
            enabled,
            task,
            level: None,
        }) {
            (addr.port(), id)
        } else {
            (0, 0)
        }
    }

    async fn open_audio(&self, key: [u8; 32], req: AudioRequest) -> AudioStream {
        let none = AudioStream {
            id: 0,
            data_port: 0,
            control_port: 0,
        };
        if req.codec != AudioCodec::Pcm
            || req.clock_rate != 48000
            || req.channels != 2
            || req.payload_type != 100
        {
            return none;
        }
        let Ok((data, control)) =
            tokio::try_join!(UdpSocket::bind(self.local), UdpSocket::bind(self.local))
        else {
            return none;
        };
        let (Ok(data_port), Ok(control_port)) = (data.local_addr(), control.local_addr()) else {
            return none;
        };
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let enabled = Arc::new(AtomicBool::new(false));
        let level = Arc::<Mutex<Level>>::default();
        let stream = audio::AudioStream::new(
            key,
            Box::new(Music {
                level: level.clone(),
                output: self.output.clone(),
                enabled: enabled.clone(),
                started: self.started.clone(),
                id,
                first: None,
                next: None,
                pcm: Vec::new(),
            }),
        );
        let output = self.output.clone();
        let peer = self.peer;
        let task = tokio::spawn(async move {
            if let Err(e) = music_input(data, control, peer, stream).await {
                output.fail(&format!("CarPlay audio input: {e}"));
            }
        });
        if self.audio.install(Worker {
            id,
            enabled,
            task,
            level: Some(level),
        }) {
            AudioStream {
                id,
                data_port: data_port.port(),
                control_port: control_port.port(),
            }
        } else {
            none
        }
    }

    fn set_screen_active(&self, id: u32, active: bool) {
        self.video.enable(id, active);
    }
    fn close_screen(&self, id: u32) {
        self.video.close(id);
    }
    fn set_audio_active(&self, id: u32, active: bool) {
        self.audio.enable(id, active);
    }
    fn close_audio(&self, id: u32) {
        self.audio.close(id);
    }
    fn audio_started(&self) -> broadcast::Receiver<(u32, u32)> {
        self.started.subscribe()
    }
    fn audio_output_delay(&self, _: u32) -> Option<u32> {
        None
    }

    fn set_audio_volume(&self, id: u32, level: f64, ramp_ms: u32) {
        // A late message for a closed stream must never alter its successor.
        let slot = self.audio.0.lock().unwrap();
        if let Some(gain) = slot
            .as_ref()
            .filter(|w| w.id == id)
            .and_then(|w| w.level.as_ref())
        {
            gain.lock().unwrap().set(level, ramp_ms);
        }
    }
    // No microphone, hardware volume control, or URL player is advertised.
    fn open_mic(&self, _: [u8; 32], _: MicRequest) -> u32 {
        0
    }
    fn close_mic(&self, _: u32) {}
    fn play_video(&self, _: String, _: String, _: bool) {}
    fn set_video_rate(&self, _: f64) {}
    fn seek_video(&self, _: f64) {}
    fn set_video_muted(&self, _: bool) {}
    fn pick_video_tracks(&self, _: Option<VideoTrackWish>, _: Option<VideoTrackWish>) {}
    fn stop_video(&self) {}
    fn set_video_shown(&self, _: bool) {}
    fn video_status(&self) -> Option<VideoStatus> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pcm_volume_ramps_preserve_balance_and_cross_packet_boundaries() {
        let mut gain = Level::default();
        let mut pcm = Vec::new();
        let stereo = [0x60, 0, 0xa0, 0];
        decode_stereo(&mut pcm, &stereo, &mut gain);
        assert_eq!(pcm, [0, 0x60, 0, 0xa0]);
        gain.set(0., 1);
        for count in [17, 30, 1] {
            decode_stereo(&mut pcm, &stereo.repeat(count), &mut gain);
            for frame in pcm.as_chunks::<4>().0 {
                let left = i16::from_le_bytes([frame[0], frame[1]]);
                let right = i16::from_le_bytes([frame[2], frame[3]]);
                assert_eq!(left, -right);
            }
        }
        assert_eq!(pcm, [0; 4]);
        gain.set(0.5, 0);
        decode_stereo(&mut pcm, &stereo, &mut gain);
        assert_eq!(pcm, [0, 0x30, 0, 0xd0]);
    }

    #[test]
    fn avc_parameter_sets_and_access_units() {
        let config = [1, 66, 0, 31, 255, 225, 0, 3, 0x67, 1, 2, 1, 0, 2, 0x68, 3];
        let (width, params) = avcc(&config).unwrap();
        assert_eq!(width, 4);
        assert_eq!(params, [0, 0, 0, 1, 0x67, 1, 2, 0, 0, 0, 1, 0x68, 3]);
        let expected = [0, 0, 0, 1, 0x65, 5, 0, 0, 0, 1, 0x41, 6, 7];
        for width in [1, 2, 4] {
            let mut data = Vec::new();
            for nal in [&[0x65, 5][..], &[0x41, 6, 7][..]] {
                data.extend_from_slice(&(nal.len() as u32).to_be_bytes()[4 - width..]);
                data.extend_from_slice(nal);
            }
            assert_eq!(&*annex_b(&data, width).unwrap(), expected);
            data.pop();
            assert!(annex_b(&data, width).is_none());
        }
        assert_eq!(&*annex_b(&expected, 4).unwrap(), expected);
        for i in 0..config.len() {
            assert!(avcc(&config[..i]).is_none());
        }
        assert!(annex_b(&[255; 4], 4).is_none());
        assert!(annex_b(&[0; 4], 4).is_none());
    }

    #[test]
    fn media_uses_the_connected_control_peer() {
        let peer: SocketAddr = "[fe80::4%2]:7000".parse().unwrap();
        assert!(same_peer(peer, "[fe80::4%2]:5000".parse().unwrap()));
        assert!(!same_peer(peer, "[fe80::4%3]:7000".parse().unwrap()));
        assert!(!same_peer(peer, "[fe80::5%2]:7000".parse().unwrap()));
        assert!(!same_peer(peer, "127.0.0.1:7000".parse().unwrap()));
    }
}
