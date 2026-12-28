//! Read-only local hardware inventory, also usable with a saved sysfs subset.
//! Does not scan networks, change radio state, read MACs or start projection.
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

fn entries(dir: &Path) -> io::Result<Vec<PathBuf>> {
    if !dir.try_exists()? {
        return Ok(vec![]);
    }
    let mut result = fs::read_dir(dir)?
        .map(|row| row.map(|e| e.path()))
        .collect::<Result<Vec<_>, _>>()?;
    result.sort();
    Ok(result)
}
fn name(p: &Path) -> String {
    p.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
fn driver(node: &Path) -> String {
    fs::read_link(node.join("driver"))
        .map(|p| name(&p))
        .unwrap_or_else(|_| "unknown".to_owned())
}
fn id(node: &Path, key: &str) -> String {
    fs::read_to_string(node.join(key))
        .ok()
        .and_then(|s| {
            let val = s.trim().trim_start_matches("0x");
            u16::from_str_radix(val, 16)
                .ok()
                .map(|id| format!("{id:04x}"))
        })
        .unwrap_or_else(|| "????".to_owned())
}
#[derive(Debug, Default)]
struct Board {
    sdio: Vec<String>,
    phys: Vec<String>,
    interfaces: Vec<String>,
    candidate: bool,
}
fn inspect(sys: &Path) -> io::Result<Board> {
    if !sys.is_dir() || !(sys.join("class").is_dir() || sys.join("bus").is_dir()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a sysfs root containing class/ or bus/",
        ));
    }
    let mut board = Board::default();
    for node in entries(&sys.join("bus/sdio/devices"))? {
        let vendor = id(&node, "vendor");
        let device = id(&node, "device");
        // Broadcom shares the 0x4335 SDIO ID across parts. It is not unique to BCM4339.
        board.candidate |= vendor == "02d0" && device == "4335";
        board.sdio.push(format!(
            "{} {vendor}:{device} driver={}",
            name(&node),
            driver(&node)
        ));
    }
    for phy in entries(&sys.join("class/ieee80211"))? {
        board.phys.push(format!(
            "{} driver={}",
            name(&phy),
            driver(&phy.join("device"))
        ));
    }
    for iface in entries(&sys.join("class/net"))? {
        if iface.join("wireless").is_dir() || iface.join("phy80211").is_dir() {
            board.interfaces.push(format!(
                "{} driver={}",
                name(&iface),
                driver(&iface.join("device"))
            ));
        }
    }
    Ok(board)
}
fn main() -> io::Result<()> {
    let Some(root) = env::args_os().nth(1) else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "usage: radio-check <path to sysfs root or snapshot>",
        ));
    };
    let board = inspect(Path::new(&root))?;
    println!("Scope: {}", Path::new(&root).display());
    for (label, values) in [
        ("SDIO devices", &board.sdio),
        ("802.11 PHYs", &board.phys),
        ("Wireless interfaces", &board.interfaces),
    ] {
        println!(
            "{label}: {}",
            if values.is_empty() {
                "none observed".into()
            } else {
                values.join(", ")
            }
        );
    }
    println!("Broadcom 02d0:4335 candidate: {}", board.candidate);
    println!("Access point support, antenna, CarPlay and Android Auto sessions remain unverified.");
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixture() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures");
        let s = inspect(&root.join("sample-sysfs")).unwrap();
        assert!(s.candidate);
        assert_eq!(s.phys.len(), 1);
        assert_eq!(s.interfaces.len(), 1);
        let empty = inspect(&root.join("empty-sysfs")).unwrap();
        assert!(!empty.candidate);
        assert!(empty.phys.is_empty() && empty.interfaces.is_empty());
        assert!(inspect(&root.join("missing")).is_err());
    }
}
