//! Read-only comparison of vendor updates. No donor program is ever executed,
//! mounted, linked, or copied into the AVH-Z5190BT filesystem.
use crate::{
    check,
    inspect::{self, ROOTFS},
    run, sha, Result,
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Read},
    path::Path,
    process::{Command, Stdio},
};
const Z9190: &str = "firmware/reference-only/AVH-Z9190BT-1.01.zip";
const Z6350: &str = "firmware/reference-only/DMH-Z6350BT-3.06.reference";
const DA77: &str = "firmware/reference-only/SPH-DA77DAB-1.1.08.zip";
const TERMS: &[&str] = &[
    "WifiPipeTransport",
    "AAP_TRANSPORT_TYPE_WIFI",
    "wifi_discovery",
    "WifiInfoResponse",
    "WifiStartRequest",
    "WifiConnectStatus",
    "setWifiApConnectedSts",
    "sendCarplayWifiData",
    "doCarplayWifiConnect",
    "startWirelessCPAction",
    "wlan0",
    "libusb_bulk_transfer",
    "libbinder.so",
    "liblog.so",
    "libaapusb.so",
    "libc.so.6",
];
fn archive(file: &str, expected: &str) -> Result<Value> {
    let data = fs::read(file)?;
    check(expected == sha(&data), "Reference hash mismatch")?;
    Ok(json!({"file":file,"bytes":data.len(),"sha256":expected}))
}
fn unzip(file: &str, name: &str) -> Result<Vec<u8>> {
    run(Command::new("unzip").args(["-p", file, name]))
}
fn records(bytes: &[u8]) -> impl Iterator<Item = &str> {
    bytes
        .split(|b| !(32..=126).contains(b))
        .filter(|s| s.len() >= 4)
        .filter_map(|v| std::str::from_utf8(v).ok())
}
fn summary(bytes: &[u8]) -> Value {
    let mut found = BTreeMap::new();
    for text in records(bytes) {
        for key in TERMS {
            if text.contains(key) {
                found.insert(key, true);
            }
        }
    }
    json!({"sha256":sha(bytes),"bytes":bytes.len(),"markers":found.keys().collect::<Vec<_>>()})
}
fn system(tmp: &Path) -> Result<()> {
    let mut src = Command::new("unzip")
        .args(["-p", Z9190, "AVH18/PLATFORM/PJ180PLT.PRG"])
        .stdout(Stdio::piped())
        .spawn()?;
    let mut data = src.stdout.take().ok_or("Missing ZIP pipe")?;
    let mut prefix = [0; 512];
    data.read_exact(&mut prefix)?;
    let sparse = tmp.join("platform.sparse");
    let mut file = File::create(&sparse)?;
    let size = io::copy(&mut data, &mut file)?;
    drop(file);
    check(
        src.wait()?.success() && size == 372374844,
        "Unexpected 9190 system partition",
    )?;
    let mut magic = [0; 4];
    File::open(&sparse)?.read_exact(&mut magic)?;
    check(
        magic == 0xed26ff3au32.to_le_bytes(),
        "Expected Android sparse image",
    )?;
    run(Command::new("simg2img")
        .current_dir(tmp)
        .args(["platform.sparse", "platform.ext4"]))?;
    Ok(())
}
fn compare(tmp: &Path) -> Result<Value> {
    let z = archive(
        Z9190,
        "12d1a891fc7e2334b1db35eedcf5a3b654f6cdfa00de4d8c828ba8a26bdfe3bb",
    )?;
    let dmh = archive(
        Z6350,
        "ff54c23f0de20a6e82e94a8390aea19f0a1919fd59633ef58a50a03e72ce33fe",
    )?;
    let da = archive(
        DA77,
        "ee9be5e5a893dd176f0dfed58cc8376f0062ba5b19542e998e47e20131007d6d",
    )?;
    let mut prefix = [0; 48];
    File::open(Z6350)?.read_exact(&mut prefix)?;
    check(
        &prefix[..4] == b"20MD" && prefix[20..].starts_with(b"DMH-Z6350BT\0"),
        "DMH header mismatch",
    )?;
    let cust = unzip(DA77, "SPH-DA77DAB/update/CUST_PIO.BIN")?;
    check(
        records(&cust).any(|v| v.contains("GEMINI"))
            && records(&cust).any(|v| v.contains("PIO_WS02_1.1.08")),
        "Wrong SPH update",
    )?;
    drop(cust);
    check(
        unzip(Z9190, "AVH18/BOOT/PJ180BOT.PRG")?.get(512..520) == Some(b"ANDROID!"),
        "Wrong boot header",
    )?;
    system(tmp)?;
    let read = |path: &str| -> Result<Vec<u8>> {
        let dat = run(Command::new("debugfs").current_dir(tmp).args([
            "-R",
            &format!("cat /{path}"),
            "platform.ext4",
        ]))?;
        check(
            !dat.is_empty(),
            "Expected a file in the Android reference image",
        )?;
        Ok(dat)
    };
    let props = String::from_utf8(read("build.prop")?)?;
    let keys = [
        "ro.build.version.release",
        "ro.build.version.sdk",
        "ro.product.model",
        "ro.product.name",
        "ro.board.platform",
    ];
    let props: BTreeMap<_, _> = props
        .lines()
        .filter_map(|l| l.split_once('='))
        .filter(|(k, _)| keys.contains(k))
        .collect();
    let driver = read("lib/modules/bcmdhd.ko")?;
    let vermagic = records(&driver)
        .find(|s| s.starts_with("vermagic="))
        .ok_or("Missing driver ID")?;
    let radio = read("etc/wifi/firmware/fw_bcmdhd_hu.bin")?;
    let id = records(&radio)
        .find(|s| s.contains("4359b1-roml/sdio-"))
        .ok_or("Missing SDIO ID")?;
    let nvram = String::from_utf8(read("etc/wifi/firmware/nvram.txt")?)?;
    let hostap = String::from_utf8(read("etc/wifi/etc/hostapd.conf")?)?;
    let mut android = BTreeMap::new();
    for name in [
        "lib/libaapsink.so",
        "lib/libaapserver.so",
        "lib/libiosmgr.so",
        "lib/libairplay.so",
    ] {
        android.insert(name, summary(&read(name)?));
    }
    let mut gerdac = BTreeMap::new();
    for name in [
        "usr/bin/funcmng",
        "usr/bin/bluetooth",
        "usr/lib/libbt_stack.so",
        "usr/bin/aap_manager",
        "usr/lib/libaapsink.so",
        "usr/lib/libiPodiAP2_dio.so",
        "usr/lib/libAirPlay.so",
        "usr/bin/airplayclient",
    ] {
        gerdac.insert(name, summary(&inspect::squash(&["-cat", ROOTFS, name])?));
    }
    let aa = "WifiPipeTransport";
    let has = |info: &Value, key: &str| {
        info["markers"]
            .as_array()
            .is_some_and(|items| items.iter().any(|v| v == key))
    };
    check(
        has(&android["lib/libaapsink.so"], aa)
            && !has(&gerdac["usr/lib/libaapsink.so"], aa)
            && has(&android["lib/libiosmgr.so"], "startWirelessCPAction")
            && has(&gerdac["usr/lib/libaapsink.so"], "libusb_bulk_transfer"),
        "Reference comparison changed",
    )?;
    Ok(json!({
       "scope":"Version-pinned reference images. Markers are case-sensitive printable substrings, not proof of presence or absence in hardware.",
       "candidate_terms":TERMS,
       "AVH-Z5190BT":{"source":"https://pioneer-india.in/download-center/259/av-receivers-firmware-update-ver-811/",
          "version":"8.11","sha256":crate::SHA,"kernel":"3.14.19","platform":"panasonic,gerdac-hwe","components":gerdac},
       "AVH-Z9190BT":{"source":"https://pioneer-india.in/download-center/250/firmware-update-for-avh-z9190bt/",
          "version":"1.01","archive":z,"vendor_checksum_note":"Navi.md5 names a different ZIP. Local SHA-256 pins the retrieved bytes only.",
          "boot_payload":"ANDROID! at byte 512","system_payload":"sparse ext4 at byte 512","system_properties":props,
          "driver":{"path":"lib/modules/bcmdhd.ko","sha256":sha(&driver),"vermagic":vermagic.trim()},
          "firmware":{"path":"etc/wifi/firmware/fw_bcmdhd_hu.bin","sha256":sha(&radio),"id":id},
          "board":nvram.lines().filter(|s|s.contains("BCM89359")||s.starts_with("boardtype=")||s.starts_with("devid=")).collect::<Vec<_>>(),
          "ap_template":hostap.lines().filter(|s|s.starts_with("interface=")||s.starts_with("driver=")).map(str::trim).collect::<Vec<_>>(),
          "components":android},
       "DMH-Z6350BT":{"source":"https://pioneer-india.in/download-center/firmwares/dmh-z6350bt/","version":"3.06",
          "archive":dmh,"header":"20MD","model_offset":20,"scope":"header only"},
       "SPH-DA77DAB":{"source":"https://pioneer-car.eu/sph-da77dab/sph-da77dab","archive":da,"version_marker":"PIO_WS02_1.1.08",
          "container_marker":"GEMINI","scope":"container only","checksum_note":"The bundled CUST_PIO.md5 did not match a whole-file digest."},
       "copied_donor_components":[],"interchangeable_images":false
    }))
}
pub fn report() -> Result<()> {
    let data = crate::checked_image()?;
    inspect::analyze(&data)?;
    let path = std::path::PathBuf::from(format!("out/reference-{}", std::process::id()));
    fs::create_dir_all("out")?;
    fs::create_dir(&path)?;
    let report = compare(&path);
    fs::remove_dir_all(path)?;
    fs::write(
        "analysis/pioneer-wireless.json",
        serde_json::to_string_pretty(&report?)? + "\n",
    )?;
    println!("Compared the 8.11 library set against the AVH-Z9190BT and two other vendor containers. No donor files imported.");
    Ok(())
}
