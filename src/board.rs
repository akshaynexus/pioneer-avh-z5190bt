//! Read selected hardware descriptions and detect evidence of wireless bring-up.
//! A generic device tree or shared firmware blob cannot identify populated chips.
use crate::{
    check,
    inspect::{self, ROOTFS},
    Result,
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs};
pub(crate) const FDT: usize = 0x225ea00;
pub const ROOT_BUDGET: usize = 20 * 1024 * 1024;
fn int(b: &[u8], i: usize) -> Result<usize> {
    Ok(u32::from_be_bytes(b.get(i..i + 4).ok_or("Short FDT word")?.try_into()?) as usize)
}
fn string(b: &[u8], i: usize) -> Result<&str> {
    let rest = b.get(i..).ok_or("Bad string offset")?;
    let n = rest
        .iter()
        .position(|x| *x == 0)
        .ok_or("Missing terminator")?;
    Ok(std::str::from_utf8(&rest[..n])?)
}
fn describe(d: &[u8]) -> Result<Value> {
    check(
        int(d, 0)? == 0xd00dfeed && int(d, 4)? == d.len(),
        "FDT dimensions changed",
    )?;
    let start = int(d, 8)?;
    let names = int(d, 12)?;
    let bytes = d
        .get(start..start + int(d, 36)?)
        .ok_or("Invalid FDT structure")?;
    let labels = d
        .get(names..names + int(d, 32)?)
        .ok_or("Invalid FDT names")?;
    let mut here = Vec::new();
    let mut nodes = BTreeMap::new();
    let mut devices = BTreeMap::new();
    let mut properties = BTreeMap::new();
    let mut p = 0;
    loop {
        let token = int(bytes, p)?;
        p += 4;
        match token {
            1 => {
                let node = string(bytes, p)?;
                p = (p + node.len() + 1).next_multiple_of(4);
                here.push(node);
            }
            2 => {
                let name = here.join("/");
                if let Some(props) = properties.remove(&name) {
                    let props: BTreeMap<&str, &[u8]> = props;
                    if let Some(data) = props.get("compatible") {
                        devices.insert(
                            if name.is_empty() {
                                "/".to_string()
                            } else {
                                name.clone()
                            },
                            string(data, 0)?,
                        );
                    }
                    if here.last().is_some_and(|s| s.starts_with("partition@")) {
                        let label =
                            string(props.get("label").ok_or("Missing partition label")?, 0)?;
                        let reg = props.get("reg").ok_or("Missing partition bounds")?;
                        check(reg.len() == 8, "Partition has unexpected address cells")?;
                        nodes.insert(label,json!({"node":name,"offset_bytes":int(reg,0)?,"size_bytes":int(reg,4)?}));
                    }
                }
                here.pop().ok_or("Extra end node")?;
            }
            3 => {
                let n = int(bytes, p)?;
                let label = string(labels, int(bytes, p + 4)?)?;
                p += 8;
                let value = bytes.get(p..p + n).ok_or("Truncated FDT value")?;
                p = (p + n).next_multiple_of(4);
                properties
                    .entry(here.join("/"))
                    .or_insert_with(BTreeMap::new)
                    .insert(label, value);
            }
            4 => (),
            9 => break,
            _ => return Err("Bad FDT token".into()),
        }
    }
    check(
        here.is_empty()
            && nodes
                .get("rootfs")
                .is_some_and(|s| s["size_bytes"] == ROOT_BUDGET),
        "FDT partition check",
    )?;
    Ok(json!({"file_offset":format!("{FDT:#x}"),"compatible":devices,"partitions":nodes}))
}

