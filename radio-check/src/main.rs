//! Read-only hardware inventory. Only --export-dir creates a file.
use radio_check::{bus, entries, id, link, name, usb_wifi};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    env, fs,
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Component, Path, PathBuf},
};

fn attr(node: &Path, field: &str) -> Option<String> {
    let text = fs::read_to_string(node.join(field)).ok()?;
    let value: String = text
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(160)
        .collect();
    (!value.is_empty()).then_some(value)
}
fn driver(node: &Path) -> Option<String> {
    link(&node.join("driver"))
}
#[derive(Debug, Default, Serialize)]
struct Board {
    kernel_release: Option<String>,
    modules: Vec<String>,
    mmc_hosts: Vec<Value>,
    platform: Vec<Value>,
    sdio: Vec<Value>,
    usb: Vec<Value>,
    phys: Vec<Value>,
    interfaces: Vec<Value>,
    rfkill: Vec<Value>,
    bluetooth: Value,
    candidate: bool,
}
fn bluetooth(root: &Path, sys: &Path) -> io::Result<Value> {
    let dir = root.join("etc/bluetooth");
    let config = fs::read_to_string(dir.join("bt_vendor.conf")).ok();
    let setting = |key: &str| {
        config.as_deref()?.lines().find_map(|line| {
            let (k, v) = line.split('#').next()?.split_once('=')?;
            let v = v.trim().trim_matches('"');
            (k.trim().eq_ignore_ascii_case(key) && !v.is_empty()).then_some(v)
        })
    };
    let patch = setting("FwPatchFile").map(Path::new);
    let patch_bytes = patch.and_then(|p| {
        let path = if p.is_absolute() {
            root.join(p.strip_prefix("/").ok()?)
        } else {
            dir.join(p)
        };
        if path.components().any(|c| matches!(c, Component::ParentDir)) {
            return None;
        }
        fs::metadata(path)
            .ok()
            .filter(|m| m.is_file())
            .map(|m| m.len())
    });
    let hci: Vec<_> = entries(&sys.join("class/bluetooth"))?
        .iter()
        .filter(|p| {
            name(p)
                .strip_prefix("hci")
                .is_some_and(|s| s.parse::<u32>().is_ok())
        })
        .map(|p| json!({"name":name(p),"state":attr(p,"state"),"driver":driver(&p.join("device"))}))
        .collect();
    Ok(json!({
        "vendor_config":config.is_some(),"uart":setting("UartPort"),
        "ttySM0":root.join("dev/ttySM0").exists(),"hci":hci,
        "patch":patch.map(name),"patch_bytes":patch_bytes,
        "patch_status":match (patch,patch_bytes) {
            (None,_)=>"unconfigured",(_,Some(1..))=>"present",(_,Some(0))=>"empty",_=>"missing or unreadable"
        },
        "patch_loaded":null
    }))
}
fn relevant(module: &str) -> bool {
    let m = module.to_ascii_lowercase();
    [
        "wifi",
        "wlan",
        "80211",
        "brcm",
        "bcmdhd",
        "ath",
        "rt2",
        "rt3",
        "rt5",
        "rtl",
        "rtw",
        "8812",
        "8821",
        "8800",
        "aic",
        "mt76",
        "usb",
        "hci",
        "mmc",
        "sdio",
        "sdif",
        "sdhci",
        "bluetooth",
        "bt",
        "rfkill",
        "rfcomm",
        "isc",
        "pcm",
    ]
    .iter()
    .any(|key| m.contains(key))
}
fn inspect(sys: &Path) -> io::Result<Board> {
    if !sys.is_dir() || !(sys.join("class").is_dir() || sys.join("bus").is_dir()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a sysfs root containing class/ or bus/",
        ));
    }
    // A saved sysfs subset must never inherit the running host's /proc or /etc.
    let root = sys.parent().unwrap_or(sys);
    let proc = root.join("proc");
    let mut board = Board {
        kernel_release: attr(&proc, "version").and_then(|v| {
            v.strip_prefix("Linux version ")?
                .split_whitespace()
                .next()
                .map(str::to_owned)
        }),
        modules: fs::read_to_string(proc.join("modules"))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.split_whitespace().next())
            .filter(|m| relevant(m))
            .map(str::to_owned)
            .collect(),
        bluetooth: bluetooth(root, sys)?,
        ..Board::default()
    };
    for node in entries(&sys.join("class/mmc_host"))? {
        let parent = node.join("device");
        board
            .mmc_hosts
            .push(json!({"name":name(&node),"controller":link(&parent),"driver":driver(&parent)}));
    }
    for dir in ["bus/platform/devices", "devices/platform"] {
        for node in entries(&sys.join(dir))? {
            let label = name(&node);
            let drv = driver(&node);
            let desc = format!("{} {}", label, drv.as_deref().unwrap_or("")).to_ascii_lowercase();
            if [
                "sdif", "mmc", "sdhci", "ehci", "ohci", "vhci", "xhci", "usb",
            ]
            .iter()
            .any(|k| desc.contains(k))
                && !board.platform.iter().any(|v| v["name"] == label)
            {
                board.platform.push(json!({"name":label,"driver":drv}));
            }
        }
    }
    for node in entries(&sys.join("bus/sdio/devices"))? {
        let vendor = id(&node, "vendor");
        let device = id(&node, "device");
        // BCM4335 and BCM4339 share the 4335 ID. The chip remains unconfirmed.
        board.candidate |= radio_check::broadcom_sdio(vendor.as_deref(), device.as_deref());
        board.sdio.push(json!({"name":name(&node),"vendor":vendor,"device":device,"class":id(&node,"class"),"driver":driver(&node)}));
    }
    let usb = sys.join("bus/usb/devices");
    let nodes = entries(&usb)?;
    for node in &nodes {
        let label = name(node);
        if label.contains(':') {
            continue;
        }
        let host = label.starts_with("usb");
        // Root hub interface names use the bus prefix, e.g. usb1 -> 1-0:1.0.
        let prefix = match label.strip_prefix("usb") {
            Some(number) => format!("{number}-0:"),
            None => format!("{label}:"),
        };
        let interfaces: Vec<_> = nodes
            .iter()
            .filter(|p| name(p).starts_with(&prefix))
            .map(|p| json!({"name":name(p),"driver":driver(p),"class":id(p,"bInterfaceClass")}))
            .collect();
        let controller = fs::canonicalize(node)
            .ok()
            .and_then(|p| p.parent().map(name))
            .filter(|n| n != "devices");
        board.usb.push(json!({
            "name":label,"host":host,"controller":if host {controller} else {None},
            "busnum":attr(node,"busnum").and_then(|n|n.parse::<u16>().ok()),
            "devnum":attr(node,"devnum").and_then(|n|n.parse::<u16>().ok()),
            "idVendor":id(node,"idVendor"),"idProduct":id(node,"idProduct"),
            "bDeviceClass":id(node,"bDeviceClass"),"product":attr(node,"product"),
            "manufacturer":attr(node,"manufacturer"),"driver":driver(node),
            "interfaces":interfaces,"wifi_candidate":usb_wifi(node)
        }));
    }
    for phy in entries(&sys.join("class/ieee80211"))? {
        board.phys.push(json!({"name":name(&phy),"bus":bus(&phy),"driver":driver(&phy.join("device")),"mac":attr(&phy,"macaddress")}));
    }
    for iface in entries(&sys.join("class/net"))? {
        if iface.join("wireless").is_dir() || iface.join("phy80211").is_dir() {
            board.interfaces.push(json!({"name":name(&iface),"bus":bus(&iface),"driver":driver(&iface.join("device")),
                "phy":link(&iface.join("phy80211")),"mac":attr(&iface,"address"),"operstate":attr(&iface,"operstate")}));
        }
    }
    for node in entries(&sys.join("class/rfkill"))? {
        board.rfkill.push(
            json!({"id":name(&node),"name":attr(&node,"name"),"type":attr(&node,"type"),
          "state":attr(&node,"state"),"soft":attr(&node,"soft"),"hard":attr(&node,"hard")}),
        );
    }
    Ok(board)
}
impl Board {
    fn summary(&self) {
        println!(
            "Kernel release: {}",
            self.kernel_release.as_deref().unwrap_or("unknown")
        );
        println!("Relevant modules: {}", self.modules.join(", "));
        for (label, values) in [
            ("MMC hosts", self.mmc_hosts.as_slice()),
            ("Platform controllers", &self.platform),
            ("SDIO devices", &self.sdio),
            ("USB hosts and devices", &self.usb),
            ("802.11 PHYs", &self.phys),
            ("Wireless interfaces", &self.interfaces),
            ("RF kill", &self.rfkill),
            ("Bluetooth", std::slice::from_ref(&self.bluetooth)),
        ] {
            println!(
                "{label}: {}",
                if values.is_empty() {
                    "none observed".to_owned()
                } else {
                    values.len().to_string()
                }
            );
            for row in values {
                if let Some(fields) = row.as_object() {
                    print!("  ");
                    for (key, v) in fields.iter().filter(|(_, v)| !v.is_null()) {
                        if let Some(s) = v.as_str() {
                            print!("{key}={} ", s.escape_default())
                        } else {
                            print!("{key}={v} ")
                        }
                    }
                    println!();
                }
            }
        }
        println!("Broadcom SDIO candidate (BCM4335/4339): {}", self.candidate);
        println!("Device IDs do not verify driver support, AP capability or projection.");
    }
    fn export(&self, dir: &Path) -> io::Result<()> {
        // Do not include MAC-derived interface names, free-form USB strings,
        // Bluetooth settings, raw configuration, serial numbers or factory logs.
        let mut data = serde_json::to_value(self)?;
        for (group, fields) in [
            ("interfaces", &["mac", "name"][..]),
            ("phys", &["mac"]),
            ("usb", &["manufacturer", "product"]),
            ("rfkill", &["name"]),
        ] {
            if let Some(rows) = data[group].as_array_mut() {
                for row in rows {
                    for key in fields {
                        row[*key] = Value::Null;
                    }
                }
            }
        }
        data["bluetooth"]["uart"] = Value::Null;
        data["bluetooth"]["patch"] = Value::Null;
        fs::create_dir_all(dir)?;
        let mut out = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(dir.join("radio-check.json"))?;
        serde_json::to_writer_pretty(&mut out, &data)?;
        out.write_all(b"\n")
    }
}
const USAGE: &str =
    "Usage: radio-check [--json] [--export-dir DIRECTORY] [SYSFS_ROOT | --root FILESYSTEM_ROOT]";
fn main() -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    let mut json = false;
    let mut export = None;
    let mut sys: Option<PathBuf> = None;
    let invalid = || io::Error::new(io::ErrorKind::InvalidInput, USAGE);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--json") => json = true,
            Some("--help" | "-h") => {
                println!("{USAGE}");
                return Ok(());
            }
            Some("--export-dir") if export.is_none() => {
                export = Some(PathBuf::from(args.next().ok_or_else(invalid)?))
            }
            Some("--root") if sys.is_none() => {
                sys = Some(PathBuf::from(args.next().ok_or_else(invalid)?).join("sys"))
            }
            Some(s) if s.starts_with('-') => return Err(invalid()),
            _ if sys.is_none() => sys = Some(arg.into()),
            _ => return Err(invalid()),
        }
    }
    let sys = sys.unwrap_or_else(|| PathBuf::from("/sys"));
    let board = inspect(&sys)?;
    if let Some(dir) = export {
        board.export(&dir)?;
    }
    if json {
        println!("{}", serde_json::to_string(&board)?);
    } else {
        println!("Scope: {}", sys.display());
        board.summary();
    }
    Ok(())
}
#[cfg(test)]
mod tests;
