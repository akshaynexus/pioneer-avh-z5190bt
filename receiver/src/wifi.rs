//! One private, dedicated 5 GHz access point. No Internet forwarding. No
//! changes to an already configured interface, regulatory domain or RF power.
use super::{
    radio::{RadioBackend, RadioTransport},
    require, Result,
};
use livi_setup_codecs::nl80211;
use std::{
    fs::{self, File},
    io::{Read, Write},
    net::{Ipv4Addr, Ipv6Addr},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::Duration,
};
pub const IP: &str = "192.168.50.1";
pub const IFACE: &str = "wlan0";
pub const CHANNELS: [u8; 9] = [36, 40, 44, 48, 149, 153, 157, 161, 165];

/// Deliberately lacks Debug and serialization. Do not put credentials in logs,
/// arguments or settings exports.
pub struct Network {
    pub ssid: String,
    pub bssid: String,
    pub channel: u8,
    pub(crate) key: String,
}
impl Network {
    fn create(ssid: &str, bssid: &str, channel: u8) -> Result<Self> {
        require(
            ssid.len() >= 3
                && ssid.len() <= 32
                && ssid
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b" ._-".contains(&b)),
            "Invalid access point name",
        )?;
        require(
            CHANNELS.contains(&channel),
            "Choose a non-DFS 5 GHz channel",
        )?;
        require(
            bssid.len() == 17
                && bssid
                    .split(':')
                    .all(|part| part.len() == 2 && u8::from_str_radix(part, 16).is_ok()),
            "Invalid Wi-Fi address",
        )?;
        let mut bytes = [0u8; 16];
        File::open("/dev/urandom")?.read_exact(&mut bytes)?;
        let key = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        Ok(Self {
            ssid: ssid.into(),
            bssid: bssid.into(),
            channel,
            key,
        })
    }
    pub fn frequency(&self) -> u32 {
        5000 + 5 * self.channel as u32
    }
    /// Pass only on the authenticated accessory control session.
    pub fn apple_configuration(&self) -> Vec<u8> {
        use livi_setup_codecs::{messages::wifi::*, CsmMessage};
        AccessoryWiFiConfigurationInformation {
            ssid: Some(self.ssid.clone()),
            passphrase: Some(self.key.clone()),
            security_type: SecurityType::WpaWpa2,
            channel: self.channel,
        }
        .encode()
    }
    fn configuration(&self, dir: &str) -> String {
        format!("ctrl_interface={dir}\nnetwork={{\nssid=\"{}\"\nmode=2\nfrequency={}\nkey_mgmt=WPA-PSK\nproto=RSN\npairwise=CCMP\ngroup=CCMP\npsk=\"{}\"\n}}\n",
            self.ssid,self.frequency(),self.key)
    }
}

fn private(path: &Path, data: &str) -> Result<()> {
    let mut f = File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    f.write_all(data.as_bytes())?;
    Ok(())
}
fn ifconfig(interface: &str, args: &[&str]) -> Result<()> {
    require(
        Command::new("/sbin/ifconfig")
            .arg(interface)
            .args(args)
            .status()?
            .success(),
        "Cannot configure dedicated Wi-Fi interface",
    )?;
    Ok(())
}
pub fn link_local(interface: &str) -> Result<Ipv6Addr> {
    for line in fs::read_to_string("/proc/net/if_inet6")?.lines() {
        let v: Vec<_> = line.split_ascii_whitespace().collect();
        if v.len() == 6
            && v[5] == interface
            && v[3] == "20"
            && v[0].len() == 32
            && u32::from_str_radix(v[4], 16)? & 0x48 == 0
        {
            let addr = Ipv6Addr::from(u128::from_str_radix(v[0], 16)?);
            if addr.is_unicast_link_local() {
                return Ok(addr);
            }
        }
    }
    Err("No usable IPv6 link-local address".into())
}
fn program(setting: &str, default: &str) -> Result<Command> {
    let path = std::env::var_os(setting)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(default));
    require(
        path.is_absolute(),
        "AP helper requires an absolute executable path",
    )?;
    Ok(Command::new(path))
}

fn process_running(child: &mut Option<Child>, name: &str) -> Result<()> {
    if let Some(code) = child.as_mut().ok_or("Missing AP process")?.try_wait()? {
        return Err(
            format!("{name} exited unexpectedly ({code}). Check funcmng and helper paths").into(),
        );
    }
    Ok(())
}