fn read(path: &str) -> Result<Vec<u8>> {
    inspect::squash(&["-cat", ROOTFS, path])
}
fn lines(bytes: &[u8]) -> impl Iterator<Item = &str> {
    bytes
        .split(|&b| !(32..127).contains(&b))
        .filter_map(|b| std::str::from_utf8(b).ok())
        .filter(|s| s.len() > 4)
}
fn clues(path: &str, terms: &[&str]) -> Result<Vec<String>> {
    let b = read(path)?;
    Ok(lines(&b)
        .filter(|s| {
            let lower = s.to_ascii_lowercase();
            terms.iter().any(|t| lower.contains(t))
        })
        .map(|s| s.to_string())
        .collect())
}
pub fn analyze(data: &[u8]) -> Result<()> {
    let end = FDT + int(data, FDT + 4)?;
    let tree = describe(&data[FDT..end])?;
    let fw = read("lib/firmware/bcm4339_sta.bin")?;
    let fw_id = lines(&fw)
        .find(|x| x.contains("4339a0-roml/sdio"))
        .ok_or("Firmware name")?;
    let settings = read("lib/firmware/bcm4339.txt")?;
    let config: Vec<_> = std::str::from_utf8(&settings)?
        .lines()
        .filter(|l| {
            [
                "## bcm",
                "# Sample",
                "boardtype=",
                "aa2g=",
                "aa5g=",
                "devid=",
            ]
            .iter()
            .any(|prefix| l.starts_with(prefix))
        })
        .collect();
    let driver = fs::read("drivers/reference/brcmfmac.ko")?;
    let symbols: Vec<_> = lines(&driver)
        .filter(|s| {
            s.starts_with("alias=sdio:c*v02D0d4335")
                || s.starts_with("firmware=brcm/brcmfmac4339-sdio")
                || matches!(*s, "__wl_band_5ghz_a" | "brcmf_cfg80211_start_ap")
        })
        .collect();
    check(
        symbols.len() >= 5,
        "Candidate is missing the expected SDIO ID, AP method or firmware name",
    )?;
    let manager = clues(
        "usr/bin/funcmng",
        &[
            "wpa_supplicant",
            "udhcpd",
            "carplay ncm",
            "usb0/optimistic_dad",
            "libusb_class_wireless",
        ],
    )?;
    let bt = clues("etc/bluetooth/bt_vendor.conf", &["fwpatchfile", "uartport"])?;
    let spp = clues(
        "usr/bin/bluetooth",
        &[
            "/tmp/btsppsock",
            "btsppactiveserverreq",
            "avh-main_sppserver",
            "sppcom",
            "btcmsppauthoriseres",
        ],
    )?;
    let iap = clues("usr/lib/libiauth-i2c.so", &["/dev/i2c-"])?;
    let mut spp_route = BTreeMap::new();
    for file in [
        "usr/bin/ea_dispatcher_proc",
        "usr/lib/libiAP_cpuif_ea.so",
        "usr/bin/AVModule_iAP",
        "usr/lib/libiap_middleware_dio.so",
        "usr/lib/libbt_stack.so",
    ] {
        spp_route.insert(
            file,
            clues(
                file,
                &[
                    "/tmp/btsppsock",
                    "/tmp/iapsocket2",
                    "iapnotifybtportnum",
                    "bluetoothtransportcomponent",
                    "ipodbtlib_setportname",
                    "openpty",
                    "sppport0",
                    "sppcom",
                    "spp_port_create_symlink",
                    "wifitransport",
                    "wirelesscarplay",
                ],
            )?,
        );
    }
    let wireless_services = crate::services::report(&data[..0x1f01900])?;
    let aap = clues(
        "usr/lib/libaapsink.so",
        &[
            "enableusbport",
            "not support undefined usb",
            "not support multiple usb",
            "usb1 port is enabled",
            "usb2 port is enabled",
            "libusb_bulk_transfer",
        ],
    )?;
    let mut starts = BTreeMap::new();
    for name in [
        "etc/init.d/rcS",
        "etc/init.d/S40network",
        "etc/init.d/S70autostart",
        "etc/network/interfaces",
    ] {
        starts.insert(
            name,
            clues(
                name,
                &[
                    "wlan",
                    "hostapd",
                    "wpa_supplicant",
                    "brcmfmac",
                    "bcmdhd",
                    "wifi",
                    "iwconfig",
                    "wifictrl",
                ],
            )?,
        );
    }
    let report = json!({"device_tree":tree,
       "stock":{"bt_selection":bt,"spp_services":spp,"iap_accessory_and_spp_literals":spp_route,"i2c_path_literals":iap,"service_ids":wireless_services,
        "wireless_terms_in_startup":starts,"function_manager_literals":manager,
        "android_auto_transport":aap,"bcm4339_filename":"lib/firmware/bcm4339_sta.bin","bcm4339_id":fw_id,
        "radio_sha256":crate::sha(&fw),"sample_nvram_sha256":crate::sha(&settings),
        "bcm4339_config_non_identifying":config},
       "reference_only":{"driver_markers":symbols,"stock_bin_or_calibration_compatible":null,
        "driver_loaded":false,"ap_working":null,"physical_wlan_present":null,"wireless_projection_tested":false}});
    fs::write(
        "analysis/board.json",
        serde_json::to_string_pretty(&report)? + "\n",
    )?;
    Ok(())
}
#[cfg(test)]
mod tests {
    #[test]
    fn rejects_short_fdt() {
        for bytes in [&[][..], &[0xd0, 0x0d, 0xfe, 0xed][..], &[0, 0, 0, 1][..]] {
            assert!(super::describe(bytes).is_err())
        }
    }
}
