//! Stock 8.11 only. All offsets are raw file offsets unless explicitly named ELF.
use crate::{check, run, sha, Result};
use avh_controls::{DUTY, HZ};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    process::Command,
};

pub const ROOTFS: &str = "analysis/resources/rootfs.squashfs";
const SQ: usize = crate::package::ROOT;
const LZOP: usize = 0x1f04614;
const LZOP_HEADER: &[u8] = b"\x89LZO\0\r\n\x1a\n";
const BIAS: usize = 0x20100000 - 0x1a00;
pub fn word(data: &[u8], i: usize) -> usize {
    u32::from_le_bytes(data[i..i + 4].try_into().unwrap()) as usize
}
pub fn half(data: &[u8], i: usize) -> usize {
    u16::from_le_bytes(data[i..i + 2].try_into().unwrap()) as usize
}
fn be(data: &[u8], i: usize) -> usize {
    u32::from_be_bytes(data[i..i + 4].try_into().unwrap()) as usize
}
fn cstr(data: &[u8], i: usize) -> &str {
    let rest = &data[i..];
    let len = rest.iter().position(|&x| x == 0).unwrap_or(rest.len());
    std::str::from_utf8(&rest[..len]).unwrap_or("")
}
#[link(name = "lzo2")]
extern "C" {
    fn lzo1x_decompress_safe(
        input: *const u8,
        n: usize,
        out: *mut u8,
        size: *mut usize,
        mem: *mut u8,
    ) -> i32;
}
/// Check the inner headers against the known India component slots. A short
/// compression signature anywhere in the kernel can match ordinary data.
pub(crate) fn boot_sizes(data: &[u8]) -> Result<(usize, usize)> {
    use crate::{board::FDT, package::ZIMAGE};
    check(data.len() >= SQ, "Truncated Linux boot components")?;
    let z = &data[ZIMAGE..FDT];
    let size = word(z, 0x2c).checked_sub(word(z, 0x28));
    check(
        word(z, 0x24) == 0x016f2818 && size == Some(z.len()),
        "ARM zImage header disagrees with component table",
    )?;
    check(
        data[LZOP..FDT].starts_with(LZOP_HEADER),
        "Expected the stock LZO kernel payload",
    )?;
    let fdt_len = be(data, FDT + 4);
    check(
        be(data, FDT) == 0xd00dfeed && (40..=SQ - FDT).contains(&fdt_len),
        "Device tree header disagrees with component table",
    )?;
    Ok((z.len(), fdt_len))
}

