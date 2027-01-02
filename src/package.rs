//! CVJ2791-G (India, 8.11) container writer. The file table uses unsigned
//! little-endian word sums. The Linux experiment changes only its rootfs
//! slot. The controller build accepts a whole linked board ROM and preserves
//! every Linux byte. Both preserve product and version metadata.
//! This is a format test, not validation by a physical updater.
pub mod controller;
use crate::{
    check,
    inspect::{half, word},
    sha, Result,
};
use serde_json::json;
use std::{fs, path::Path};

const APP: usize = 0x800;
const LINUX: usize = 0x1f01a00;
const MAP: usize = LINUX + 0x1000;
pub(crate) const ZIMAGE: usize = MAP + 512;
const FDT: usize = crate::board::FDT;
pub(crate) const ROOT: usize = 0x225f400;
const TAIL: usize = 0x354b400;
const SUMS: usize = LINUX + 0x58;
const END: usize = 0x35cbc00;
const CHECKS: usize = 6;
const ZIMAGE_SLOT: usize = FDT - ZIMAGE;
const FDT_SLOT: usize = ROOT - FDT;
const ZIMAGE_ARM_NOP: usize = 0xe1a00000;
const ZIMAGE_THUMB_SWITCH: usize = 0xe24ff003;
const ZIMAGE_MAGIC: usize = 0x016f2818;
const LINUX_LOAD_ADDR: usize = 0xa6008000;
pub const NAME: &str = "CVJ2791-G.avh";
pub const DIR: &str = "out/experimental-container";
pub const FILE: &str = "out/experimental-container/CVJ2791-G.avh";
pub const RUNTIME: &str = "out/avh-runtime.squashfs";
pub const REPORT: &str = "analysis/experimental-container.json";
pub const LINUX6_DRY_DIR: &str = "out/linux6-dry-run";
pub const LINUX6_DRY_NAME: &str = "CVJ2791-G.avh.dry-run";

#[derive(Clone, Copy)]
struct Part {
    start: usize,
    payload: usize,
    end: usize,
    blocks: usize,
    mib: usize,
    kind: usize,
}
const PARTS: [Part; 2] = [
    Part {
        start: APP,
        payload: APP + 0x1200,
        end: LINUX,
        blocks: 31,
        mib: 1,
        kind: 0x32b,
    },
    Part {
        start: LINUX,
        payload: MAP,
        end: END,
        blocks: 6,
        mib: 4,
        kind: 0x334,
    },
];
fn sum32(bytes: &[u8]) -> u32 {
    debug_assert_eq!(bytes.len() % 4, 0);
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .fold(0u32, |s, b| s.wrapping_add(u32::from_le_bytes(*b)))
}
fn sums(data: &[u8], part: Part) -> impl Iterator<Item = u32> + '_ {
    data[part.payload..part.end]
        .chunks(part.mib * 1024 * 1024)
        .map(sum32)
}
const PART0_OUTER_VER: usize = 0x1d0;
const PART0_INNER_VER: usize = APP + 0x103c;
const PART0_META_VER: usize = LINUX - 0xd7;
const PART0_BLOCK30_SUM: usize = APP + 0x58 + 30 * 4;
const PART1_OUTER_VER: usize = 0x1f0;
const PART1_INNER_VER: usize = LINUX + 0x103c;
const PART1_FLAGS: usize = LINUX + 0x1040;

pub(crate) fn parse_version(spec: &str) -> Result<(u8, u8)> {
    let (maj, min) = spec
        .split_once('.')
        .ok_or("Version must be MM.mm (e.g. 8.12)")?;
    check(
        (1..=2).contains(&maj.len())
            && min.len() == 2
            && maj.bytes().all(|b| b.is_ascii_digit())
            && min.bytes().all(|b| b.is_ascii_digit()),
        "Version must use ASCII digits in MM.mm format (e.g. 8.12)",
    )?;
    let major: u8 = maj.parse()?;
    let minor: u8 = min.parse()?;
    check(
        major <= 99 && minor <= 99,
        "Version out of 00.00..99.99 range",
    )?;
    Ok((major, minor))
}

#[derive(Clone, Copy)]
enum BootKind {
    StockLzo,
    Linux6,
}

fn be_word(data: &[u8], i: usize) -> usize {
    u32::from_be_bytes(data[i..i + 4].try_into().unwrap()) as usize
}

pub(crate) fn validate_linux6_zimage(zimage: &[u8]) -> Result<()> {
    check(
        (0x30..=ZIMAGE_SLOT).contains(&zimage.len()),
        "Linux 6 zImage must be 48..=3522048 bytes to fit stock Entry 0 slot",
    )?;
    for i in 0..7 {
        check(
            word(zimage, i * 4) == ZIMAGE_ARM_NOP,
            "Linux 6 zImage missing ARM NOP sled at +0x00..+0x1c",
        )?;
    }
    check(
        matches!(word(zimage, 0x1c), ZIMAGE_ARM_NOP | ZIMAGE_THUMB_SWITCH),
        "Linux 6 zImage unexpected entry instruction at +0x1c",
    )?;
    check(
        word(zimage, 0x24) == ZIMAGE_MAGIC,
        "Linux 6 zImage missing ARM zImage magic 0x016f2818 at +0x24",
    )?;
    let size = word(zimage, 0x2c).checked_sub(word(zimage, 0x28));
    check(
        size == Some(zimage.len()),
        "Linux 6 zImage _magic_start/_magic_end disagrees with image size",
    )?;
    Ok(())
}

