// SPDX-License-Identifier: GPL-3.0-or-later

use std::{
    io::{self, Write},
    os::fd::AsFd,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    thread,
};
use tokio::sync::watch;

#[derive(Clone, Copy)]
pub enum Target {
    #[cfg(feature = "loopback")]
    Verify,
    Panel,
}

// Never block the protocol task on ALSA or the decoder. The maximum buffered
// memory is independent of how quickly a phone or a failed sink sends data.
struct Pipe {
    tx: mpsc::SyncSender<Vec<u8>>,
    handle: thread::JoinHandle<io::Result<usize>>,
}

impl Pipe {
    fn open(
        path: PathBuf,
        args: &[&str],
        depth: usize,
        errors: watch::Sender<Option<String>>,
    ) -> io::Result<Self> {
        let mut command = Command::new(path);
        // Only the video sink signals first presentation. PCM verification
        // totals from the lab sink belong in the guest's diagnostic log.
        if args.first() != Some(&"--material") {
            command.env_remove("AVH_MATERIAL_VIDEO");
        }
        if args.first() == Some(&"--play") {
            command.stdout(Stdio::from(io::stderr().as_fd().try_clone_to_owned()?));
        }
        let mut child = command
            .args(args)
            .env_remove("LD_PRELOAD")
            .stdin(Stdio::piped())
            .spawn()?;
        let mut input = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("missing sink pipe"))?;
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(depth);
        let handle = thread::spawn(move || {
            let mut bytes = 0usize;
            let mut result = Ok(());
            for packet in rx {
                if let Err(e) = input.write_all(&packet) {
                    result = Err(e);
                    break;
                }
                bytes = bytes.saturating_add(packet.len());
            }
            drop(input);
            if !child.wait().is_ok_and(|s| s.success()) {
                result = Err(io::Error::other("projection sink failed"));
            }
            if let Err(e) = &result {
                errors.send_replace(Some(e.to_string()));
            }
            result.map(|_| bytes)
        });
        Ok(Self { tx, handle })
    }

    fn finish(self) -> io::Result<usize> {
        drop(self.tx);
        self.handle
            .join()
            .map_err(|_| io::Error::other("projection worker stopped"))?
    }
}

pub struct Output {
    app: &'static str,
    target: Target,
    pipes: Mutex<[Option<Pipe>; 2]>,
    errors: watch::Sender<Option<String>>,
}

impl Output {
    pub fn new(app: &'static str, target: Target) -> Arc<Self> {
        Arc::new(Self {
            app,
            target,
            pipes: Mutex::new([None, None]),
            errors: watch::channel(None).0,
        })
    }

    pub fn video(&self, annex_b: &[u8]) -> io::Result<()> {
        let arg = if matches!(self.target, Target::Panel) {
            if std::env::var_os("AVH_MATERIAL_VIDEO").is_some() {
                "--material"
            } else {
                "/dev/fb0"
            }
        } else {
            "--check"
        };
        self.write(0, "avh-video-sink", &[arg], annex_b, 1024 * 1024, 8)
    }

    pub fn audio(&self, samples: &[u8]) -> io::Result<()> {
        if !samples.len().is_multiple_of(4) {
            return Err(io::Error::other("partial stereo PCM frame"));
        }
        let args: &[&str] = match self.target {
            #[cfg(feature = "loopback")]
            Target::Verify => &["--check"],
            Target::Panel => &["--play", self.app],
        };
        // The Material player has no ISC or test controller code. The
        // direct virtual-fb test still validates each slot in-process.
        let program = if matches!(self.target, Target::Panel)
            && std::env::var_os("AVH_MATERIAL_VIDEO").is_some()
        {
            "avh-phone-pcm"
        } else {
            "avh-phone-audio"
        };
        self.write(1, program, args, samples, 65536, 32)
    }

    fn write(
        &self,
        index: usize,
        program: &str,
        args: &[&str],
        packet: &[u8],
        max: usize,
        depth: usize,
    ) -> io::Result<()> {
        if packet.is_empty() {
            return Ok(());
        }
        if packet.len() > max {
            return Err(io::Error::other("media block too large"));
        }
        let mut pipes = self.pipes.lock().unwrap();
        let pipe = &mut pipes[index];
        if pipe.is_none() {
            *pipe = Some(Pipe::open(
                std::env::current_exe()?.with_file_name(program),
                args,
                depth,
                self.errors.clone(),
            )?);
        }
        pipe.as_ref()
            .unwrap()
            .tx
            .try_send(packet.to_vec())
            .map_err(|_| io::Error::other("media sink disconnected or congested"))
    }

    pub fn fail(&self, reason: &str) {
        self.errors.send_replace(Some(reason.to_owned()));
    }

    pub async fn failed(&self) -> String {
        let mut errors = self.errors.subscribe();
        loop {
            if let Some(reason) = errors.borrow_and_update().clone() {
                return reason;
            }
            if errors.changed().await.is_err() {
                return "output channel closed".into();
            }
        }
    }

    // Drain both children even if one fails, so the PCM endpoint isn't left busy.
    pub fn finish(&self) -> io::Result<[usize; 2]> {
        let [video, audio] = std::mem::take(&mut *self.pipes.lock().unwrap());
        let results = [video, audio].map(|p| p.map_or(Ok(0), Pipe::finish));
        let [video, audio] = results;
        if let Some(e) = self.errors.borrow().clone() {
            return Err(io::Error::other(e));
        }
        Ok([video?, audio?])
    }
}
