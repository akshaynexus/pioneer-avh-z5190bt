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

fn check_guest_release(console: &[u8], version: &str) -> Result<()> {
    let expected = match version {
        "3" => "AVH-PANEL kernel 3.14.19",
        "6" => "AVH-PANEL kernel 6.18.71-avh-lab",
        _ => return Err("Unknown Linux panel guest".into()),
    };
    // VExpress emits a leading UART NUL on 3.14 and CRLF on both guests.
    // Ignore framing bytes only at the edges of a line.
    let log = String::from_utf8_lossy(console);
    let mut markers = log
        .split('\n')
        .map(|line| line.trim_start_matches('\0').trim_end_matches('\r'))
        .filter(|line| line.starts_with("AVH-PANEL kernel "));
    let found = markers.next();
    if found != Some(expected) || markers.next().is_some() {
        return Err(format!("Expected one {expected} marker, first was {found:?}").into());
    }
    Ok(())
}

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
        packet: Vec<u8>,
        has_base: bool,
    },
}
pub struct Response {
    pub changed: bool,
    pub received: Instant,
    pub bytes: usize,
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
        // The viewer is still hidden. Reject the wrong kernel before
        // sending a saved profile or allowing any interaction.
        if let Ok(version) = std::env::var("AVH_PANEL_KERNEL") {
            check_guest_release(&std::fs::read(work.join("boot.log"))?, &version)?;
        }
        transfer::send(&mut stream, &initial)?;
        transfer::send_image(&mut stream, profile)?;
        let mut panel = Self::start(
            process,
            Link::Booted {
                stream,
                profile: profile.into(),
                packet: vec![0; avh_state::uyvy::SIZE],
                has_base: false,
            },
            avh_state::uyvy::SIZE,
        )?;
        if let Link::Booted { stream, .. } = &mut panel.link {
            stream.set_read_timeout(Some(Duration::from_secs(30)))?;
        }
        Ok(panel)
    }
    pub fn send(&mut self, event: Event) -> Result<bool> {
        Ok(self.exchange(event)?.changed)
    }
    /// Timestamp the decoded frame before waiting for persistence at the
    /// commit boundary. Both times matter to the interactive viewer.
    pub fn exchange(&mut self, event: Event) -> Result<Response> {
        match &mut self.link {
            Link::Direct(input, output) => {
                event.write(input)?;
                let changed = surface::receive(output, &mut self.pixels)?;
                Ok(Response {
                    changed,
                    received: Instant::now(),
                    bytes: if changed { FRAME } else { 0 },
                })
            }
            Link::Booted {
                stream,
                profile,
                packet,
                has_base,
            } => {
                use avh_state::panel_packet;
                if matches!(event, Event::Resume | Event::Suspend | Event::Close) {
                    *has_base = false;
                }
                event.write(&mut *stream)?;
                let mut n = [0; 4];
                stream.read_exact(&mut n)?;
                let (size, patch) =
                    panel_packet::header(u32::from_le_bytes(n), self.pixels.len(), *has_base)
                        .ok_or("Unexpected guest frame size or missing reference")?;
                let dirty = match size {
                    0 => false,
                    avh_state::uyvy::SIZE => {
                        stream.read_exact(&mut self.pixels)?;
                        true
                    }
                    n if n < avh_state::uyvy::SIZE => {
                        stream.read_exact(&mut packet[..n])?;
                        let decode = if patch {
                            panel_packet::apply
                        } else {
                            panel_packet::decode
                        };
                        if !decode(&packet[..n], &mut self.pixels) {
                            return Err("Invalid UYVY guest frame".into());
                        }
                        true
                    }
                    _ => return Err("Unexpected guest frame size".into()),
                };
                let received = Instant::now();
                *has_base |= dirty;
                if event.commits_profile(dirty) {
                    let settings = transfer::receive(stream)?;
                    if !profile.try_exists()? || Settings::load(&*profile)? != settings {
                        settings.save(&*profile)?;
                    }
                }
                Ok(Response {
                    changed: dirty,
                    received,
                    bytes: size,
                })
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

#[test]
fn serial_release_must_match_exactly_once_before_profile_transfer() {
    let legacy = b"\0AVH-PANEL kernel 3.14.19\r\n";
    let lts = b"AVH-PANEL kernel 6.18.71-avh-lab\r\n";
    assert!(check_guest_release(legacy, "3").is_ok());
    assert!(check_guest_release(lts, "6").is_ok());
    assert!(check_guest_release(legacy, "6").is_err());
    assert!(check_guest_release(lts, "test").is_err());
    assert!(check_guest_release(b"AVH-PANEL kernel 3.14.199\n", "3").is_err());
    assert!(check_guest_release(b"boot started\n", "6").is_err());
    assert!(check_guest_release(&[&lts[..], &lts[..]].concat(), "6").is_err());
    assert!(check_guest_release(&[&legacy[..], &lts[..]].concat(), "3").is_err());
}
