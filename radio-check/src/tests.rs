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

use std::os::unix::fs::{symlink, PermissionsExt};

struct Fixture(PathBuf);
impl Fixture {
    fn new(label: &str) -> Self {
        let root = env::temp_dir().join(format!("radio-check-{}-{label}", std::process::id()));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
    fn put(&self, path: &str, contents: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    fn inspect(&self) -> Board {
        inspect(&self.0.join("sys")).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn controllers_radios_and_missing_attributes() {
    let f = Fixture::new("inventory");
    for path in [
        "sys/devices/platform/SDIF1",
        "sys/bus/platform/devices/SDIF0",
        "sys/class/mmc_host/mmc0",
        "sys/bus/usb/devices/1-2:1.0",
        "sys/class/net/wlx112233445566/wireless",
        "sys/class/ieee80211/phy2",
        "sys/class/net/eth0",
    ] {
        fs::create_dir_all(f.0.join(path)).unwrap();
    }
    for (path, value) in [
        ("sys/bus/sdio/devices/mmc0:0001:1/vendor", "0x02D0"),
        ("sys/bus/sdio/devices/mmc0:0001:1/device", "4335"),
        ("sys/bus/sdio/devices/mmc0:0001:1/class", "0x07"),
        ("sys/bus/sdio/devices/mmc0:0001:2/vendor", "oops"),
        ("sys/bus/usb/devices/usb1/busnum", "1"),
        ("sys/bus/usb/devices/1-2/devnum", "4"),
        ("sys/bus/usb/devices/1-2/idVendor", "148F"),
        ("sys/bus/usb/devices/1-2/idProduct", "5572"),
        ("sys/bus/usb/devices/1-2/bDeviceClass", "00"),
        ("sys/bus/usb/devices/1-2/product", "test \"wifi\"\n"),
        ("sys/class/net/wlx112233445566/address", "11:22:33:44:55:66"),
        ("sys/class/net/wlx112233445566/operstate", "up"),
        ("sys/class/rfkill/rfkill1/type", "wlan"),
        ("sys/class/rfkill/rfkill1/hard", "1"),
        (
            "proc/modules",
            "cfg80211 1\nbluetooth 3\nsnd_pcm 0\nother 1\nmmc_core 4\nisc 1\nrt2800usb 1\n",
        ),
        ("proc/version", "Linux version 3.14.19 (private@builder)"),
    ] {
        f.put(path, value);
    }
    let usb = f.0.join("sys/bus/usb");
    let endpoint = usb.join("devices/1-2:1.0");
    symlink(&usb, endpoint.join("subsystem")).unwrap();
    symlink("drivers/rt2800usb", endpoint.join("driver")).unwrap();
    symlink(&endpoint, f.0.join("sys/class/net/wlx112233445566/device")).unwrap();
    symlink(&endpoint, f.0.join("sys/class/ieee80211/phy2/device")).unwrap();
    symlink(
        "drivers/brcmfmac",
        f.0.join("sys/bus/sdio/devices/mmc0:0001:1/driver"),
    )
    .unwrap();
    let s = f.inspect();
    assert_eq!(s.kernel_release.as_deref(), Some("3.14.19"));
    assert_eq!(s.modules.len(), 6);
    assert_eq!(
        (s.platform.len(), s.mmc_hosts.len(), s.sdio.len()),
        (2, 1, 2)
    );
    assert_eq!(s.sdio[0]["driver"], "brcmfmac");
    assert_eq!(s.sdio[0]["class"], "0007");
    assert!(s.candidate && s.sdio[1]["vendor"].is_null());
    assert_eq!(s.usb.len(), 2);
    assert_eq!(s.usb[0]["interfaces"][0]["driver"], "rt2800usb");
    assert_eq!(s.usb[0]["wifi_candidate"], "RT5572");
    assert_eq!(s.usb[1]["busnum"], 1);
    assert_eq!(s.usb[1]["host"], true);
    assert_eq!(s.interfaces.len(), 1);
    assert_eq!(s.interfaces[0]["bus"], "usb");
    assert_eq!(s.phys[0]["bus"], "usb");
    assert_eq!(s.rfkill[0]["hard"], "1");
    assert_eq!(s.interfaces[0]["operstate"], "up");
    assert_eq!(s.interfaces[0]["mac"], "11:22:33:44:55:66");
    let out = f.0.join("out");
    f.put("out/factory.log", "original");
    s.export(&out).unwrap();
    let path = out.join("radio-check.json");
    let data = fs::read_to_string(&path).unwrap();
    assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
    for secret in [
        "112233445566",
        "11:22:33:44:55:66",
        "private@builder",
        "test",
    ] {
        assert!(!data.contains(secret));
    }
    assert!(data.contains("RT5572"));
    assert_eq!(
        s.export(&out).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read_to_string(path).unwrap(), data);
    assert_eq!(
        fs::read_to_string(out.join("factory.log")).unwrap(),
        "original"
    );
}

#[test]
fn bluetooth_is_evidence_only() {
    let f = Fixture::new("bt");
    f.put("sys/class/bluetooth/hci0/state", "up");
    f.put("sys/class/bluetooth/hci0:1/state", "ignored");
    f.put(
        "etc/bluetooth/bt_vendor.conf",
        "UartPort = /dev/ttySM0\nFwPatchFile=/etc/bluetooth/bt_patch.hcd\nPIN=secret",
    );
    f.put("dev/ttySM0", "");
    assert_eq!(
        f.inspect().bluetooth["patch_status"],
        "missing or unreadable"
    );
    f.put("etc/bluetooth/bt_patch.hcd", "bytes");
    let bt = f.inspect().bluetooth;
    assert_eq!(bt["hci"].as_array().unwrap().len(), 1);
    assert_eq!(bt["patch_bytes"], 5);
    assert_eq!(bt["patch_status"], "present");
    assert_eq!(bt["ttySM0"], true);
    assert!(bt["patch_loaded"].is_null());
    assert!(!bt.to_string().contains("secret"));
}

#[test]
fn usb_id_is_only_a_hint() {
    let f = Fixture::new("ids");
    for (vendor, device, chip) in [
        ("148f", "3572", "RT3572"),
        ("0bda", "8812", "RTL8812AU"),
        ("0bda", "c811", "RTL8821CU"),
        ("0e8d", "7610", "MT7610U"),
        ("0cf3", "9271", "AR9271 (2.4 GHz only)"),
        ("a69c", "8d80", "AIC8800D80 (firmware loader)"),
        ("a69c", "8d81", "AIC8800D80 (Wi-Fi 6 2.4/5 GHz)"),
        ("a69c", "88dc", "AIC8800D80 (Wi-Fi 6 2.4/5 GHz)"),
        ("a69c", "5721", "AIC8800 (mass storage; needs modeswitch)"),
    ] {
        f.put("idVendor", vendor);
        f.put("idProduct", device);
        assert_eq!(usb_wifi(&f.0), Some(chip));
    }
    // Generic 1111:1111 requires AIC/88M80 identity strings to avoid false positives.
    f.put("idVendor", "1111");
    f.put("idProduct", "1111");
    assert_eq!(usb_wifi(&f.0), None);
    f.put("manufacturer", "AIC");
    f.put("product", "88M80");
    assert_eq!(
        usb_wifi(&f.0),
        Some("AIC8800D80 (88M80 mass storage; needs modeswitch)")
    );
    f.put("idVendor", "ffff");
    assert_eq!(usb_wifi(&f.0), None);
}