pub(crate) fn kernel(data: &[u8]) -> Result<Vec<u8>> {
    boot_sizes(data)?;
    let mut p = LZOP;
    p += 38;
    let mut k = Vec::with_capacity(6225768);
    while be(data, p) > 0 {
        let (size, packed, checksum) = (be(data, p), be(data, p + 4), be(data, p + 8));
        p += 12;
        check(
            packed > 0 && packed <= size && size <= 262144,
            "Invalid block",
        )?;
        let block = &data[p..p + packed];
        let start = k.len();
        if size == packed {
            k.extend_from_slice(block)
        } else {
            k.resize(start + size, 0);
            let mut count = size;
            // SAFETY: disjoint live buffers of exactly the indicated lengths. LZO's
            // bounds-checked decoder takes no work memory for decompression.
            let status = unsafe {
                lzo1x_decompress_safe(
                    block.as_ptr(),
                    packed,
                    k[start..].as_mut_ptr(),
                    &mut count,
                    std::ptr::null_mut(),
                )
            };
            check(status == 0 && count == size, "Kernel decompression failed")?;
        }
        let (mut a, mut b) = (1usize, 0usize);
        for &byte in &k[start..] {
            a = (a + byte as usize) % 65521;
            b = (b + a) % 65521;
        }
        check((b << 16) + a == checksum, "Kernel block check failed")?;
        p += packed;
    }
    check(
        sha(&k) == "6d860716b2c902fb57602b41706d247da892de866803eb72eddf9298fc4b3fc2",
        "Kernel mismatch",
    )?;
    Ok(k)
}
pub fn squash(args: &[&str]) -> Result<Vec<u8>> {
    run(Command::new("tools/bin/unsquashfs").args(args))
}
fn read(name: &str) -> Result<Vec<u8>> {
    squash(&["-cat", ROOTFS, name])
}
fn module_tag(data: &[u8]) -> Result<&str> {
    data.split(|&x| x == 0)
        .filter_map(|x| std::str::from_utf8(x).ok())
        .find_map(|s| s.strip_prefix("vermagic="))
        .ok_or_else(|| "No module tag".into())
}
fn audit(k: &[u8]) -> Result<serde_json::Value> {
    // Linux 3.14 ARM kernel_symbol entries are absolute (address,name) word pairs.
    let mut exports = BTreeMap::new();
    for p in (0x546d48..0x551b18).step_by(8) {
        let value = word(k, p);
        let nameptr = word(k, p + 4)
            .checked_sub(0xc0008000)
            .ok_or("Bad export pointer")?;
        check(
            (0x551b18..k.len()).contains(&nameptr),
            "Outside symbol string region",
        )?;
        let name = cstr(k, nameptr);
        check(
            !name.is_empty() && name.bytes().all(|x| x.is_ascii_graphic()),
            "Bad export",
        )?;
        exports.insert(name, value);
    }
    let tag = module_tag(&read("lib/modules/3.14.19/extra/vpu.ko")?)?.to_owned();
    let dir = Path::new("drivers/reference");
    let mut imports = BTreeSet::new();
    let supplied = fs::read_to_string(dir.join("Module.symvers"))?;
    let companion: BTreeSet<_> = supplied
        .lines()
        .filter_map(|l| l.split_whitespace().nth(1))
        .collect();
    let usb_symbols = fs::read_to_string(dir.join("usbip.symvers"))?;
    let local_usb: BTreeSet<_> = usb_symbols
        .lines()
        .filter_map(|l| l.split_whitespace().nth(1))
        .collect();
    let mut tags = BTreeMap::new();
    let mut wireless = BTreeSet::new();
    let mut usb = BTreeSet::new();
    for name in ["brcmfmac.ko", "brcmutil.ko", "usbip-core.ko", "vhci-hcd.ko"] {
        let path = dir.join(name);
        let data = fs::read(&path)?;
        let version = module_tag(&data)?;
        tags.insert(name, version.to_string());
        let undefined = String::from_utf8(run(Command::new("nm").arg("-u").arg(path))?)?;
        for line in undefined.lines() {
            if let Some(s) = line.trim().strip_prefix("U ") {
                imports.insert(s.to_owned());
                if name.starts_with("brcm") {
                    wireless.insert(s.to_owned());
                } else {
                    usb.insert(s.to_owned());
                }
            }
        }
    }
    let mut misses = Vec::new();
    let mut comp = 0;
    let mut rows = String::from("symbol,source,kernel_address\n");
    for s in &imports {
        if let Some(addr) = exports.get(s.as_str()) {
            rows += &format!("{s},kernel,{addr:#010x}\n")
        } else if companion.contains(s.as_str()) {
            comp += 1;
            rows += &format!("{s},brcmutil,\n")
        } else if local_usb.contains(s.as_str()) {
            comp += 1;
            rows += &format!("{s},usbip-core,\n")
        } else {
            misses.push(s);
            rows += &format!("{s},unknown,\n")
        }
    }
    fs::write("analysis/module-symbols.csv", rows)?;
    let descriptor = crate::module_layout::compare(read)?;
    Ok(
        json!({"descriptors":descriptor,"stock_vermagic":tag,"reference_vermagic":tags,"tag_match":tags.values().all(|t|t==&tag),
        "kernel_exports":exports.len(),"module_imports":imports.len(),"wireless_imports":wireless.len(),"vhci_imports":usb.len(),
        "resolved_by_kernel":imports.len()-misses.len()-comp,
        "resolved_by_companion":comp,"missing":misses,"abi_verified":false,"hardware_tested":false}),
    )
}
fn matches(data: &[u8], terms: &[&str]) -> Vec<String> {
    let lower = String::from_utf8_lossy(data).to_ascii_lowercase();
    terms
        .iter()
        .filter(|s| lower.contains(&s.to_ascii_lowercase()))
        .map(|s| s.to_string())
        .collect()
}
fn controls(d: &[u8]) -> Result<serde_json::Value> {
    check(
        word(d, 0x21a144) == BIAS + 0x5b3a60 && word(d, 0x21a3e0) == BIAS + 0x5b3a5f,
        "Dimmer pointers",
    )?;
    check(
        word(d, 0x21a3c4) == 0xe353002f && word(d, 0x219968) == 0xe3530064,
        "Dimmer bounds",
    )?;
    let levels = &d[0x5b3a60..0x5b3a90];
    check(levels == DUTY, "Stock duty map disagrees with controls")?;
    let fields = word(d, 0x1e5f94) - BIAS;
    let mut sets = BTreeMap::new();
    for address in [0x5a6940, word(d, 0x1e5eb0) - BIAS, word(d, 0x1e5eb4) - BIAS] {
        let mut caps = Vec::new();
        for i in 0..8 {
            let p = fields + 10 * (1 + 3 * i);
            let (index, shift, mask) = (half(d, p + 2), d[p + 4] >> 4, half(d, p + 6));
            check(
                (d[p], index, shift, mask) == (0, i, 5, 0xfe0),
                "Dimmer field mismatch",
            )?;
            caps.push(100 - ((half(d, address + 2 * index) & mask) >> shift));
        }
        sets.insert(format!("{address:#x}"), caps);
    }
    let mut hz = Vec::new();
    for i in 0..13 {
        let label = cstr(d, 0x7ad210 + 16 * i);
        let n = if let Some(k) = label.strip_suffix('k') {
            (k.parse::<f64>()? * 1000.).round() as u16
        } else {
            label.parse()?
        };
        hz.push(n);
    }
    check(hz == HZ, "EQ labels disagree with controls")?;
    check(
        word(d, 0x27236c) == 0xe3a0301e && word(d, 0x272370) == 0xe5c43001,
        "Frame rate setup changed",
    )?;
    let mut tags = BTreeMap::new();
    for off in [
        0xbc4610, 0xbe1fc0, 0xbbf7b0, 0xbe3b40, 0xbfbe80, 0x5b2bf4, 0xc0a2c4, 0x7b3620, 0x5ad11c,
        0x5b3590, 0x5b3ea0,
    ] {
        tags.insert(cstr(d, off), format!("{off:#x}"));
    }
    let mut csv = String::from("stock_step,requested_duty_units_before_cap\n");
    for (idx, duty) in levels.iter().enumerate() {
        csv += &format!("{},{duty}\n", idx + 1);
    }
    fs::write("analysis/dimmer.csv", csv)?;
    Ok(
        json!({"dimmer_request_by_step_1_to_48":levels,"eq_hz":hz,"default_profile_limits_not_live_values":sets,
        "carplay_config_max_fps":d[0x27236c],"application_literal_offsets":tags}),
    )
}
pub fn analyze(d: &[u8]) -> Result<()> {
    let (zimage_size, dtb_size) = boot_sizes(d)?;
    fs::create_dir_all("analysis/resources")?;
    let n = word(d, SQ + 40);
    check(
        n == 19840054 && &d[SQ..SQ + 4] == b"hsqs" && half(d, SQ + 20) == 1,
        "Expected the stock gzip SquashFS",
    )?;
    fs::write(ROOTFS, &d[SQ..SQ + n])?;
    crate::board::analyze(d)?;
    let names = String::from_utf8(squash(&["-lln", ROOTFS])?)?;
    fs::write("analysis/resources/filesystem-list.txt", &names)?;
    crate::resources::evidence(d, Path::new("analysis/resources"))?;
    let modules = String::from_utf8(read("lib/modules/3.14.19/modules.builtin")?)?;
    let k = kernel(d)?;
    let audit = audit(&k)?;
    check(
        !matches(&k, &["Failed to initialise xz decompressor"]).is_empty(),
        "No stock SquashFS XZ support marker",
    )?;
    let bt = read("etc/bluetooth/bt_patch.hcd")?;
    let patch = bt
        .split(|&b| !(0x20..=0x7e).contains(&b))
        .find(|s| s.starts_with(b"BCM"))
        .ok_or("BT patch name")?;
    let air = read("usr/bin/airplayclient")?;
    check(
        word(&air, 0x1f54) + 0x11 + 8 - 0x8000 == 0x6320
            && cstr(&air, 0x6320) == "maxFPS"
            && word(&air, 0x1f34) == 0x174d0
            && word(&air, 0x5574) == 0x174d0
            && word(&air, 0x7540) == 30,
        "AirPlay property",
    )?;
    let aap = read("usr/lib/libaapsink.so")?;
    let mut scan = BTreeMap::new();
    let terms = [
        "wifi",
        "wi-fi",
        "wlan",
        "wireless",
        "tcp",
        "libusb_bulk_transfer",
        "carplay_process_usb_event",
        "wpa_supplicant",
        "maxFPS",
        "Atmos",
        "TrueHD",
        "E-AC-3",
        "EAC3",
        "audio/x-ac3",
    ];
    for path in [
        "usr/bin/funcmng",
        "usr/bin/airplayclient",
        "usr/bin/aap_manager",
        "usr/lib/libAirPlay.so",
        "usr/bin/airplayutil",
        "usr/lib/libac3dec.so",
        "usr/lib/gstreamer-0.10/libgstac3dec.so",
        "usr/bin/mediaplay",
        "usr/lib/libiPodiAP2_dio.so",
    ] {
        scan.insert(path, matches(&read(path)?, &terms));
    }
    scan.insert("usr/lib/libaapsink.so", matches(&aap, &terms));
    let markers = [
        "brcmf",
        "brcms",
        "bcmdhd",
        "dhd_",
        "bcm43",
        "bcm89",
        "drivers/net/wireless",
    ];
    let files: Vec<_> = names
        .lines()
        .filter_map(|l| l.split("squashfs-root/").nth(1))
        .collect();
    let paths = files
        .iter()
        .filter(|p| p.ends_with(".ko"))
        .copied()
        .chain(modules.lines())
        .collect::<Vec<_>>()
        .join("\n");
    let report = json!({"sha256":sha(d),"controls":controls(d)?,"driver_audit":audit,"linux":{
        "components":{
            "zimage":{"offset":crate::package::ZIMAGE,"bytes":zimage_size,"payload_offset":LZOP,"compression":"lzo"},
            "device_tree":{"offset":crate::board::FDT,"bytes":dtb_size},
            "squashfs":{"offset":SQ,"bytes_used":n,"compression":"gzip"}
        },
        "kernel_sha256":sha(&k),"kernel_bytes":k.len(),"bt_patch":String::from_utf8_lossy(patch),
        "candidate_wifi_driver_search":markers,"candidate_wifi_driver_names":matches(paths.as_bytes(),&markers),
        "candidate_wifi_kernel_markers":matches(&k,&markers),"mmc_and_generic_wifi":matches(&k,&["gerdac_mmc_sdio_irq","cfg80211","mac80211"]),
        "wifi_files":files.iter().filter(|p|["4339","89335","wpa_","hostapd"].iter().any(|s|p.contains(s))).collect::<Vec<_>>(),
        "interfaces":String::from_utf8(read("etc/network/interfaces")?)?,
        "device_tree_wifi_hits":matches(&d[crate::board::FDT..crate::board::FDT+dtb_size],&["wlan","wifi","wi-fi","bcm43","bcmdhd"]),
        "case_insensitive_substring_scan_only":scan,"carplay_default_max_fps":word(&air,0x7540)}});
    fs::write(
        "analysis/controls.json",
        serde_json::to_string_pretty(&report)? + "\n",
    )?;
    println!("Verified EQ, dimmer, kernel and CarPlay configuration. Driver reference has {} imports and {} missing names. Module descriptor match = {}.",audit["module_imports"],audit["missing"].as_array().unwrap().len(),audit["descriptors"]["descriptor_match"]);
    Ok(())
}
