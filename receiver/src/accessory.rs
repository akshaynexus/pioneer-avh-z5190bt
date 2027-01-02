//! Read only the public fields of Pioneer's accepted identification.
//! The record is published atomically by AVModule_iAP in the RAM filesystem.
use super::{Apple, AppleAuth, AppleMode, Result};
use std::{
    fs::File,
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
};

const PATH: &str = "/run/avh-accessory";
/// The last accepted record, for a start without a wired session.
const SAVED: &str = "/data/conf/avh-accessory";
const SIZE: usize = 266;

fn text(data: &[u8]) -> Result<String> {
    let end = data
        .iter()
        .position(|&v| v == 0)
        .ok_or("Missing terminator")?;
    if data[end..].iter().any(|&v| v != 0) {
        return Err("Invalid field padding".into());
    }
    Ok(std::str::from_utf8(&data[..end])?.to_owned())
}

fn decode(data: &[u8; SIZE]) -> Result<Apple> {
    if &data[..4] != b"AVI1" || data[260..].iter().any(|&v| v > 9) {
        return Err("Invalid accessory record".into());
    }
    let version = |v: &[u8]| format!("{}.{}.{}", v[0], v[1], v[2]);
    let apple = Apple {
        handoff: AppleMode::PioneerBonjour,
        mfi_bus: None,
        authentication: Some(AppleAuth::PioneerWired),
        name: text(&data[4..68])?,
        model: text(&data[68..132])?,
        manufacturer: text(&data[132..196])?,
        serial: text(&data[196..260])?,
        firmware: version(&data[260..263]),
        hardware: version(&data[263..]),
        instance: None,
    };
    apple.validate()?;
    Ok(apple)
}

fn load(path: &str) -> Result<Apple> {
    let mut f = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let info = f.metadata()?;
    if !info.is_file()
        || info.uid() != 0
        || info.mode() & 0o777 != 0o600
        || info.nlink() != 1
        || info.len() != SIZE as u64
    {
        return Err("Untrusted accessory metadata".into());
    }
    let mut data = [0; SIZE];
    f.read_exact(&mut data)?;
    decode(&data)
}

pub(super) fn current() -> Result<Apple> {
    load(PATH)
        .or_else(|_| load(SAVED))
        .map_err(|_| "Pioneer accessory identity unavailable. Start wired CarPlay first.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Authentication;

    #[test]
    fn only_complete_public_fields_can_select_the_wired_adapter() {
        let mut data = [0; SIZE];
        data[..4].copy_from_slice(b"AVI1");
        for (i, value) in ["Receiver", "Model", "Maker", "Example"].iter().enumerate() {
            let start = 4 + i * 64;
            data[start..start + value.len()].copy_from_slice(value.as_bytes());
        }
        data[260..].copy_from_slice(&[8, 1, 1, 1, 2, 3]);
        let apple = decode(&data).unwrap();
        assert_eq!(
            apple.authentication().unwrap(),
            Authentication::PioneerWired
        );
        assert_eq!(apple.model, "Model");
        assert_eq!(apple.manufacturer, "Maker");
        assert_eq!(apple.serial, "Example");
        assert_eq!(apple.firmware, "8.1.1");
        assert_eq!(apple.hardware, "1.2.3");
        for (offset, value) in [(0, 0), (265, 10), (196, 0), (5, 10), (131, 255)] {
            let mut invalid = data;
            invalid[offset] = value;
            assert!(decode(&invalid).is_err());
        }
    }
}