fn validate_linux6_boot_slots(data: &[u8]) -> Result<(usize, usize)> {
    check(
        word(data, MAP + 0x44) == LINUX_LOAD_ADDR,
        "Part 1 load address at 0x1f02a44 must remain 0xa6008000",
    )?;
    check(
        word(data, MAP + 0x48 + 8) == 0xaf200000 && word(data, MAP + 0x48 + 24 + 8) == 0xaf100000,
        "Part 1 MAP Entry 0/1 RAM load addresses must remain 0xaf200000/0xaf100000",
    )?;
    let r4 = MAP + 0x48 + 4 * 24;
    check(
        word(data, r4) == 4
            && word(data, r4 + 4) == 0
            && word(data, r4 + 8) == 0xffffffff
            && word(data, r4 + 12) == END - MAP
            && word(data, r4 + 16) == 0
            && word(data, r4 + 20) == 0,
        "Part 1 MAP Entry 4 end marker changed",
    )?;
    let z_slot = &data[ZIMAGE..FDT];
    let z_len = word(z_slot, 0x2c)
        .checked_sub(word(z_slot, 0x28))
        .ok_or("Linux 6 zImage size underflow")?;
    check(
        (0x30..=ZIMAGE_SLOT).contains(&z_len),
        "Linux 6 zImage length outside Entry 0 slot",
    )?;
    validate_linux6_zimage(&z_slot[..z_len])?;
    check(
        z_slot[z_len..].iter().all(|&b| b == 0),
        "Nonzero trailing padding in Linux 6 zImage slot",
    )?;
    let fdt_slot = &data[FDT..ROOT];
    let fdt_len = be_word(fdt_slot, 4);
    check(
        (40..=FDT_SLOT).contains(&fdt_len),
        "Linux 6 DTB length outside Entry 1 slot",
    )?;
    crate::board::validate_linux6_dtb(&fdt_slot[..fdt_len])?;
    check(
        fdt_slot[fdt_len..].iter().all(|&b| b == 0),
        "Nonzero trailing padding in Linux 6 DTB slot",
    )?;
    Ok((z_len, fdt_len))
}

fn structure_with(
    data: &[u8],
    major: u8,
    minor: u8,
    part1_ver: u32,
    kind: BootKind,
) -> Result<()> {
    let part0_ver = usize::from(major) * 100 + usize::from(minor);
    let ver_str = format!("GERDAVER:{major:02}.{minor:02}");
    check(
        data.len() == END && word(data, 0x30) == 0xc0,
        "Invalid file or section mask",
    )?;
    for (i, p) in PARTS.iter().enumerate() {
        let kind = if i == 0 {
            part0_ver
        } else {
            part1_ver as usize
        };
        let table = 0x1c8 + 32 * i;
        check(
            word(data, table) == p.start
                && word(data, table + 4) == p.end - p.start
                && word(data, table + 8) == kind,
            "Wrong CVJ2791-G outer entry",
        )?;
        check(
            word(data, p.start) == 2
                && word(data, p.start + 12) == p.blocks
                && word(data, p.start + 24) == p.mib * 1024,
            "Unsupported word-sum table",
        )?;
        check(
            word(data, p.start + 0x103c) == kind,
            "Inner section identity changed",
        )?;
    }
    check(
        word(data, PART1_FLAGS) == 0,
        "Part 1 info-block flags at 0x1f02a40 must remain zero",
    )?;
    check(
        word(data, APP + 0x1000) == 0x89abcdef && word(data, MAP) == 0x01234567,
        "Bad section markers",
    )?;
    check(
        &data[LINUX - 0xf0..LINUX - 0xe7] == b"CVJ2791-G"
            && &data[LINUX - 0xe0..LINUX - 0xd2] == ver_str.as_bytes(),
        "Wrong product or source version",
    )?;
    // The section-relative offsets are independent of NOR device addresses.
    let mut expected = ZIMAGE;
    for (i, (target, offset, size)) in [
        (0x790000, 0x200, 0x35be00),
        (0xaebe00, 0x35c000, 0xa00),
        (0xb90000, 0x35ca00, 0x12ec000),
        (0x3cc8000, 0x1648a00, 0x80800),
    ]
    .into_iter()
    .enumerate()
    {
        let r = MAP + 0x48 + i * 24;
        check(
            word(data, r) == i
                && word(data, r + 4) == target
                && word(data, r + 12) == offset
                && word(data, r + 16) == size
                && expected == MAP + offset,
            "Unknown Linux component table",
        )?;
        if i == 2 {
            check(
                expected == ROOT && expected + size == TAIL,
                "Wrong rootfs location",
            )?
        }
        expected += size;
    }
    check(
        expected == END,
        "Unexpected Linux data after component table",
    )?;
    match kind {
        BootKind::StockLzo => {
            crate::inspect::boot_sizes(data)?;
        }
        BootKind::Linux6 => {
            validate_linux6_boot_slots(data)?;
        }
    }
    check(
        &data[ROOT..ROOT + 4] == b"hsqs"
            && word(data, ROOT + 12) == 131072
            && matches!(half(data, ROOT + 20), 1 | 4)
            && half(data, ROOT + 28) == 4,
        "Unsupported filesystem",
    )?;
    let used = u64::from_le_bytes(data[ROOT + 40..ROOT + 48].try_into()?);
    check(
        (96..=(TAIL - ROOT) as u64).contains(&used)
            && data[ROOT + used as usize..TAIL].iter().all(|&x| x == 0),
        "Filesystem does not fit, or nonzero data in root padding",
    )
}
fn structure_versions(data: &[u8], major: u8, minor: u8, part1_ver: u32) -> Result<()> {
    structure_with(data, major, minor, part1_ver, BootKind::StockLzo)
}
fn structure(data: &[u8]) -> Result<()> {
    structure_versions(data, 8, 11, PARTS[1].kind as u32)
}
fn verify_with(
    data: &[u8],
    major: u8,
    minor: u8,
    part1_ver: u32,
    kind: BootKind,
) -> Result<()> {
    structure_with(data, major, minor, part1_ver, kind)?;
    for p in PARTS {
        let mut count = 0;
        for (i, value) in sums(data, p).enumerate() {
            if word(data, p.start + 0x58 + i * 4) != value as usize {
                return Err(format!("Section {:#x} word sum mismatch in block {i}", p.kind).into());
            }
            count += 1;
        }
        check(count == p.blocks, "Block count mismatch")?;
    }
    Ok(())
}
pub(crate) fn verify_versions(data: &[u8], major: u8, minor: u8, part1_ver: u32) -> Result<()> {
    verify_with(data, major, minor, part1_ver, BootKind::StockLzo)
}
pub(crate) fn verify_linux6(data: &[u8], major: u8, minor: u8, part1_ver: u32) -> Result<()> {
    verify_with(data, major, minor, part1_ver, BootKind::Linux6)
}
pub(crate) fn verify_version(data: &[u8], major: u8, minor: u8) -> Result<()> {
    verify_versions(data, major, minor, PARTS[1].kind as u32)
}
/// Label both stock partitions for a return from an overlay. Reuse every
/// byte of the original rootfs, including the full padding region.
pub(crate) fn stock_dual_version(
    stock: &[u8],
    major: u8,
    minor: u8,
    part1_ver: u32,
) -> Result<Vec<u8>> {
    let root = stock.get(ROOT..TAIL).ok_or("Truncated stock rootfs")?;
    compose_dual_version(stock, root, major, minor, part1_ver)
}

