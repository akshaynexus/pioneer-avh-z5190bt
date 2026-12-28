//! Synchronous display transport for a parent which owns the screen and input.
//! Only local inherited pipes. It never opens a network socket or accepts paths.
#[cfg(not(target_os = "none"))]
use std::io::{self, Read, Write};
pub const WIDTH: u32 = 840;
pub const HEIGHT: u32 = 480;
pub const FRAME: usize = (WIDTH * HEIGHT * 4) as usize;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    Poll,
    Down(u16, u16),
    Move(u16, u16),
    Up(u16, u16),
    Cancel,
    Suspend,
    Resume,
    Close,
}
#[cfg(not(target_os = "none"))]
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Invalid panel packet")
}
#[cfg(not(target_os = "none"))]
impl Event {
    pub fn commits_profile(self, dirty: bool) -> bool {
        matches!(self, Self::Up(..) | Self::Close | Self::Resume) || (dirty && self == Self::Poll)
    }
    pub fn write(self, mut dest: impl Write) -> io::Result<()> {
        let (code, x, y) = match self {
            Self::Poll => (0, 0u16, 0u16),
            Self::Down(x, y) => (1, x, y),
            Self::Move(x, y) => (2, x, y),
            Self::Up(x, y) => (3, x, y),
            Self::Cancel => (4, 0, 0),
            Self::Suspend => (5, 0, 0),
            Self::Resume => (6, 0, 0),
            Self::Close => (7, 0, 0),
        };
        let [a, b] = x.to_le_bytes();
        let [c, d] = y.to_le_bytes();
        dest.write_all(&[code, a, b, c, d])?;
        dest.flush()
    }
    pub fn read(mut src: impl Read) -> io::Result<Option<Self>> {
        let mut head = [0u8; 5];
        if src.read(&mut head[..1])? == 0 {
            return Ok(None);
        }
        src.read_exact(&mut head[1..])?;
        let [code, a, b, c, d] = head;
        let x = u16::from_le_bytes([a, b]);
        let y = u16::from_le_bytes([c, d]);
        if x as u32 >= WIDTH || y as u32 >= HEIGHT {
            return Err(invalid());
        }
        Ok(Some(match (code, x, y) {
            (0, 0, 0) => Self::Poll,
            (1, x, y) => Self::Down(x, y),
            (2, x, y) => Self::Move(x, y),
            (3, x, y) => Self::Up(x, y),
            (4, 0, 0) => Self::Cancel,
            (5, 0, 0) => Self::Suspend,
            (6, 0, 0) => Self::Resume,
            (7, 0, 0) => Self::Close,
            _ => return Err(invalid()),
        }))
    }
}
#[cfg(not(target_os = "none"))]
pub fn reply(mut dst: impl Write, pixels: Option<&[u8]>) -> io::Result<()> {
    let frame = pixels.unwrap_or_default();
    if !frame.is_empty() && frame.len() != FRAME {
        return Err(invalid());
    }
    dst.write_all(&(frame.len() as u32).to_le_bytes())?;
    dst.write_all(frame)?;
    dst.flush()
}
#[cfg(not(target_os = "none"))]
pub fn receive(mut src: impl Read, pixels: &mut [u8]) -> io::Result<bool> {
    let mut bytes = [0u8; 4];
    src.read_exact(&mut bytes)?;
    match u32::from_le_bytes(bytes) as usize {
        0 => Ok(false),
        FRAME if pixels.len() == FRAME => {
            src.read_exact(pixels)?;
            Ok(true)
        }
        _ => Err(invalid()),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_display_packets() {
        for ev in [
            Event::Poll,
            Event::Down(839, 479),
            Event::Move(404, 309),
            Event::Up(0, 0),
            Event::Cancel,
            Event::Suspend,
            Event::Resume,
            Event::Close,
        ] {
            let mut bytes = Vec::new();
            ev.write(&mut bytes).unwrap();
            assert_eq!(Event::read(bytes.as_slice()).unwrap(), Some(ev));
        }
        for bad in [
            &[9, 0, 0, 0, 0][..],
            &[2, 72, 3, 0, 0],
            &[1, 0, 0, 224, 1],
            &[6, 1, 0, 0, 0],
            &[2, 1],
        ] {
            assert!(Event::read(bad).is_err());
        }
        assert_eq!(Event::read(&[][..]).unwrap(), None);
        assert!(receive(&[255; 4][..], &mut []).is_err());
        let mut packet = Vec::new();
        reply(&mut packet, None).unwrap();
        assert!(!receive(packet.as_slice(), &mut []).unwrap());
        assert!(reply(&mut packet, Some(&[1, 0, 2])).is_err());
    }
}
