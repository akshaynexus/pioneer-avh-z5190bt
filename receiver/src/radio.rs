//! Select a dedicated, down cfg80211 interface for each authorized session.
//! Discovery is read-only. Only an explicit board profile permits driver startup.
use crate::{onboard, require, wifi::CHANNELS, Result};
use livi_setup_codecs::nl80211;
use radio_check::{bus, entries, name, usb_wifi};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RadioTransport {
    OnboardSdio,
    UsbWifi,
    #[serde(rename = "aic8800d80")]
    Aic8800D80,
    ExistingInterface,
}

pub use avh_state::wireless::WirelessState;
use WirelessState::*;

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct WirelessStatus {
    pub state: WirelessState,
    pub owner_pid: u32,
    pub configured: u8,
    pub platform: u8,
    pub error: u8,
    pub interface: Option<String>,
    pub bus: &'static str,
    pub mac: Option<String>,
    pub channel: u8,
    pub ssid: String,
    pub last_error: Option<String>,
}
impl WirelessStatus {
    pub fn new(ssid: &str, channel: u8) -> Self {
        Self {
            state: HardwareUnknown,
            owner_pid: std::process::id(),
            configured: 0,
            platform: 0,
            error: 0,
            interface: None,
            bus: "none",
            mac: None,
            channel,
            ssid: ssid.to_owned(),
            last_error: None,
        }
    }
    pub fn write(&self, path: &Path) -> io::Result<()> {
        // Readers always see a complete snapshot. Keep SSID and MAC owner-only.
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        let mut file = fs::OpenOptions::new()
            .write(true)
            .mode(0o600)
            .create_new(true)
            .open(&tmp)?;
        let result = (|| {
            serde_json::to_writer(&mut file, self)?;
            file.write_all(b"\n")?;
            fs::rename(&tmp, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }
    pub fn publish(&mut self, state: WirelessState, error: Option<String>) {
        self.state = state;
        if error.is_none() {
            self.error = 0;
        }
        self.last_error = error;
        let path = std::env::var_os("AVH_WIRELESS_STATUS")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/run/avh-wireless.status"));
        if let Err(e) = self.write(&path) {
            eprintln!("Cannot publish wireless status: {e}");
        }
    }
}

pub fn valid_interface(n: &str) -> bool {
    !n.is_empty()
        && n.len() < libc::IFNAMSIZ
        && n.as_bytes()[0].is_ascii_alphanumeric()
        && n.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RadioBackend {
    pub transport: RadioTransport,
    pub interface: String,
    pub mac: String,
    pub bus: &'static str,
    phy: String,
    index: u32,
}
impl RadioBackend {
    pub(crate) fn inspect(sys: &Path, iface: &str, transport: RadioTransport) -> Result<Self> {
        require(valid_interface(iface), "Invalid wireless interface name")?;
        let node = sys.join("class/net").join(iface);
        let bus = bus(&node);
        if bus == "sdio" || transport == RadioTransport::OnboardSdio {
            onboard::check_interface(sys, iface)?;
        }
        if matches!(
            transport,
            RadioTransport::UsbWifi | RadioTransport::Aic8800D80
        ) {
            require(bus == "usb", "Expected USB Wi-Fi")?;
        }
        if transport == RadioTransport::Aic8800D80 {
            // The AIC driver parents its netdev to the USB device. Most others
            // use a USB interface, whose parent holds the VID/PID. Only 8d81
            // is the running radio.
            let device = fs::canonicalize(node.join("device"))?;
            let parent = if device.join("idVendor").exists() {
                device.as_path()
            } else {
                device.parent().ok_or("Missing USB device")?
            };
            require(
                fs::read_to_string(parent.join("idVendor"))?.trim() == "a69c"
                    && fs::read_to_string(parent.join("idProduct"))?.trim() == "8d81",
                "Expected an active AIC8800D80 adapter",
            )?;
        }
        let phy = name(&fs::canonicalize(node.join("phy80211"))?);
        let index = fs::read_to_string(node.join("ifindex"))?.trim().parse()?;
        let mac = fs::read_to_string(node.join("address"))?.trim().to_owned();
        Ok(Self {
            transport,
            interface: iface.into(),
            mac,
            bus,
            phy,
            index,
        })
    }
    pub(crate) fn unchanged(&self, sys: &Path) -> bool {
        let node = sys.join("class/net").join(&self.interface);
        fs::read_to_string(node.join("ifindex")).is_ok_and(|v| v.trim().parse() == Ok(self.index))
            && fs::read_to_string(node.join("address")).is_ok_and(|v| v.trim() == self.mac)
            && fs::canonicalize(node.join("phy80211")).is_ok_and(|p| name(&p) == self.phy)
            && bus(&node) == self.bus
    }
    pub(crate) fn available(
        &self,
        sys: &Path,
        channel: u8,
        channels: &impl Fn(&str) -> std::result::Result<Vec<u32>, String>,
    ) -> Result<()> {
        require(
            CHANNELS.contains(&channel),
            "Choose a non-DFS 5 GHz channel",
        )?;
        let flags = fs::read_to_string(sys.join("class/net").join(&self.interface).join("flags"))?;
        require(
            u64::from_str_radix(flags.trim().trim_start_matches("0x"), 16)? & 1 == 0,
            "AP requires a dedicated, unused interface",
        )?;
        require(
            channels(&self.phy)?.contains(&u32::from(channel)),
            "Driver or regulatory domain disallows AP on the selected 5 GHz channel",
        )?;
        require(
            self.unchanged(sys),
            "Wireless interface removed or replaced",
        )?;
        Ok(())
    }
}

#[derive(Clone, Copy, Default)]
pub struct Selection<'a> {
    pub transport: Option<RadioTransport>,
    pub interface: Option<&'a str>,
    pub board_nvram: Option<&'a str>,
}
impl Selection<'_> {
    pub fn validate(self) -> Result<()> {
        if let Some(iface) = self.interface {
            require(valid_interface(iface), "Invalid wireless interface name")?;
        }
        if self.transport == Some(RadioTransport::ExistingInterface) {
            require(
                self.interface.is_some(),
                "existing_interface requires an interface",
            )?;
        }
        if let Some(digest) = self.board_nvram {
            onboard::validate_digest(digest)?;
        }
        Ok(())
    }
    pub fn select(self, status: &mut WirelessStatus, activate: bool) -> Result<RadioBackend> {
        self.find(Path::new("/"), status, activate, &nl80211::ap_channels)
    }
    fn find(
        self,
        root: &Path,
        status: &mut WirelessStatus,
        activate: bool,
        channels: &impl Fn(&str) -> std::result::Result<Vec<u32>, String>,
    ) -> Result<RadioBackend> {
        status.state = HardwareUnknown;
        status.bus = "none";
        status.interface = None;
        status.mac = None;
        status.last_error = None;
        self.validate()?;
        let sys = root.join("sys");
        let net = sys.join("class/net");
        require(net.is_dir(), "Cannot inspect network devices")?;
        let allow_sdio = !matches!(
            self.transport,
            Some(RadioTransport::UsbWifi | RadioTransport::Aic8800D80)
        );
        let allow_usb = self.transport != Some(RadioTransport::OnboardSdio);
        let onboard_seen = allow_sdio
            && entries(&sys.join("bus/sdio/devices"))?
                .iter()
                .any(|p| onboard::matches(p));
        let usb_seen = allow_usb
            && entries(&sys.join("bus/usb/devices"))?
                .iter()
                .any(|p| usb_wifi(p).is_some());
        let mut failure = None;
        // Prefer the onboard adapter. A failed profile can never authorize an SDIO interface.
        // A separately enumerated USB device needs no Broadcom calibration.
        if onboard_seen {
            if let Some(digest) = self.board_nvram {
                if let Err(e) = onboard::check_profile(root, digest) {
                    failure = Some((
                        CalibrationRequired,
                        "sdio",
                        format!("SDIO board qualification failed: {e}"),
                    ));
                } else if activate
                    && (self.interface.is_none()
                        || self.transport == Some(RadioTransport::OnboardSdio))
                {
                    if let Err(e) = onboard::initialize(&sys) {
                        failure = Some((DriverUnavailable, "sdio", e.to_string()));
                    }
                }
            }
        }
        let sdio_blocked = failure.is_some();
        let mut nodes = entries(&net)?;
        // Cache the key so a hot-unplug cannot change ordering during sorting.
        nodes.sort_by_cached_key(|n| bus(n) != "sdio");
        for node in nodes {
            let iface = name(&node);
            if self.interface.is_some_and(|n| n != iface)
                || !(node.join("phy80211").is_dir() || node.join("wireless").is_dir())
            {
                continue;
            }
            let kind = bus(&node);
            let transport = match kind {
                "sdio" if allow_sdio => RadioTransport::OnboardSdio,
                "usb" if allow_usb => RadioTransport::UsbWifi,
                "none" if self.transport == Some(RadioTransport::ExistingInterface) => {
                    RadioTransport::ExistingInterface
                }
                _ => continue,
            };
            if kind == "sdio" && (sdio_blocked || !onboard_seen) {
                continue;
            }
            let choice = self.transport.unwrap_or(transport);
            let result = RadioBackend::inspect(&sys, &iface, choice).and_then(|radio| {
                require(kind == radio.bus, "Radio bus changed during discovery")?;
                radio.available(&sys, status.channel, channels)?;
                Ok(radio)
            });
            match result {
                Ok(radio) => {
                    status.state = RadioDetected;
                    status.bus = radio.bus;
                    status.interface = Some(radio.interface.clone());
                    status.mac = Some(radio.mac.clone());
                    return Ok(radio);
                }
                Err(e) => {
                    failure.get_or_insert((DriverUnavailable, kind, format!("{iface}: {e}")));
                }
            }
        }
        let phy_seen = !entries(&sys.join("class/ieee80211"))?.is_empty();
        let (state, bus, error) = failure.unwrap_or_else(|| {
            if onboard_seen
                && self.board_nvram.is_none()
                && onboard::candidate(&sys).is_ok_and(|p| !p.join("driver").exists())
            {
                (
                    CalibrationRequired,
                    "sdio",
                    "BCM4335/4339 startup requires a qualified board profile".into(),
                )
            } else if onboard_seen || usb_seen || phy_seen {
                (
                    DriverUnavailable,
                    if onboard_seen {
                        "sdio"
                    } else if usb_seen {
                        "usb"
                    } else {
                        "none"
                    },
                    "No matching cfg80211 interface".into(),
                )
            } else {
                (
                    NoWifiDetected,
                    "none",
                    "No matching Wi-Fi hardware detected".into(),
                )
            }
        });
        status.state = state;
        status.bus = bus;
        Err(error.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    struct Fixture(PathBuf);
    impl Fixture {
        fn new(label: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("avh-radio-{}-{label}", std::process::id()));
            fs::create_dir(&root).unwrap();
            fs::create_dir_all(root.join("sys/class/net")).unwrap();
            Self(root)
        }
        fn add(&self, iface: &str, phy: &str, kind: &str, index: u32) -> PathBuf {
            let node = self.0.join("sys/class/net").join(iface);
            let physical = self.0.join("sys/class/ieee80211").join(phy);
            fs::create_dir_all(&physical).unwrap();
            fs::create_dir_all(node.join("device")).unwrap();
            symlink(
                self.0.join("sys/bus").join(kind),
                node.join("device/subsystem"),
            )
            .unwrap();
            symlink(physical, node.join("phy80211")).unwrap();
            fs::write(node.join("address"), "02:11:22:33:44:55\n").unwrap();
            fs::write(node.join("ifindex"), index.to_string()).unwrap();
            fs::write(node.join("flags"), "0x1002").unwrap();
            node
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
    #[test]
    fn packaged_adapter_does_not_take_over_another_usb_radio() {
        let f = Fixture::new("aic");
        let other = f.add("wlan0", "phy0", "usb", 1);
        fs::write(other.join("idVendor"), "0bda").unwrap();
        fs::write(other.join("idProduct"), "8d81").unwrap();
        let adapter = f.add("wlan1", "phy1", "usb", 2);
        fs::write(adapter.join("idVendor"), "a69c\n").unwrap();
        fs::write(adapter.join("idProduct"), "8d80\n").unwrap();
        let pick = Selection {
            transport: Some(RadioTransport::Aic8800D80),
            ..Default::default()
        };
        let mut status = WirelessStatus::new("AVH", 36);
        let available = |_: &str| Ok(vec![36]);
        assert!(pick.find(&f.0, &mut status, false, &available).is_err());
        fs::write(adapter.join("idProduct"), "8d81\n").unwrap();
        let selected = pick.find(&f.0, &mut status, false, &available).unwrap();
        assert_eq!(selected.interface, "wlan1");
        // The AIC driver links its netdev to the USB device itself.
        for name in ["idVendor", "idProduct"] {
            fs::rename(adapter.join(name), adapter.join("device").join(name)).unwrap();
        }
        let selected = pick.find(&f.0, &mut status, false, &available).unwrap();
        assert_eq!(selected.interface, "wlan1");
        fs::write(adapter.join("device/idProduct"), "8d80\n").unwrap();
        assert!(pick.find(&f.0, &mut status, false, &available).is_err());
        fs::write(adapter.join("device/idProduct"), "8d81\n").unwrap();
        fs::remove_dir_all(adapter).unwrap();
        assert!(pick.find(&f.0, &mut status, false, &available).is_err());
    }
    #[test]
    fn discovers_capable_usb_and_tracks_replug() {
        let f = Fixture::new("usb");
        f.add("wlan0", "phy0", "usb", 1);
        let node = f.add("wlx112233445566", "phy1", "usb", 2);
        let mut status = WirelessStatus::new("AVH", 36);
        let pick = Selection::default();
        let available = |phy: &str| Ok(if phy == "phy0" { vec![1, 6] } else { vec![36] });
        let radio = pick.find(&f.0, &mut status, false, &available).unwrap();
        assert_eq!(radio.interface, "wlx112233445566");
        assert_eq!(radio.transport, RadioTransport::UsbWifi);
        assert_eq!(status.state, RadioDetected);
        assert_eq!(status.bus, "usb");
        assert_eq!(status.mac.as_deref(), Some("02:11:22:33:44:55"));
        let sys = f.0.join("sys");
        assert!(radio.unchanged(&sys));
        fs::remove_dir_all(node).unwrap();
        assert!(!radio.unchanged(&sys));
        assert!(pick.find(&f.0, &mut status, false, &available).is_err());
        assert_eq!(status.state, DriverUnavailable);
        assert!(status.interface.is_none() && status.mac.is_none());
        f.add("wlx112233445566", "phy1", "usb", 3);
        assert!(!radio.unchanged(&sys));
        let next = pick.find(&f.0, &mut status, false, &available).unwrap();
        assert_eq!(next.index, 3);
        assert!(next.unchanged(&sys));
    }
    #[test]
    fn existing_interface_must_be_explicit_down_and_ap_capable() {
        let f = Fixture::new("existing");
        let nic = f.add("wlan1", "phy3", "platform", 4);
        let mut status = WirelessStatus::new("AVH", 149);
        let mut pick = Selection {
            transport: Some(RadioTransport::ExistingInterface),
            ..Selection::default()
        };
        for invalid in [
            None,
            Some("../wlan0"),
            Some("-i"),
            Some("bad\nname"),
            Some("1234567890123456"),
        ] {
            pick.interface = invalid;
            assert!(pick.validate().is_err());
        }
        pick.interface = Some("wlan1");
        assert!(pick
            .find(&f.0, &mut status, false, &|_| Err("station only".into()))
            .is_err());
        let available = |_: &str| Ok(vec![149]);
        assert_eq!(
            pick.find(&f.0, &mut status, false, &available)
                .unwrap()
                .transport,
            RadioTransport::ExistingInterface
        );
        fs::write(nic.join("flags"), "0x1003").unwrap();
        assert!(pick.find(&f.0, &mut status, false, &available).is_err());
        pick.transport = Some(RadioTransport::UsbWifi);
        fs::write(nic.join("flags"), "0").unwrap();
        assert!(pick.find(&f.0, &mut status, false, &available).is_err());
    }
    #[test]
    fn distinguishes_absence_unbound_usb_and_unqualified_sdio() {
        let f = Fixture::new("failures");
        let mut status = WirelessStatus::new("AVH", 36);
        let available = |_: &str| Ok(vec![36]);
        let mut pick = Selection::default();
        assert!(pick.find(&f.0, &mut status, false, &available).is_err());
        assert_eq!(status.state, NoWifiDetected);
        let usb = f.0.join("sys/bus/usb/devices/1-1");
        fs::create_dir_all(&usb).unwrap();
        fs::write(usb.join("idVendor"), "1111").unwrap();
        fs::write(usb.join("idProduct"), "1111").unwrap();
        fs::write(usb.join("manufacturer"), "AIC").unwrap();
        fs::write(usb.join("product"), "88M80").unwrap();
        assert!(pick.find(&f.0, &mut status, false, &available).is_err());
        assert_eq!((status.state, status.bus), (DriverUnavailable, "usb"));
        fs::write(usb.join("idVendor"), "a69c").unwrap();
        fs::write(usb.join("idProduct"), "8d80").unwrap();
        assert!(pick.find(&f.0, &mut status, false, &available).is_err());
        assert_eq!((status.state, status.bus), (DriverUnavailable, "usb"));
        fs::write(usb.join("idVendor"), "148f").unwrap();
        fs::write(usb.join("idProduct"), "5572").unwrap();
        assert!(pick.find(&f.0, &mut status, false, &available).is_err());
        assert_eq!((status.state, status.bus), (DriverUnavailable, "usb"));
        for n in 1..=2 {
            let node = f.0.join(format!("sys/bus/sdio/devices/mmc0:0001:{n}"));
            fs::create_dir_all(&node).unwrap();
            fs::write(node.join("vendor"), "02d0").unwrap();
            fs::write(node.join("device"), "4335").unwrap();
        }
        assert!(pick.find(&f.0, &mut status, false, &available).is_err());
        assert_eq!(status.state, CalibrationRequired);
        f.add("wlan1", "phy1", "sdio", 3);
        pick.interface = Some("wlan1");
        pick.transport = Some(RadioTransport::ExistingInterface);
        pick.board_nvram = Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
        assert!(pick.find(&f.0, &mut status, false, &available).is_err());
        assert_eq!(status.state, CalibrationRequired);
        f.add("wlan2", "phy2", "usb", 4);
        assert_eq!(
            Selection::default()
                .find(&f.0, &mut status, false, &available)
                .unwrap()
                .interface,
            "wlan2"
        );
    }
    #[test]
    fn status_replaces_atomically_without_network_credentials() {
        let f = Fixture::new("status");
        let output = f.0.join("avh-wireless.status");
        let mut status = WirelessStatus::new("AVH", 36);
        status.write(&output).unwrap();
        status.state = Disconnected;
        status.last_error = Some("udhcpd stopped".into());
        status.write(&output).unwrap();
        let row: serde_json::Value = serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
        assert_eq!(row["state"], "Disconnected");
        let report = avh_state::wireless::Report::decode(&fs::read(&output).unwrap()).unwrap();
        assert_eq!(report.state, avh_state::wireless::ENDED);
        assert_eq!(row["last_error"], "udhcpd stopped");
        assert_eq!(row["bus"], "none");
        assert_eq!(row["channel"], 36);
        assert!(row.get("key").is_none() && row.get("psk").is_none());
        assert_eq!(
            fs::metadata(&output).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}
