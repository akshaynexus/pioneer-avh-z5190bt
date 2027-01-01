//! Private status / focus protocol shared by the panel service and its owner.
//! There is no network listener, shell command or arbitrary filesystem path.
use crate::{connection::local, surface::Event, Result};
use std::{
    io::{Read, Write},
    os::unix::net::UnixStream,
    time::Duration,
};
pub const DIR: &str = "/var/run/avh-material";
pub const SOCKET: &str = "/var/run/avh-material/panel.sock";
pub const SETTINGS: &str = "/var/run/avh-material/settings.json";
pub const INIT: &str = "/etc/init.d/S60material";

/// Guest-wide clock for comparing a test observer's issued input with the
/// running service's completed framebuffer write. Both processes use the
/// same monotonic epoch, independent of adjustments to the receiver clock.
pub fn monotonic_ns() -> Result<u64> {
    let mut time = std::mem::MaybeUninit::<libc::timespec>::uninit();
    // SAFETY: successful clock_gettime initializes both fields.
    if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, time.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let time = unsafe { time.assume_init() };
    Ok(
        Duration::new(time.tv_sec.try_into()?, time.tv_nsec.try_into()?)
            .as_nanos()
            .try_into()?,
    )
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Command {
    Status,
    Suspend,
    Resume,
    Stop,
    Release,
    Framebuffer(u8, u8),
    Illumination(bool),
    LoadVirtualProfile,
    Surface(Event),
    Video(Event),
    /// Negotiate three sealed, read-only UYVY slots and a private event stream.
    /// The display still needs an explicit Resume before the first frame.
    MapVideo,
    /// Lend the emulated display to the local receiver and stream its input.
    Project,
    /// Keep display ownership during projection. The caller gets a single-use
    /// 16-byte ticket for the decoder after the one-byte grant.
    ProjectManaged,
    /// Present the ticket and receive the sealed RGB565 buffer descriptor.
    ProjectVideo,
}
impl Command {
    pub fn parse(args: &[&str]) -> Result<Self> {
        Ok(match args {
            ["status"] => Self::Status,
            ["suspend"] => Self::Suspend,
            ["resume"] => Self::Resume,
            ["stop"] => Self::Stop,
            ["release"] => Self::Release,
            ["illumination", "day"] => Self::Illumination(false),
            ["illumination", "night"] => Self::Illumination(true),
            ["framebuffer", f, e] => Self::Framebuffer(f.parse()?, e.parse()?),
            _ => return Err("Expected a panel service command".into()),
        })
    }
    pub fn read(mut src: impl Read) -> Result<Self> {
        let mut msg = [0; 4];
        src.read_exact(&mut msg)?;
        match msg {
            [1, b's', 0, 0] => Ok(Self::Status),
            [1, b'c', 0, 0] => Ok(Self::LoadVirtualProfile),
            [1, b'p', 0, 0] => Ok(Self::Suspend),
            [1, b'r', 0, 0] => Ok(Self::Resume),
            [1, b'q', 0, 0] => Ok(Self::Stop),
            [1, b'x', 0, 0] => Ok(Self::Release),
            [1, b'l', night @ 0..=1, 0] => Ok(Self::Illumination(night != 0)),
            [1, b'f', f @ 0..=15, e @ 0..=63] => Ok(Self::Framebuffer(f, e)),
            [1, b'y', 0, 0] => Ok(Self::Video(Event::read(src)?.ok_or("Missing video event")?)),
            [1, b'm', 3, 0] => Ok(Self::MapVideo),
            [1, b'a', 0, 0] => Ok(Self::Project),
            [1, b'a', 1, 0] => Ok(Self::ProjectManaged),
            [1, b'a', 2, 0] => Ok(Self::ProjectVideo),
            [1, b'v', 0, 0] => Ok(Self::Surface(
                Event::read(src)?.ok_or("Missing input event")?,
            )),
            _ => Err("Invalid panel service request".into()),
        }
    }
    pub fn write(self, mut dst: impl Write) -> Result<()> {
        let packet = match self {
            Self::Status => [1, b's', 0, 0],
            Self::LoadVirtualProfile => [1, b'c', 0, 0],
            Self::MapVideo => [1, b'm', 3, 0],
            Self::Project => [1, b'a', 0, 0],
            Self::ProjectManaged => [1, b'a', 1, 0],
            Self::ProjectVideo => [1, b'a', 2, 0],
            Self::Suspend => [1, b'p', 0, 0],
            Self::Resume => [1, b'r', 0, 0],
            Self::Stop => [1, b'q', 0, 0],
            Self::Release => [1, b'x', 0, 0],
            Self::Illumination(night) => [1, b'l', u8::from(night), 0],
            Self::Framebuffer(f, e) if f < 16 && e < 64 => [1, b'f', f, e],
            Self::Framebuffer(_, _) => return Err("Invalid device number".into()),
            Self::Surface(event) | Self::Video(event) => {
                let op = if matches!(self, Self::Video(_)) {
                    b'y'
                } else {
                    b'v'
                };
                dst.write_all(&[1, op, 0, 0])?;
                event.write(dst)?;
                return Ok(());
            }
        };
        dst.write_all(&packet)?;
        Ok(())
    }
    pub fn send(self) -> Result<UnixStream> {
        let mut stream = UnixStream::connect(SOCKET)?;
        local(&stream)?;
        stream.set_read_timeout(Some(Duration::from_secs(3)))?;
        self.write(&mut stream)?;
        Ok(stream)
    }
    pub fn request(self) -> Result<String> {
        if matches!(
            self,
            Self::Surface(_)
                | Self::Video(_)
                | Self::MapVideo
                | Self::Project
                | Self::ProjectManaged
                | Self::ProjectVideo
        ) {
            return Err("Surface requires a binary reply".into());
        }
        let mut msg = String::new();
        self.send()?.take(512).read_to_string(&mut msg)?;
        if !msg.starts_with("material pid=") {
            return Err(format!("Service request failed: {msg}").into());
        }
        Ok(msg)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn protocol_has_a_closed_set_of_operations() {
        for op in [
            Command::Stop,
            Command::Release,
            Command::Suspend,
            Command::Resume,
            Command::Status,
            Command::Illumination(true),
            Command::Illumination(false),
            Command::LoadVirtualProfile,
            Command::Framebuffer(4, 23),
            Command::Surface(Event::Down(60, 244)),
            Command::Video(Event::Resume),
            Command::MapVideo,
            Command::Project,
            Command::ProjectManaged,
            Command::ProjectVideo,
        ] {
            let mut bytes = vec![];
            op.write(&mut bytes).unwrap();
            assert_eq!(Command::read(&bytes[..]).unwrap(), op);
        }
        for bad in [
            [0, b'q', 0, 0],
            [1, b'r', 0, 1],
            [1, b'f', 16, 1],
            [1, b'l', 2, 0],
            [1, b'f', 1, 64],
            [1, b'v', 0, 0],
            [1, b'm', 1, 0],
            [1, b'a', 0, 1],
            [1, b'a', 3, 0],
        ] {
            assert!(Command::read(&bad[..]).is_err());
        }
        assert!(Command::parse(&["framebuffer", "../../", "0"]).is_err());
    }
}
