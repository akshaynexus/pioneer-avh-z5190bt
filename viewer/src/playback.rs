//! Host decoding and speaker output. Equalization runs in the exact 8.11 ARM
//! payload. A bounded channel and SDL queue keep latency and memory bounded.
use crate::runtime::{arm, Program};
use avh_state::Result;
use sdl2::{
    audio::{AudioQueue, AudioSpecDesired},
    Sdl,
};
use std::{
    io::{self, Read},
    path::Path,
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

type Chunk = io::Result<Vec<i16>>;
fn read_pcm(mut src: impl Read, send: mpsc::SyncSender<Chunk>) {
    let mut bytes = [0u8; 8192];
    let mut spare = 0;
    loop {
        let n = match src.read(&mut bytes[spare..]) {
            Ok(0) => {
                if spare > 0 {
                    let _ = send.send(Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "Partial stereo frame",
                    )));
                }
                return;
            }
            Ok(n) => n + spare,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => {
                let _ = send.send(Err(e));
                return;
            }
        };
        let full = n / 4 * 4;
        if full > 0 {
            let pcm = bytes[..full]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|v| i16::from_le_bytes(*v))
                .collect();
            if send.send(Ok(pcm)).is_err() {
                return;
            }
        }
        bytes.copy_within(full..n, 0);
        spare = n - full;
    }
}

pub struct Playback {
    queue: AudioQueue<i16>,
    source: Option<Program>,
    filter: Program,
    pcm: Receiver<Chunk>,
    worker: Option<thread::JoinHandle<()>>,
    pub frames: usize,
    pub objects: bool,
    pub nonzero: bool,
    paused: bool,
}
impl Playback {
    pub fn new(sdl: &Sdl, root: &Path, config: &Path, track: Option<&Path>) -> Result<Self> {
        let queue = sdl.audio()?.open_queue::<i16, _>(
            None,
            &AudioSpecDesired {
                freq: Some(48000),
                channels: Some(2),
                samples: Some(1024),
            },
        )?;
        let track = track.map(Path::canonicalize).transpose()?;
        if track.as_ref().is_some_and(|path| !path.is_file()) {
            return Err("Choose a local audio file".into());
        }
        let objects = track
            .as_deref()
            .and_then(Path::extension)
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "ec3" | "eac3"))
            && avh_state::Settings::load(config)?.value("atmos_mode") == 0;
        let (source, mut filter) = if let Some(input) = track.as_ref().filter(|_| objects) {
            println!("Local JOC · ARM object renderer → cabin mix → stereo monitor");
            (
                None,
                Program::spawn(
                    arm(root, "avh-audio")
                        .arg("monitor")
                        .arg(input)
                        .arg(config)
                        .stdin(Stdio::null()),
                )?,
            )
        } else {
            let mut cmd = Command::new("ffmpeg");
            cmd.stdin(Stdio::null()).args([
                "-nostdin",
                "-v",
                "error",
                "-threads",
                "1",
                "-filter_threads",
                "1",
            ]);
            if let Some(path) = track {
                let local = path;
                cmd.args(["-protocol_whitelist", "file,pipe", "-i"])
                    .arg(local);
            } else {
                cmd.args([
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=111:sample_rate=48000:duration=0.25",
                ]);
            }
            let mut source = Program::spawn(cmd.args([
                "-map", "0:a:0", "-vn", "-sn", "-dn", "-ar", "48000", "-ac", "2", "-f", "s16le",
                "pipe:1",
            ]))?;
            let filter = Program::spawn(
                arm(root, "avh-audio")
                    .arg("stream")
                    .arg(config)
                    .args(["48000", "stereo"])
                    .stdin(source.output()?),
            )?;
            (Some(source), filter)
        };
        let out = filter.output()?;
        let (tx, pcm) = mpsc::sync_channel(2);
        let worker = Some(
            thread::Builder::new()
                .name("monitor-pcm".into())
                .spawn(move || read_pcm(out, tx))?,
        );
        queue.resume();
        Ok(Self {
            queue,
            source,
            filter,
            pcm,
            worker,
            frames: 0,
            objects,
            nonzero: false,
            paused: false,
        })
    }
    pub fn pause(&mut self, value: bool) {
        if value {
            self.queue.pause()
        } else {
            self.queue.resume()
        }
        self.paused = value;
    }
    pub fn pump(&mut self) -> Result<bool> {
        if self.paused {
            return Ok(false);
        }
        while self.worker.is_some() && self.queue.size() < 19200 {
            match self.pcm.try_recv() {
                Ok(chunk) => {
                    let samples = chunk?;
                    self.frames += samples.len() / 2;
                    self.nonzero |= samples.iter().any(|s| *s != 0);
                    self.queue.queue_audio(&samples)?;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.worker
                        .take()
                        .unwrap()
                        .join()
                        .map_err(|_| "Audio reader stopped unexpectedly")?;
                    self.filter.success()?;
                    if let Some(source) = &mut self.source {
                        source.success()?;
                    }
                }
            }
        }
        Ok(self.worker.is_none() && self.queue.size() == 0)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn incomplete_stereo_frames_are_flagged() {
        let (tx, rx) = mpsc::sync_channel(3);
        read_pcm(&[1, 0, 255, 255, 2][..], tx);
        assert_eq!(rx.recv().unwrap().unwrap(), vec![1, -1]);
        assert_eq!(
            rx.recv().unwrap().unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
    }
}
