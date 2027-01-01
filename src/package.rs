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
pub(crate) const ROOT: usize = 0x225f400;
const TAIL: usize = 0x354b400;
const SUMS: usize = LINUX + 0x58;
const END: usize = 0x35cbc00;
const CHECKS: usize = 6;
pub const NAME: &str = "CVJ2791-G.avh";
pub const DIR: &str = "out/experimental-container";
pub const FILE: &str = "out/experimental-container/CVJ2791-G.avh";
pub const RUNTIME: &str = "out/avh-runtime.squashfs";
pub const REPORT: &str = "analysis/experimental-container.json";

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

fn structure_versions(data: &[u8], major: u8, minor: u8, part1_ver: u32) -> Result<()> {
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
    crate::inspect::boot_sizes(data)?;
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
fn structure(data: &[u8]) -> Result<()> {
    structure_versions(data, 8, 11, PARTS[1].kind as u32)
}
pub(crate) fn verify_versions(data: &[u8], major: u8, minor: u8, part1_ver: u32) -> Result<()> {
    structure_versions(data, major, minor, part1_ver)?;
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
}