/// Compose a dual-part versioned container (Part 0 `MM.mm` + Part 1 `part1_ver`
/// with a replacement SquashFS rootfs), keeping kernel, DTB, trailing `0x80800`
/// payload, and `0x1f02a40 = 0` untouched, and recalculating all 37 block sums.
pub(crate) fn compose_dual_version(
    base: &[u8],
    fs: &[u8],
    major: u8,
    minor: u8,
    part1_ver: u32,
) -> Result<Vec<u8>> {
    verify(base)?;
    check(
        part1_ver > PARTS[1].kind as u32 && part1_ver <= 9999,
        "Part 1 version must be strictly newer than 820 (e.g. 821)",
    )?;
    check(
        (96..=TAIL - ROOT).contains(&fs.len()),
        "Root filesystem is too small or large",
    )?;
    let mut out = bump_part0_version(base, major, minor)?;
    out[PART1_OUTER_VER..PART1_OUTER_VER + 4].copy_from_slice(&part1_ver.to_le_bytes());
    out[PART1_INNER_VER..PART1_INNER_VER + 4].copy_from_slice(&part1_ver.to_le_bytes());
    out[ROOT..TAIL].fill(0);
    out[ROOT..ROOT + fs.len()].copy_from_slice(fs);
    let values = sums(&out, PARTS[1]).collect::<Vec<_>>();
    for (entry, value) in out[SUMS..SUMS + CHECKS * 4]
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(values)
    {
        entry.copy_from_slice(&value.to_le_bytes());
    }
    verify_versions(&out, major, minor, part1_ver)?;
    check(
        out[SUMS + CHECKS * 4..PART1_INNER_VER] == base[SUMS + CHECKS * 4..PART1_INNER_VER]
            && out[PART1_INNER_VER + 4..ROOT] == base[PART1_INNER_VER + 4..ROOT]
            && out[TAIL..] == base[TAIL..],
        "Unexpected bytes changed outside Part 1 version/sums/rootfs",
    )?;
    Ok(out)
}
fn verify(data: &[u8]) -> Result<()> {
    verify_version(data, 8, 11)
}
/// Bump Part 0 version (8.11 -> MM.mm) across the exact four locations checked
/// by Pioneer's USB updater (`0x202e8f54`..`0x202e9430`), keeping Part 1 Linux
/// (8.20), NVRAM schema (`0x59b310`), and all other bytes untouched.
pub(crate) fn bump_part0_version(base: &[u8], major: u8, minor: u8) -> Result<Vec<u8>> {
    verify(base)?;
    let ver_num = u32::from(major) * 100 + u32::from(minor);
    check(
        ver_num > 811,
        "Target version must be strictly newer than 8.11 (e.g. 8.12)",
    )?;
    let ascii = format!("{major:02}.{minor:02}");
    let mut out = base.to_vec();
    out[PART0_OUTER_VER..PART0_OUTER_VER + 4].copy_from_slice(&ver_num.to_le_bytes());
    out[PART0_INNER_VER..PART0_INNER_VER + 4].copy_from_slice(&ver_num.to_le_bytes());
    out[PART0_META_VER..PART0_META_VER + 5].copy_from_slice(ascii.as_bytes());
    let block30_start = PARTS[0].payload + 30 * 1024 * 1024;
    let block30_sum = sum32(&out[block30_start..PARTS[0].end]);
    out[PART0_BLOCK30_SUM..PART0_BLOCK30_SUM + 4].copy_from_slice(&block30_sum.to_le_bytes());
    verify_version(&out, major, minor)?;

    // Confirm no bytes outside the four documented version/sum spans changed.
    check(
        out[..PART0_OUTER_VER] == base[..PART0_OUTER_VER]
            && out[PART0_OUTER_VER + 4..PART0_BLOCK30_SUM]
                == base[PART0_OUTER_VER + 4..PART0_BLOCK30_SUM]
            && out[PART0_BLOCK30_SUM + 4..PART0_INNER_VER]
                == base[PART0_BLOCK30_SUM + 4..PART0_INNER_VER]
            && out[PART0_INNER_VER + 4..PART0_META_VER]
                == base[PART0_INNER_VER + 4..PART0_META_VER]
            && out[PART0_META_VER + 5..] == base[PART0_META_VER + 5..],
        "Unexpected bytes changed during Part 0 version bump",
    )?;
    Ok(out)
}
fn compose(stock: &[u8], fs: &[u8]) -> Result<Vec<u8>> {
    verify(stock)?;
    check(
        (96..=TAIL - ROOT).contains(&fs.len()),
        "Root filesystem is too small or large",
    )?;
    let mut out = stock.to_vec();
    out[ROOT..TAIL].fill(0);
    out[ROOT..ROOT + fs.len()].copy_from_slice(fs);
    structure(&out)?;
    let values = sums(&out, PARTS[1]).collect::<Vec<_>>();
    for (entry, value) in out[SUMS..SUMS + CHECKS * 4]
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(values)
    {
        entry.copy_from_slice(&value.to_le_bytes());
    }
    verify(&out)?;
    Ok(out)
}
fn scope(original: &[u8], candidate: &[u8], fs: &[u8]) -> Result<()> {
    verify(original)?;
    verify(candidate)?;
    check(
        original[..SUMS] == candidate[..SUMS]
            && original[SUMS + CHECKS * 4..ROOT] == candidate[SUMS + CHECKS * 4..ROOT]
            && original[TAIL..] == candidate[TAIL..],
        "Bytes outside permitted ranges changed",
    )?;
    check(
        fs.len() <= TAIL - ROOT
            && fs == &candidate[ROOT..ROOT + fs.len()]
            && candidate[ROOT + fs.len()..TAIL].iter().all(|&v| v == 0),
        "Embedded runtime differs from verified filesystem",
    )?;
    check(sha(original) == crate::SHA, "Unexpected source firmware")
}
/// Read back the two independently supplied packages without relying on
/// intermediate build products. Also used from a saved, relocatable kit.
pub fn check_pair(original: &[u8], material: &[u8], record: &serde_json::Value) -> Result<()> {
    check(
        record["base_sha256"] == crate::SHA
            && record["sha256"] == sha(material)
            && record["version_unchanged"] == "8.11"
            && record["hardware_validated"] == false,
        "The supplied Material file does not match this build",
    )?;
    let len = record["runtime_bytes"]
        .as_u64()
        .ok_or("Missing runtime size")?;
    check(
        (96..=(TAIL - ROOT) as u64).contains(&len) && material.len() == END,
        "Invalid Material size",
    )?;
    let runtime = &material[ROOT..ROOT + len as usize];
    check(
        half(runtime, 20) == 4 && record["runtime_sha256"] == sha(runtime),
        "Unexpected Material filesystem",
    )?;
    scope(original, material, runtime)
}
pub fn stock() -> Result<()> {
    let original = crate::checked_image()?;
    let rebuilt = compose(&original, &original[ROOT..TAIL])?;
    check(rebuilt == original, "Stock round trip failed")?;
    println!("Stock AVH round trip identical. 31 application blocks and 6 Linux blocks verified.");
    Ok(())
}
pub fn check_saved() -> Result<()> {
    let original = crate::checked_image()?;
    let data = fs::read(FILE)?;
    let root = fs::read(RUNTIME)?;
    scope(&original, &data, &root)?;
    let report: serde_json::Value = serde_json::from_slice(&fs::read(REPORT)?)?;
    check(
        report["sha256"] == sha(&data)
            && report["runtime_sha256"] == sha(&root)
            && report["hardware_validated"] == false,
        "Experimental package record out of date",
    )?;
    println!("Verified experimental container readback. Physical installation is unverified.");
    Ok(())
}
pub fn create() -> Result<()> {
    stock()?;
    crate::stage::runtime()?;
    let original = crate::checked_image()?;
    let root = fs::read(RUNTIME)?;
    check(
        half(&root, 20) == 4,
        "Expected the application runtime filesystem",
    )?;
    let data = compose(&original, &root)?;
    scope(&original, &data, &root)?;
    let restored = compose(&data, &original[ROOT..TAIL])?;
    check(
        restored == original,
        "Original bytes could not be restored in memory",
    )?;
    let diff = (0..CHECKS)
        .filter(|i| word(&data, SUMS + 4 * i) != word(&original, SUMS + 4 * i))
        .collect::<Vec<_>>();
    let report = json!({
       "type":"Experimental structural repack only. Keep off USB media.",
       "file":NAME,"region":"India /XNID assumed","version_unchanged":"8.11",
       "sha256":sha(&data),"base_sha256":sha(&original),"bytes":data.len(),
       "runtime_sha256":sha(&root),"runtime_bytes":root.len(),"root_offset":ROOT,"root_end_exclusive":TAIL,
       "remaining_bytes":TAIL-ROOT-root.len(),"original_reproduced_byte_for_byte":true,
       "stock_reconstruction_is_device_recovery":false,
       "word_sum_counts":{"app":31,"linux":CHECKS},"changed_linux_sum_indices":diff,
       "application_identical":true,"kernel_identical":true,"dtb_identical":true,"trailing_payload_identical":true,
       "version_changed":false,"hardware_validated":false,"updater_acceptance":null,
       "wireless_phone_sessions":false,"display_takeover":false,"linux_panel_autostart":"/etc/init.d/S60material","physical_display_verified":false,"recommended_for_usb":false
    });
    fs::create_dir_all(DIR)?;
    let dir = Path::new(DIR);
    fs::write(
        dir.join("DO-NOT-FLASH.txt"),
        include_str!("../drivers/EXPERIMENTAL.txt"),
    )?;
    let tmp = dir.join(format!(".image-{}", std::process::id()));
    fs::write(&tmp, &data)?;
    scope(&original, &fs::read(&tmp)?, &root)?;
    fs::rename(tmp, FILE)?;
    fs::write(dir.join("SHA256SUMS"), format!("{}  {NAME}\n", sha(&data)))?;
    fs::write(REPORT, serde_json::to_string_pretty(&report)? + "\n")?;
    check_saved()
}

