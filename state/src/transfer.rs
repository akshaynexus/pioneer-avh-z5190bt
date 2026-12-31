//! Settings exchange for the private VExpress display port. The host selects
//! the profile file. A guest can return only a complete validated snapshot.
use super::{Result, Settings, LIMIT};
use std::io::{Read, Write};
pub const HELLO: &[u8; 4] = b"AVH5";
pub fn send(pipe: impl Write, settings: &Settings) -> Result<()> {
    write_packet(pipe, &settings.encode()?)
}
fn write_packet(mut pipe: impl Write, bytes: &[u8]) -> Result<()> {
    if bytes.is_empty() || bytes.len() as u64 > LIMIT {
        return Err("Profile too large".into());
    }
    pipe.write_all(&(bytes.len() as u32).to_le_bytes())?;
    pipe.write_all(bytes)?;
    pipe.flush()?;
    Ok(())
}
/// Many navigation taps commit without editing a setting. Reuse only an
/// exact match of the last validated file. Never send unparsed guest bytes.
#[derive(Default)]
pub struct ProfileWriter {
    saved: Vec<u8>,
    wire: Vec<u8>,
    scratch: Vec<u8>,
}
impl ProfileWriter {
    pub fn send(&mut self, pipe: impl Write, input: impl Read) -> Result<()> {
        self.scratch.clear();
        input.take(LIMIT + 1).read_to_end(&mut self.scratch)?;
        if self.wire.is_empty() || self.saved != self.scratch {
            // Change both halves of the cache only after successful validation.
            let wire = Settings::parse(&self.scratch)?.encode()?;
            std::mem::swap(&mut self.saved, &mut self.scratch);
            self.wire = wire;
        }
        write_packet(pipe, &self.wire)
    }
}

pub fn receive(mut pipe: impl Read) -> Result<Settings> {
    let mut length = [0; 4];
    pipe.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length);
    if length == 0 || u64::from(length) > LIMIT {
        return Err("Invalid profile size".into());
    }
    let mut bytes = vec![0; length as usize];
    pipe.read_exact(&mut bytes)?;
    Settings::parse(&bytes)
}
pub const RGB_SIZE: usize = super::surface::FRAME / 4 * 3;
pub const IMAGE: &str = "wallpaper.rgb";
pub fn local_image(profile: &std::path::Path) -> Result<Option<Vec<u8>>> {
    let image = profile.with_file_name(IMAGE);
    if !image.try_exists()? {
        return Ok(None);
    }
    let metadata = image.symlink_metadata()?;
    if !metadata.is_file() || metadata.len() != RGB_SIZE as u64 {
        return Err("Expected one local 840 x 480 RGB image".into());
    }
    let mut rgb = vec![0; RGB_SIZE];
    std::fs::File::open(image)?.read_exact(&mut rgb)?;
    Ok(Some(rgb))
}
pub fn send_image(mut pipe: impl Write, profile: &std::path::Path) -> Result<()> {
    let rgb = local_image(profile)?.unwrap_or_default();
    pipe.write_all(&(rgb.len() as u32).to_le_bytes())?;
    pipe.write_all(&rgb)?;
    pipe.flush()?;
    Ok(())
}
pub fn receive_image(mut pipe: impl Read) -> Result<Option<Vec<u8>>> {
    let mut n = [0; 4];
    pipe.read_exact(&mut n)?;
    match u32::from_le_bytes(n) as usize {
        0 => Ok(None),
        RGB_SIZE => {
            let mut bytes = vec![0; RGB_SIZE];
            pipe.read_exact(&mut bytes)?;
            Ok(Some(bytes))
        }
        _ => Err("Bad local background dimensions".into()),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cached_snapshots_are_validated_after_changes_and_never_replayed_on_errors() {
        let mut writer = ProfileWriter::default();
        let mut s = Settings::default();
        let mut wire = vec![];
        for value in [1, 1, 2, 1] {
            s.set("height_db", value);
            let raw = s.encode().unwrap();
            let mut expected = vec![];
            send(&mut expected, &s).unwrap();
            for _ in 0..2 {
                writer.send(&mut wire, raw.as_slice()).unwrap();
                assert_eq!(wire, expected);
                assert_eq!(receive(wire.as_slice()).unwrap(), s);
                wire.clear();
            }
            for bad in [vec![], vec![b'{'], vec![b' '; LIMIT as usize + 1]] {
                assert!(writer.send(&mut wire, bad.as_slice()).is_err());
                assert!(wire.is_empty());
            }
        }
    }

    #[test]
    fn bounded_profile_messages() {
        let mut s = Settings::default();
        s.set("joc_layout", 1);
        s.set("height_db", 2);
        s.save_sound();
        s.pin("atmos");
        let mut buf = vec![];
        send(&mut buf, &s).unwrap();
        assert_eq!(receive(buf.as_slice()).unwrap(), s);
        assert!(receive(&buf[..buf.len() - 1]).is_err());
        assert!(receive(&[255; 4][..]).is_err());
        assert!(receive_image(&[255; 4][..]).is_err());
        assert!(receive_image(&[0; 4][..]).unwrap().is_none());
        assert!(receive_image(&(RGB_SIZE as u32).to_le_bytes()[..]).is_err());
        assert!(receive(&[0; 4][..]).is_err());
        assert!(receive(&[2, 0, 0, 0, b'{', b'}'][..]).is_err());
    }
}
