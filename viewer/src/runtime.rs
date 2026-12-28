//! Host side of two anonymous pipes. The packaged ARM processes perform
//! all drawing, hit testing, settings persistence and audio processing.
use avh_state::{
    surface::{self, Event, FRAME},
    transfer, Result, Settings,
};
use std::{
    io::{self, Read},
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

pub struct Program(pub Child);
impl Program {
    pub fn spawn(cmd: &mut Command) -> Result<Self> {
        Ok(Self(cmd.stdout(Stdio::piped()).spawn()?))
    }
    pub fn output(&mut self) -> Result<ChildStdout> {
        self.0
            .stdout
            .take()
            .ok_or_else(|| "Missing program output".into())
    }
    pub fn success(&mut self) -> Result<()> {
        let status = self.0.wait()?;
        if !status.success() {
            return Err(format!("Child exited with {status}").into());
        }
        Ok(())
    }
}
impl Drop for Program {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

pub fn arm(root: &Path, binary: &str) -> Command {
    let mut cmd = Command::new("qemu-arm");
    cmd.arg(root.join(binary)).env_remove("AVH_CONTROL");
    cmd
}

enum Link {
    Direct(ChildStdin, ChildStdout),
    Booted {
        stream: UnixStream,
        profile: PathBuf,
    },
}
pub struct Panel {
    process: Program,
    link: Link,
    pub pixels: Vec<u8>,
}
impl Panel {
    fn start(process: Program, link: Link, size: usize) -> Result<Self> {
        let mut panel = Self {
            process,
            link,
            pixels: vec![0; size],
        };
        if !panel.send(Event::Resume)? {
            return Err("The ARM renderer produced no initial frame".into());
        }
        Ok(panel)
    }
    pub fn new(root: &Path, config: &Path) -> Result<Self> {
        let mut process = Program::spawn(
            arm(root, "avh-panel")
                .arg("surface")
                .arg(config)
                .stdin(Stdio::piped()),
        )?;
        let input = process.0.stdin.take().ok_or("Missing panel input")?;
        let output = process.output()?;
        Self::start(process, Link::Direct(input, output), FRAME)
    }
    // The renderer is started by the vendor's rcS inside the guest. The
    // only host connection is this private, synchronous virtual display.
    pub fn boot(work: &Path, profile: &Path) -> Result<Self> {
        let initial = if profile.try_exists()? {
            Settings::load(profile)?
        } else {
            Settings::default()
        };
        let socket = work.join("display.sock");
        let listener = UnixListener::bind(&socket)?;
        listener.set_nonblocking(true)?;
        let mut process = Program(
            Command::new("tools/boot-vm.sh")
                .arg("--interactive")
                .arg(work)
                .stdin(Stdio::null())
                .spawn()?,
        );
        let start = Instant::now();
        let mut stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    if let Some(status) = process.0.try_wait()? {
                        return Err(format!("VM exited before display connect ({status})").into());
                    }
                    if start.elapsed() > Duration::from_secs(20) {
                        return Err("Guest display did not connect".into());
                    }
                    thread::sleep(Duration::from_millis(20));
                }
                Err(e) => return Err(e.into()),
            }
        };
        drop(listener);
        stream.set_nonblocking(false)?;
        stream.set_write_timeout(Some(Duration::from_secs(5)))?;
        stream.set_read_timeout(Some(Duration::from_secs(90)))?;
        let mut hello = [0; 4];
        stream.read_exact(&mut hello)?;
        if &hello != transfer::HELLO {
            return Err("Unexpected guest display".into());
        }
        transfer::send(&mut stream, &initial)?;
        transfer::send_image(&mut stream, profile)?;
        let mut panel = Self::start(
            process,
            Link::Booted {
                stream,
                profile: profile.into(),
            },
            avh_state::uyvy::SIZE,
        )?;
        if let Link::Booted { stream, .. } = &mut panel.link {
            stream.set_read_timeout(Some(Duration::from_secs(30)))?;
        }
        Ok(panel)
    }
    pub fn send(&mut self, event: Event) -> Result<bool> {
        match &mut self.link {
            Link::Direct(input, output) => {
                event.write(input)?;
                Ok(surface::receive(output, &mut self.pixels)?)
            }
            Link::Booted { stream, profile } => {
                event.write(&mut *stream)?;
                let mut n = [0; 4];
                stream.read_exact(&mut n)?;
                let dirty = match u32::from_le_bytes(n) as usize {
                    0 => false,
                    avh_state::uyvy::SIZE => {
                        stream.read_exact(&mut self.pixels)?;
                        true
                    }
                    _ => return Err("Unexpected guest frame size".into()),
                };
                if event.commits_profile(dirty) {
                    let settings = transfer::receive(stream)?;
                    if !profile.try_exists()? || Settings::load(&*profile)? != settings {
                        settings.save(&*profile)?;
                    }
                }
                Ok(dirty)
            }
        }
    }
    pub fn close(mut self) -> Result<()> {
        self.send(Event::Close)?;
        if matches!(self.link, Link::Booted { .. }) {
            let end = Instant::now() + Duration::from_secs(12);
            while self.process.0.try_wait()?.is_none() {
                if Instant::now() >= end {
                    return Err("Guest shutdown timed out".into());
                }
                thread::sleep(Duration::from_millis(20));
            }
        }
        self.process.success()
    }
}