/// Compose an offline/dry-run Linux 6 Part 1 container in memory.
/// Keeps Part 1 MAP records (`0x1f02a48..0x1f02ac0`), flags (`0x1f02a40 = 0`),
/// load address (`0x1f02a44 = 0xa6008000`), and trailing `[TAIL..END]` byte-exact.
pub(crate) fn compose_linux6_dry_run(
    base: &[u8],
    zimage: &[u8],
    dtb: &[u8],
    rootfs: &[u8],
    part0_ver: Option<(u8, u8)>,
    part1_ver: u32,
) -> Result<Vec<u8>> {
    verify(base)?;
    check(
        (PARTS[1].kind as u32..=9999).contains(&part1_ver),
        "Part 1 version must be in 820..=9999",
    )?;
    validate_linux6_zimage(zimage)?;
    crate::board::validate_linux6_dtb(dtb)?;
    check(
        (96..=TAIL - ROOT).contains(&rootfs.len()),
        "Root filesystem is too small or large",
    )?;
    let (major, minor) = part0_ver.unwrap_or((8, 11));
    let expected_part0 = if (major, minor) == (8, 11) {
        base.to_vec()
    } else {
        bump_part0_version(base, major, minor)?
    };
    let mut out = expected_part0.clone();
    out[PART1_OUTER_VER..PART1_OUTER_VER + 4].copy_from_slice(&part1_ver.to_le_bytes());
    out[PART1_INNER_VER..PART1_INNER_VER + 4].copy_from_slice(&part1_ver.to_le_bytes());
    out[ZIMAGE..FDT].fill(0);
    out[ZIMAGE..ZIMAGE + zimage.len()].copy_from_slice(zimage);
    out[FDT..ROOT].fill(0);
    out[FDT..FDT + dtb.len()].copy_from_slice(dtb);
    out[ROOT..TAIL].fill(0);
    out[ROOT..ROOT + rootfs.len()].copy_from_slice(rootfs);
    let values = sums(&out, PARTS[1]).collect::<Vec<_>>();
    for (entry, value) in out[SUMS..SUMS + CHECKS * 4]
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(values)
    {
        entry.copy_from_slice(&value.to_le_bytes());
    }
    verify_linux6(&out, major, minor, part1_ver)?;
    check(
        out[..PART1_OUTER_VER] == expected_part0[..PART1_OUTER_VER]
            && out[PART1_OUTER_VER + 4..SUMS] == expected_part0[PART1_OUTER_VER + 4..SUMS]
            && out[SUMS + CHECKS * 4..PART1_INNER_VER]
                == expected_part0[SUMS + CHECKS * 4..PART1_INNER_VER]
            && out[PART1_INNER_VER + 4..ZIMAGE] == expected_part0[PART1_INNER_VER + 4..ZIMAGE]
            && out[TAIL..] == expected_part0[TAIL..],
        "Unexpected bytes changed outside Part 1 version/sums/zImage/DTB/rootfs",
    )?;
    // Prove the stock Part 1 slots can be restored byte-for-byte in memory.
    let mut restored = out.clone();
    restored[PART1_OUTER_VER..PART1_OUTER_VER + 4]
        .copy_from_slice(&(PARTS[1].kind as u32).to_le_bytes());
    restored[PART1_INNER_VER..PART1_INNER_VER + 4]
        .copy_from_slice(&(PARTS[1].kind as u32).to_le_bytes());
    restored[ZIMAGE..TAIL].copy_from_slice(&base[ZIMAGE..TAIL]);
    let stock_sums = sums(&restored, PARTS[1]).collect::<Vec<_>>();
    for (entry, value) in restored[SUMS..SUMS + CHECKS * 4]
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(stock_sums)
    {
        entry.copy_from_slice(&value.to_le_bytes());
    }
    check(
        restored == expected_part0,
        "In-memory stock Part 1 restoration mismatch",
    )?;
    Ok(out)
}

