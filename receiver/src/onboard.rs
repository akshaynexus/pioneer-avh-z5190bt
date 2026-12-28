//! SDIO-only radio startup. The OS must already power the module, expose it on
//! the internal bus and supply a kernel-matched driver. No GPIO guesses, USB
//! Wi-Fi fallback, automatic loading of laboratory modules or RF overrides.
use super::{require, Result};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};
const RADIO: &str = "/lib/firmware/brcm/brcmfmac4339-sdio.bin";
const NVRAM: &str = "/lib/firmware/brcm/brcmfmac4339-sdio.txt";
const RADIO_SHA: &str = "35f3487c4f289b6277119e22a9d7dd89c4cc608d9dbdc810859cf6d09d72c679";
const SAMPLE_SHA: &str = "e3845b723c44b71dd53e3020dbe16728439ef1362da89da85f2fa2f431e53300";
fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn parse_id(s: &str) -> Option<u16> {
    u16::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok()
}
fn matches(node: &Path) -> bool {
    let id = |field: &str| {
        fs::read_to_string(node.join(field))
            .ok()
            .and_then(|v| parse_id(&v))
    };
    id("vendor") == Some(0x02d0) && id("device") == Some(0x4335)
}
fn candidate(sys: &Path) -> Result<PathBuf> {
    // BCM4335 and BCM4339 use the same SDIO ID. Require the two functions on
    // exactly one card. Chip detection and firmware selection belong to the driver.
    let dir = sys.join("bus/sdio/devices");
    require(dir.is_dir(), "No SDIO bus is exposed on this board")?;
    let mut card = None;
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(key) = name.to_str().and_then(|s| s.strip_suffix(":1")) else {
            continue;
        };
        if matches(&entry.path()) && matches(&dir.join(format!("{key}:2"))) {
            require(card.is_none(), "Multiple candidate SDIO cards")?;
            card = Some(entry.path());
        }
    }
    card.ok_or_else(|| "No internal Broadcom SDIO pair 02d0:4335 was enumerated".into())
}
fn attached(sys: &Path) -> Result<()> {
    let selected = candidate(sys)?;
    let nic = sys.join("class/net/wlan0");
    let endpoint = fs::canonicalize(nic.join("device"))?;
    let first = fs::canonicalize(selected)?;
    require(
        first.parent() == endpoint.parent() && matches(&endpoint),
        "wlan0 is not the selected onboard SDIO card",
    )?;
    require(
        fs::canonicalize(endpoint.join("subsystem"))? == fs::canonicalize(sys.join("bus/sdio"))?,
        "Wireless projection requires the internal SDIO bus",
    )?;
    let driver = fs::canonicalize(endpoint.join("driver"))?;
    require(
        matches!(
            driver.file_name().and_then(|n| n.to_str()),
            Some("brcmfmac" | "brcmfmac_sdio" | "bcmdhd")
        ),
        "Unsupported internal Broadcom driver",
    )?;
    require(
        nic.join("phy80211").is_dir(),
        "SDIO driver did not expose an nl80211 radio",
    )?;
    Ok(())
}
fn calibration(bytes: &[u8], expected: &str) -> Result<()> {
    require(
        (32..=65536).contains(&bytes.len()) && digest(bytes) == expected,
        "SDIO calibration does not match the board profile",
    )?;
    let text = std::str::from_utf8(bytes)?;
    require(
        expected != SAMPLE_SHA && !text.to_ascii_lowercase().contains("sample nvram"),
        "Unqualified sample Wi-Fi calibration",
    )?;
    for field in ["boardtype", "devid", "sromrev", "aa5g"] {
        let value = text
            .lines()
            .filter_map(|line| line.split('#').next()?.trim().split_once('='))
            .find(|(key, _)| *key == field)
            .and_then(|(_, v)| parse_id(v));
        require(
            value.is_some_and(|v| v != 0),
            "Missing board or 5 GHz calibration parameters",
        )?;
    }
    Ok(())
}
pub fn validate_digest(id: &str) -> Result<()> {
    require(
        id.len() == 64
            && id
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            && id != SAMPLE_SHA,
        "Expected the SHA-256 of the board-qualified SDIO calibration",
    )?;
    Ok(())
}
fn load(module: &str) -> Result<()> {
    // Only the system's own indexed, installed modules may be used. A failed
    // modprobe is final. No fallback insmod or overrides of version checks.
    require(
        Command::new("/sbin/modprobe")
            .arg(module)
            .status()?
            .success(),
        "Platform module load failed",
    )?;
    Ok(())
}
pub fn prepare(board_nvram: Option<&str>) -> Result<()> {
    let sys = Path::new("/sys");
    let primary = candidate(sys)?;
    let wlan = sys.join("class/net/wlan0");
    if let Some(expected) = board_nvram {
        validate_digest(expected)?;
        let compatible = fs::read("/proc/device-tree/compatible")?;
        require(
            compatible
                .split(|&v| v == 0)
                .any(|s| s == b"panasonic,gerdac-hwe"),
            "Unexpected receiver platform",
        )?;
        require(
            digest(&fs::read(RADIO)?) == RADIO_SHA,
            "Expected Pioneer 8.11 radio firmware",
        )?;
        calibration(&fs::read(NVRAM)?, expected)?;
        if !wlan.exists() && !primary.join("driver").exists() {
            load("brcmfmac")?;
        }
        for _ in 0..100 {
            if wlan.join("phy80211").exists() {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
    attached(sys)
}
pub fn local_bridge() -> Result<()> {
    // Only a virtual controller is required for USB-only AAP library builds.
    let ready = || {
        ["vhci_hcd", "vhci_hcd.0"].iter().any(|name| {
            Path::new("/sys/devices/platform")
                .join(name)
                .join("attach")
                .exists()
        })
    };
    if !ready() {
        load("vhci-hcd")?;
    }
    require(ready(), "Local Android Auto controller unavailable")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refuses_the_sample() {
        assert!(validate_digest(SAMPLE_SHA).is_err());
        let bytes = b"# Sample NVRAM\nboardtype=11\nsromrev=11\naa5g=1\ndevid=0x123";
        assert!(calibration(bytes, &digest(bytes)).is_err());
        let marker = b"boardtype=11\nsromrev=11\naa5g=1\ndevid=0x123";
        assert!(calibration(marker, &digest(marker)).is_ok());
        assert!(calibration(marker, &digest(bytes)).is_err());
    }
    #[test]
    fn internal_sdio_only() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("avh-onboard-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let dev = root.join("devices/mmc0/card");
        let bus = root.join("bus/sdio");
        let wlan = root.join("class/net/wlan0");
        for dir in [
            wlan.join("phy80211"),
            bus.join("devices"),
            bus.join("drivers/brcmfmac"),
            root.join("bus/usb"),
        ] {
            fs::create_dir_all(dir).unwrap();
        }
        for n in 1..=2 {
            let name = format!("mmc0:0001:{n}");
            let p = dev.join(&name);
            fs::create_dir_all(&p).unwrap();
            fs::write(p.join("vendor"), "0x02d0\n").unwrap();
            fs::write(p.join("device"), "0x4335\n").unwrap();
            symlink(&p, bus.join("devices").join(name)).unwrap();
            symlink(bus.join("drivers/brcmfmac"), p.join("driver")).unwrap();
            symlink(&bus, p.join("subsystem")).unwrap();
        }
        let p = dev.join("mmc0:0001:2");
        symlink(&p, wlan.join("device")).unwrap();
        assert!(attached(&root).is_ok());
        fs::remove_file(p.join("subsystem")).unwrap();
        symlink(root.join("bus/usb"), p.join("subsystem")).unwrap();
        assert!(attached(&root).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
