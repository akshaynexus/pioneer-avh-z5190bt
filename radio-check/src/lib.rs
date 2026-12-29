//! Shared, read-only sysfs helpers. A USB ID is an identification hint only.
//! Actual driver, AP and channel support must be queried on the running system.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub fn entries(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let rows = match fs::read_dir(dir) {
        Ok(rows) => rows,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    let mut result = rows
        .map(|row| row.map(|e| e.path()))
        .collect::<Result<Vec<_>, _>>()?;
    result.sort();
    Ok(result)
}

pub fn name(p: &Path) -> String {
    p.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

pub fn link(p: &Path) -> Option<String> {
    fs::read_link(p).ok().map(|p| name(&p))
}

pub fn id(node: &Path, key: &str) -> Option<String> {
    let text = fs::read_to_string(node.join(key)).ok()?;
    let value = text.trim();
    let value = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
        .unwrap_or(value);
    u16::from_str_radix(value, 16)
        .ok()
        .map(|n| format!("{n:04x}"))
}

/// The 4335 ID is shared by BCM4335 and BCM4339. Some cards use 4339.
pub fn broadcom_sdio(vendor: Option<&str>, device: Option<&str>) -> bool {
    vendor == Some("02d0") && matches!(device, Some("4335" | "4339"))
}

fn text_attr(node: &Path, key: &str) -> Option<String> {
    let text = fs::read_to_string(node.join(key)).ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_ascii_lowercase())
}

pub fn usb_wifi(node: &Path) -> Option<&'static str> {
    Some(
        match (
            id(node, "idVendor")?.as_str(),
            id(node, "idProduct")?.as_str(),
        ) {
            ("148f", "5572") => "RT5572",
            ("148f", "3572") => "RT3572",
            ("0bda", "8812") => "RTL8812AU",
            ("0bda", "c811" | "c820") => "RTL8821CU",
            ("0e8d" | "148f", "7610") => "MT7610U",
            ("0cf3", "9271") => "AR9271 (2.4 GHz only)",
            ("a69c", "8d80") => "AIC8800D80 (firmware loader)",
            ("a69c", "8d81" | "88dc") => "AIC8800D80 (Wi-Fi 6 2.4/5 GHz)",
            ("a69c", "5721" | "5723" | "5724") => "AIC8800 (mass storage; needs modeswitch)",
            ("1111", "1111")
                if text_attr(node, "manufacturer").is_some_and(|v| v.contains("aic"))
                    || text_attr(node, "product").is_some_and(|v| v.contains("88m80")) =>
            {
                "AIC8800D80 (88M80 mass storage; needs modeswitch)"
            }
            _ => return None,
        },
    )
}

pub fn bus(node: &Path) -> &'static str {
    // Some drivers expose the parent only via the wiphy.
    for path in ["device/subsystem", "phy80211/device/subsystem"] {
        match link(&node.join(path)).as_deref() {
            Some("usb") => return "usb",
            Some("sdio") => return "sdio",
            _ => (),
        }
    }
    "none"
}