/// Write an offline Linux 6 Part 1 dry-run package under `out/linux6-dry-run/`
/// only, accompanied by `DO-NOT-FLASH.txt`, `SHA256SUMS`, and `report.json`.
pub fn create_linux6_dry_run(
    zimage_path: &Path,
    dtb_path: &Path,
    rootfs_path: &Path,
    part1_ver: u32,
    part0_ver: Option<(u8, u8)>,
) -> Result<()> {
    let original = crate::checked_image()?;
    let zimage = fs::read(zimage_path)?;
    let dtb = fs::read(dtb_path)?;
    let rootfs = fs::read(rootfs_path)?;
    let (major, minor) = part0_ver.unwrap_or((8, 11));
    let data = compose_linux6_dry_run(&original, &zimage, &dtb, &rootfs, part0_ver, part1_ver)?;
    let diff = (0..CHECKS)
        .filter(|i| word(&data, SUMS + 4 * i) != word(&original, SUMS + 4 * i))
        .collect::<Vec<_>>();
    let dir = Path::new(LINUX6_DRY_DIR);
    fs::create_dir_all(dir)?;
    let out_file = dir.join(LINUX6_DRY_NAME);
    let tmp = dir.join(format!(".image-{}", std::process::id()));
    fs::write(&tmp, &data)?;
    let readback = fs::read(&tmp)?;
    verify_linux6(&readback, major, minor, part1_ver)?;
    fs::rename(tmp, &out_file)?;
    fs::write(
        dir.join("DO-NOT-FLASH.txt"),
        concat!(
            "OFFLINE LINUX 6 PART 1 DRY-RUN CONTAINER -- DO NOT COPY TO USB OR FLASH.\n",
            "This file verifies CVJ2791-G Part 1 slot sizing, zImage/DTB/SquashFS headers,\n",
            "MAP invariance, and 37-block word sums offline only.\n",
            "Physical Gerda-C boot, UART bring-up, and L2C-310 validation have NOT been\n",
            "performed on receiver hardware yet.\n"
        ),
    )?;
    fs::write(
        dir.join("SHA256SUMS"),
        format!("{}  {LINUX6_DRY_NAME}\n", sha(&readback)),
    )?;
    let report = json!({
        "type": "Offline Linux 6 Part 1 dry-run container. Keep off USB media.",
        "file": LINUX6_DRY_NAME,
        "region": "India /XNID assumed",
        "part0_version": format!("{major:02}.{minor:02}"),
        "part1_version": part1_ver,
        "sha256": sha(&readback),
        "base_sha256": sha(&original),
        "bytes": readback.len(),
        "zimage": {
            "offset": ZIMAGE,
            "slot_bytes": ZIMAGE_SLOT,
            "bytes": zimage.len(),
            "headroom_bytes": ZIMAGE_SLOT - zimage.len(),
            "sha256": sha(&zimage),
        },
        "dtb": {
            "offset": FDT,
            "slot_bytes": FDT_SLOT,
            "bytes": dtb.len(),
            "headroom_bytes": FDT_SLOT - dtb.len(),
            "sha256": sha(&dtb),
        },
        "rootfs": {
            "offset": ROOT,
            "slot_bytes": TAIL - ROOT,
            "bytes": rootfs.len(),
            "headroom_bytes": TAIL - ROOT - rootfs.len(),
            "sha256": sha(&rootfs),
        },
        "word_sum_counts": {"app": 31, "linux": CHECKS},
        "changed_linux_sum_indices": diff,
        "map_table_identical": true,
        "part1_flags_zero": true,
        "part1_load_addr": format!("{LINUX_LOAD_ADDR:#x}"),
        "trailing_payload_identical": true,
        "original_restored_in_memory": true,
        "hardware_validated": false,
        "recommended_for_usb": false,
    });
    fs::write(
        dir.join("report.json"),
        serde_json::to_string_pretty(&report)? + "\n",
    )?;
    println!(
        "Linux 6 dry-run packed to {} (zImage {}/{} B, DTB {}/{} B, rootfs {}/{} B, P0={major:02}.{minor:02}, P1={part1_ver}). Keep off USB.",
        out_file.display(),
        zimage.len(),
        ZIMAGE_SLOT,
        dtb.len(),
        FDT_SLOT,
        rootfs.len(),
        TAIL - ROOT,
    );
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn modulo_little_endian() {
        assert_eq!(sum32(&[0xff, 0xff, 0xff, 0xff, 2, 0, 0, 0]), 1);
        assert_eq!(sum32(&[1, 2, 3, 4]), 0x04030201);
        assert_eq!(sum32(&[0xff; 1024 * 1024]), 0xfffc0000);
    }
    #[test]
    fn reject_bad_structure() {
        assert!(verify(&[]).is_err());
        assert!(verify(&vec![0; END]).is_err());
    }
    #[test]
    fn local_stock_if_available() {
        if !Path::new(crate::AVH).is_file() {
            return;
        }
        let mut original = crate::checked_image().unwrap();
        assert_eq!(
            crate::inspect::boot_sizes(&original).unwrap(),
            (3522048, 2520)
        );
        // Check the structural validator directly, independently of block
        // sums. A regenerated sum must not hide a bad kernel or DTB header.
        for offset in [
            ZIMAGE + 0x24,
            ZIMAGE + 0x2c,
            0x1f04614,
            crate::board::FDT,
            crate::board::FDT + 4,
        ] {
            original[offset] ^= 1;
            assert!(structure(&original).is_err(), "bad header at {offset:#x}");
            original[offset] ^= 1;
        }
        assert_eq!(compose(&original, &original[ROOT..TAIL]).unwrap(), original);
        for p in [
            0x30,
            0x1c8,
            0x868,
            APP + 0x1200,
            MAP + 0x84,
            SUMS,
            ROOT + 456,
            TAIL - 1,
            TAIL,
            END - 1,
        ] {
            original[p] ^= 1;
            assert!(verify(&original).is_err(), "accepted damage at {p:#x}");
            original[p] ^= 1;
        }
        assert!(compose(&original, &original[ROOT..=TAIL]).is_err());

        // Verify Part 0 version bump updates only the 4 documented ranges and passes all 37 sums.
        assert_eq!(parse_version("8.12").unwrap(), (8, 12));
        assert_eq!(parse_version("08.12").unwrap(), (8, 12));
        assert!(parse_version("8.1").is_err());
        assert!(parse_version("100.00").is_err());
        assert!(bump_part0_version(&original, 8, 11).is_err());
        assert!(bump_part0_version(&original, 8, 10).is_err());
        let bumped = bump_part0_version(&original, 8, 12).unwrap();
        assert_eq!(word(&bumped, PART0_OUTER_VER), 812);
        assert_eq!(word(&bumped, PART0_INNER_VER), 812);
        assert_eq!(&bumped[PART0_META_VER..PART0_META_VER + 5], b"08.12");
        assert_ne!(
            word(&bumped, PART0_BLOCK30_SUM),
            word(&original, PART0_BLOCK30_SUM)
        );
        verify_version(&bumped, 8, 12).unwrap();
        assert!(verify(&bumped).is_err());

        let restored = stock_dual_version(&original, 8, 14, 824).unwrap();
        verify_versions(&restored, 8, 14, 824).unwrap();
        assert_eq!(
            &restored[MAP..PART1_INNER_VER],
            &original[MAP..PART1_INNER_VER]
        );
        assert_eq!(
            &restored[PART1_INNER_VER + 4..],
            &original[PART1_INNER_VER + 4..]
        );
        assert!(stock_dual_version(&original, 8, 14, 820).is_err());
        assert!(stock_dual_version(&original, 8, 14, 10000).is_err());
    }

    fn synthetic_linux6_zimage(len: usize, thumb: bool) -> Vec<u8> {
        let mut z = vec![0u8; len];
        for i in 0..7 {
            z[i * 4..i * 4 + 4].copy_from_slice(&(ZIMAGE_ARM_NOP as u32).to_le_bytes());
        }
        let entry = if thumb {
            ZIMAGE_THUMB_SWITCH as u32
        } else {
            ZIMAGE_ARM_NOP as u32
        };
        z[0x1c..0x20].copy_from_slice(&entry.to_le_bytes());
        z[0x24..0x28].copy_from_slice(&(ZIMAGE_MAGIC as u32).to_le_bytes());
        z[0x28..0x2c].copy_from_slice(&0u32.to_le_bytes());
        z[0x2c..0x30].copy_from_slice(&(len as u32).to_le_bytes());
        z
    }

    fn synthetic_linux6_dtb() -> Vec<u8> {
        let mut strings = Vec::new();
        let mut add_str = |s: &str| -> u32 {
            let off = strings.len() as u32;
            strings.extend_from_slice(s.as_bytes());
            strings.push(0);
            off
        };
        let p_compat = add_str("compatible");
        let p_usable = add_str("linux,usable-memory-range");
        let p_stdout = add_str("stdout-path");
        let p_serial0 = add_str("serial0");
        let p_reg = add_str("reg");
        let p_label = add_str("label");

        let mut st = Vec::new();
        let push_u32 = |buf: &mut Vec<u8>, v: u32| buf.extend_from_slice(&v.to_be_bytes());
        let begin = |buf: &mut Vec<u8>, name: &str| {
            push_u32(buf, 1);
            buf.extend_from_slice(name.as_bytes());
            buf.push(0);
            while !buf.len().is_multiple_of(4) {
                buf.push(0);
            }
        };
        let end = |buf: &mut Vec<u8>| push_u32(buf, 2);
        let prop = |buf: &mut Vec<u8>, nameoff: u32, val: &[u8]| {
            push_u32(buf, 3);
            push_u32(buf, val.len() as u32);
            push_u32(buf, nameoff);
            buf.extend_from_slice(val);
            while !buf.len().is_multiple_of(4) {
                buf.push(0);
            }
        };
        let u32_pair = |a: u32, b: u32| -> [u8; 8] {
            let mut out = [0u8; 8];
            out[0..4].copy_from_slice(&a.to_be_bytes());
            out[4..8].copy_from_slice(&b.to_be_bytes());
            out
        };

        begin(&mut st, "");
        prop(&mut st, p_compat, b"panasonic,gerdac-hwe\0");
        begin(&mut st, "chosen");
        prop(&mut st, p_stdout, b"serial0:115200n8\0");
        prop(&mut st, p_usable, &u32_pair(0xa6000000, 0x09c00000));
        end(&mut st);
        begin(&mut st, "aliases");
        prop(&mut st, p_serial0, b"/serial@9c01c200\0");
        end(&mut st);
        begin(&mut st, "memory@a6000000");
        prop(&mut st, p_reg, &u32_pair(0xa6000000, 0x09c00000));
        end(&mut st);
        begin(&mut st, "mn_nor@1");
        for (i, (label, off, sz)) in [
            ("kernel", 0x000000u32, 0xb90000u32),
            ("rootfs", 0xb90000, 0x1400000),
            ("data", 0x2010000, 0x1ae0000),
            ("log", 0x3af0000, 0x100000),
            ("RWtest", 0x3bf0000, 0x8000),
            ("header", 0x3bf8000, 0x8000),
            ("image", 0x3c00000, 0x400000),
        ]
        .into_iter()
        .enumerate()
        {
            begin(&mut st, &format!("partition@{i}"));
            let mut l = label.as_bytes().to_vec();
            l.push(0);
            prop(&mut st, p_label, &l);
            prop(&mut st, p_reg, &u32_pair(off, sz));
            end(&mut st);
        }
        end(&mut st);
        end(&mut st);
        push_u32(&mut st, 9);

        let off_rsv = 40u32;
        let off_struct = off_rsv + 16;
        let off_strings = off_struct + st.len() as u32;
        let totalsize = off_strings + strings.len() as u32;
        let mut dtb = Vec::with_capacity(totalsize as usize);
        for v in [
            0xd00dfeed,
            totalsize,
            off_struct,
            off_strings,
            off_rsv,
            17,
            16,
            1, // boot_cpuid_phys = 1
            strings.len() as u32,
            st.len() as u32,
        ] {
            push_u32(&mut dtb, v);
        }
        dtb.extend_from_slice(&[0u8; 16]);
        dtb.extend_from_slice(&st);
        dtb.extend_from_slice(&strings);
        dtb
    }

    #[test]
    fn linux6_dry_run_validation() {
        let z_arm = synthetic_linux6_zimage(4096, false);
        let z_thumb = synthetic_linux6_zimage(4096, true);
        validate_linux6_zimage(&z_arm).unwrap();
        validate_linux6_zimage(&z_thumb).unwrap();

        let z_big = synthetic_linux6_zimage(ZIMAGE_SLOT + 1, true);
        assert!(validate_linux6_zimage(&z_big).is_err());
        let mut z_bad_magic = z_thumb.clone();
        z_bad_magic[0x24] ^= 1;
        assert!(validate_linux6_zimage(&z_bad_magic).is_err());
        let mut z_bad_nop = z_thumb.clone();
        z_bad_nop[0] ^= 1;
        assert!(validate_linux6_zimage(&z_bad_nop).is_err());

        let dtb = synthetic_linux6_dtb();
        assert!(dtb.len() <= FDT_SLOT);
        crate::board::validate_linux6_dtb(&dtb).unwrap();
        let mut dtb_cpu0 = dtb.clone();
        dtb_cpu0[28..32].copy_from_slice(&0u32.to_be_bytes());
        assert!(crate::board::validate_linux6_dtb(&dtb_cpu0).is_err());
        let mut dtb_bad_magic = dtb.clone();
        dtb_bad_magic[0] ^= 1;
        assert!(crate::board::validate_linux6_dtb(&dtb_bad_magic).is_err());
        let mut dtb_oversized = vec![0u8; FDT_SLOT + 1];
        dtb_oversized[..dtb.len()].copy_from_slice(&dtb);
        dtb_oversized[4..8].copy_from_slice(&((FDT_SLOT + 1) as u32).to_be_bytes());
        assert!(crate::board::validate_linux6_dtb(&dtb_oversized).is_err());

        if !Path::new(crate::AVH).is_file() {
            return;
        }
        let original = crate::checked_image().unwrap();
        // Stock 3.14 DTB lacks linux,usable-memory-range and boot_cpuid_phys = 1.
        assert!(crate::board::validate_linux6_dtb(&original[FDT..FDT + 2520]).is_err());

        let mut packed =
            compose_linux6_dry_run(&original, &z_thumb, &dtb, &original[ROOT..TAIL], None, 820)
                .unwrap();
        verify_linux6(&packed, 8, 11, 820).unwrap();
        assert!(verify(&packed).is_err());

        let bumped = compose_linux6_dry_run(
            &original,
            &z_arm,
            &dtb,
            &original[ROOT..TAIL],
            Some((8, 29)),
            833,
        )
        .unwrap();
        verify_linux6(&bumped, 8, 29, 833).unwrap();
        assert!(verify_linux6(&bumped, 8, 11, 820).is_err());

        // Nonzero slot padding or single-bit corruption in Part 1 must be rejected.
        for offset in [
            MAP + 0x44,
            MAP + 0x48 + 8,
            MAP + 0x48 + 4 * 24,
            ZIMAGE + 0x24,
            ZIMAGE + z_thumb.len(),
            FDT,
            FDT + dtb.len(),
            ROOT + 456,
            TAIL,
            END - 1,
        ] {
            packed[offset] ^= 1;
            assert!(
                verify_linux6(&packed, 8, 11, 820).is_err(),
                "accepted Linux 6 corruption at {offset:#x}"
            );
            packed[offset] ^= 1;
        }

        // Reject oversized slots and out-of-range Part 1 versions.
        assert!(compose_linux6_dry_run(
            &original,
            &z_big,
            &dtb,
            &original[ROOT..TAIL],
            None,
            820
        )
        .is_err());
        assert!(compose_linux6_dry_run(
            &original,
            &z_thumb,
            &dtb_oversized,
            &original[ROOT..TAIL],
            None,
            820
        )
        .is_err());
        assert!(compose_linux6_dry_run(
            &original,
            &z_thumb,
            &dtb,
            &original[ROOT..=TAIL],
            None,
            820
        )
        .is_err());
        assert!(compose_linux6_dry_run(
            &original,
            &z_thumb,
            &dtb,
            &original[ROOT..TAIL],
            None,
            819
        )
        .is_err());
        assert!(compose_linux6_dry_run(
            &original,
            &z_thumb,
            &dtb,
            &original[ROOT..TAIL],
            None,
            10000
        )
        .is_err());
    }
}