pub struct AccessPoint {
    radio: RadioBackend,
    pub network: Network,
    root: PathBuf,
    wpa: Option<Child>,
    dhcp: Option<Child>,
    raised: bool,
}
impl AccessPoint {
    pub fn start(ssid: &str, channel: u8) -> Result<Self> {
        let radio =
            RadioBackend::inspect(Path::new("/sys"), IFACE, RadioTransport::ExistingInterface)?;
        Self::start_on(radio, ssid, channel)
    }
    pub fn interface(&self) -> &str {
        &self.radio.interface
    }
    pub fn start_on(radio: RadioBackend, ssid: &str, channel: u8) -> Result<Self> {
        radio.available(Path::new("/sys"), channel, &nl80211::ap_channels)?;
        let network = Network::create(ssid, &radio.mac, channel)?;
        require(
            fs::read_to_string("/proc/sys/net/ipv4/ip_forward")?.trim() == "0",
            "Use a private receiver with packet forwarding disabled",
        )?;
        let root = PathBuf::from(format!("/tmp/avh-ap-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&root)?;
        let mut ap = Self {
            radio,
            network,
            root,
            wpa: None,
            dhcp: None,
            raised: false,
        };
        ap.activate()?;
        Ok(ap)
    }
    fn activate(&mut self) -> Result<()> {
        let iface = &self.radio.interface;
        let ctrl = self.root.join("control");
        fs::create_dir(&ctrl)?;
        let config = self.root.join("access.conf");
        private(
            &config,
            &self
                .network
                .configuration(ctrl.to_str().ok_or("Invalid AP path")?),
        )?;
        self.wpa = Some(
            program("AVH_WPA_SUPPLICANT", "/usr/sbin/wpa_supplicant")?
                .args(["-Dnl80211", "-i", iface, "-c"])
                .arg(&config)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?,
        );
        self.raised = true;
        let mut ok = false;
        let mode = format!("freq={}", self.network.frequency());
        let id = format!("ssid={}", self.network.ssid);
        for _ in 0..120 {
            self.check_device()?;
            process_running(&mut self.wpa, "wpa_supplicant")?;
            let status = program("AVH_WPA_CLI", "/usr/sbin/wpa_cli")?
                .arg("-p")
                .arg(&ctrl)
                .args(["-i", iface, "status"])
                .output()?;
            let text = String::from_utf8_lossy(&status.stdout);
            if status.status.success()
                && [
                    "wpa_state=COMPLETED",
                    "mode=AP",
                    "pairwise_cipher=CCMP",
                    "key_mgmt=WPA2-PSK",
                    &mode,
                    &id,
                ]
                .iter()
                .all(|item| text.lines().any(|s| s == *item))
            {
                ok = true;
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        require(ok, "Access point did not enter the requested secure mode")?;
        fs::remove_file(config)?;
        self.check_device()?;
        ifconfig(iface, &[IP, "netmask", "255.255.255.0", "up"])?;
        let conf = self.root.join("lease.conf");
        let path = self.root.display();
        private(&self.root.join("leases"), "")?;
        private(&conf,&format!("start 192.168.50.2\nend 192.168.50.15\nmax_leases 14\ninterface {iface}\nlease_file {path}/leases\npidfile {path}/udhcpd.pid\noption subnet 255.255.255.0\noption lease 3600\n"))?;
        self.dhcp = Some(
            program("AVH_UDHCPD", "/usr/sbin/udhcpd")?
                .arg("-f")
                .arg(conf)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?,
        );
        thread::sleep(Duration::from_millis(120));
        self.healthy()
    }
    fn check_device(&self) -> Result<()> {
        require(
            self.radio.unchanged(Path::new("/sys")),
            "Wireless interface removed or replaced",
        )?;
        Ok(())
    }
    pub fn healthy(&mut self) -> Result<()> {
        self.check_device()?;
        process_running(&mut self.wpa, "wpa_supplicant")?;
        process_running(&mut self.dhcp, "udhcpd")
    }
    /// IPv4 DHCP can be ready before the kernel completes IPv6 address
    /// validation, especially when CarPlay follows an Android disconnect.
    pub fn wait_link_local(&mut self) -> Result<Ipv6Addr> {
        for _ in 0..40 {
            self.healthy()?;
            if let Ok(addr) = link_local(self.interface()) {
                return Ok(addr);
            }
            thread::sleep(Duration::from_millis(100));
        }
        self.healthy()?;
        link_local(self.interface())
    }
    /// First active session has exclusive use of this freshly provisioned AP.
    pub fn accepts(peer: Ipv4Addr) -> bool {
        let v = peer.octets();
        v[..3] == [192, 168, 50] && (2..=15).contains(&v[3])
    }
}
impl Drop for AccessPoint {
    fn drop(&mut self) {
        for child in [&mut self.dhcp, &mut self.wpa].into_iter().flatten() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if self.raised && self.check_device().is_ok() {
            let _ = ifconfig(self.interface(), &["0.0.0.0", "down"]);
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn killed_helper_is_reported_by_name() {
        let mut child = Command::new("/bin/sleep").arg("10").spawn().unwrap();
        child.kill().unwrap();
        child.wait().unwrap();
        let error = process_running(&mut Some(child), "udhcpd")
            .unwrap_err()
            .to_string();
        assert!(error.contains("udhcpd") && error.contains("funcmng"));
    }
    #[test]
    fn config_is_bounded_and_per_session() {
        let mac = "02:00:00:00:00:01";
        let a = Network::create("Receiver", mac, 149).unwrap();
        let b = Network::create("Receiver", mac, 149).unwrap();
        assert!(a.key != b.key && a.key.len() == 32);
        assert!(a.configuration("/tmp/avh").contains("frequency=5745\n"));
        assert!(Network::create("bad\nssid", mac, 36).is_err());
        assert!(Network::create("Receiver", mac, 56).is_err());
        assert!(AccessPoint::accepts(Ipv4Addr::new(192, 168, 50, 2)));
        assert!(!AccessPoint::accepts(Ipv4Addr::new(10, 0, 0, 2)));
    }
}
