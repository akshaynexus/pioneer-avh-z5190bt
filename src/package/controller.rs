//! Optional final assembly for a board integrator. A UI object, stock image,
//! screenshots, and test executables are never accepted as a controller ROM.
//! Layout and provenance checks cannot prove execution or update acceptance.
pub mod native;
use super::{check, sha, sums, verify, word, Result, NAME, PARTS};
use object::{
    elf::{PF_X, PT_DYNAMIC, PT_INTERP, PT_LOAD},
    read::elf::{ElfFile32, ProgramHeader},
    Architecture, Object, ObjectKind, ObjectSymbol, SymbolKind,
};
use serde_json::json;
use std::{env, fs, path::Path, process::Command};

const BASE: usize = 0x2010_0000;
const BYTES: usize = 31 * 1024 * 1024;
const START: usize = PARTS[0].payload;
const STOP: usize = PARTS[0].end;
const TABLE: usize = PARTS[0].start + 0x58;
const META: usize = 0x100;
const REQUIRED: [&str; 7] = [
    "material_run",
    "material_memory",
    "material_board_fault",
    "material_event",
    "material_start",
    "material_blit",
    "material_audio",
];
fn base(stock: &[u8]) -> Result<()> {
    verify(stock)?;
    check(
        sha(stock) == crate::SHA
            && STOP - START == BYTES
            && word(stock, 0x1850) == BASE
            && word(stock, 0x1854) == BYTES
            && word(stock, 0x1858) == 0x200,
        "Unexpected application map. Only the pinned India 8.11 release is supported",
    )
}
fn payload(stock: &[u8], rom: &[u8]) -> Result<()> {
    check(
        rom.len() == BYTES,
        "The input must be the complete 31 MiB application ROM",
    )?;
    check(
        rom[BYTES - META..] == stock[STOP - META..STOP],
        "Product or version trailer differs from CVJ2791-G 8.11",
    )?;
    check(
        rom != &stock[START..STOP],
        "The stock controller does not contain Material",
    )
}
#[derive(Clone, Copy)]
struct Span {
    run: usize,
    offset: usize,
    len: usize,
    exec: bool,
}
impl Span {
    fn contains(self, addr: usize, size: usize) -> Option<usize> {
        let delta = addr.checked_sub(self.run)?;
        if delta.checked_add(size)? > self.len {
            return None;
        }
        self.offset.checked_add(delta)
    }
}
/// Check a complete, symbol-bearing board link against the packer's ROM.
/// Load addresses belong to this build convention. No placement is guessed.
fn linked(bytes: &[u8], rom: &[u8], source: &str) -> Result<Vec<Span>> {
    let elf = ElfFile32::<object::Endianness>::parse(bytes)?; // require a 32-bit board link
    check(
        elf.kind() == ObjectKind::Executable
            && elf.is_little_endian()
            && elf.architecture() == Architecture::Arm
            && elf.entry() == BASE as u64,
        "Expected an ARM32 board executable at the 8.11 application base",
    )?;
    check(
        source.len() == 64
            && source.bytes().all(|b| b.is_ascii_hexdigit())
            && source.bytes().any(|b| b != b'0'),
        "Invalid source fingerprint",
    )?;
    let endian = elf.endian();
    let mut spans: Vec<Span> = Vec::new();
    for part in elf.elf_program_headers() {
        match part.p_type(endian) {
            PT_INTERP | PT_DYNAMIC => {
                return Err(
                    "A Linux or dynamically linked application is not a controller ROM".into(),
                )
            }
            PT_LOAD => (),
            _ => continue,
        }
        let len = part.p_filesz(endian) as usize;
        if len == 0 {
            continue;
        }
        let offset = (part.p_paddr(endian) as usize)
            .checked_sub(BASE)
            .ok_or("Segment below the controller region")?;
        let run = part.p_vaddr(endian) as usize;
        let range = offset..offset.checked_add(len).ok_or("ROM range overflow")?;
        check(
            len <= part.p_memsz(endian) as usize
                && run.checked_add(len).is_some()
                && spans.iter().all(|s| {
                    (s.offset + s.len <= offset || range.end <= s.offset)
                        && (s.run + s.len <= run || run + len <= s.run)
                }),
            "Malformed or overlapping load segments",
        )?;
        let src = part
            .data(endian, bytes)
            .map_err(|_| "Missing ELF segment")?;
        check(
            rom.get(range) == Some(src),
            "Board link and ROM bytes disagree",
        )?;
        spans.push(Span {
            run,
            offset,
            len,
            exec: part.p_flags(endian) & PF_X != 0,
        });
    }
    check(
        spans
            .iter()
            .any(|s| s.exec && s.run == BASE && s.offset == 0 && s.len >= 32),
        "Missing controller startup segment",
    )?;
    for name in REQUIRED.into_iter().chain(["MATERIAL_SOURCE"]) {
        let sym = elf
            .symbol_by_name(name)
            .ok_or_else(|| format!("Board link lacks {name}"))?;
        let tag = name == "MATERIAL_SOURCE";
        check(
            sym.is_definition()
                && sym.is_global()
                && sym.size() != 0
                && sym.kind()
                    == if tag {
                        SymbolKind::Data
                    } else {
                        SymbolKind::Text
                    },
            "Invalid receiver symbol",
        )?;
        // Ignore Thumb's function state bit when mapping its ROM bytes.
        let addr = if tag {
            sym.address()
        } else {
            sym.address() & !1
        } as usize;
        let off = spans
            .iter()
            .filter(|s| tag || s.exec)
            .find_map(|s| s.contains(addr, sym.size() as usize))
            .ok_or("Application symbol outside a ROM segment")?;
        if tag {
            check(
                sym.size() == 64 && rom.get(off..off + 64) == Some(source.as_bytes()),
                "Board link was built with a different Material source tree",
            )?;
        }
    }
    spans.sort_unstable_by_key(|s| s.offset);
    Ok(spans)
}
/// Resources modified alongside the executable must also be present in the
/// link. Padding and bytes not owned by any load segment remain stock.
fn covered(original: &[u8], rom: &[u8], spans: &[Span]) -> Result<()> {
    check(original.len() == rom.len(), "Different controller sizes")?;
    let mut last = 0;
    for s in spans {
        let end = s.offset.checked_add(s.len).ok_or("Segment overflow")?;
        check(
            last <= s.offset && end <= rom.len() && original[last..s.offset] == rom[last..s.offset],
            "Unmapped controller bytes differ",
        )?;
        last = end;
    }
    check(
        original[last..] == rom[last..],
        "Unmapped controller tail differs",
    )
}
fn replace(original: &[u8], rom: &[u8]) -> Result<Vec<u8>> {
    verify(original)?;
    check(rom.len() == BYTES, "Missing controller bytes")?;
    let mut next = original.to_vec();
    next[START..STOP].copy_from_slice(rom);
    let fields = sums(&next, PARTS[0]).collect::<Vec<_>>();
    for (i, n) in fields.into_iter().enumerate() {
        next[TABLE + 4 * i..TABLE + 4 * i + 4].copy_from_slice(&n.to_le_bytes());
    }
    verify(&next)?;
    Ok(next)
}
fn readback(stock: &[u8], next: &[u8], rom: &[u8]) -> Result<()> {
    verify(next)?;
    check(
        next[..TABLE] == stock[..TABLE]
            && next[TABLE + 4 * 31..START] == stock[TABLE + 4 * 31..START]
            && next[START..STOP] == *rom
            && next[STOP - META..] == stock[STOP - META..],
        "Unexpected update bytes outside the controller and its sums",
    )?;
    check(
        replace(next, &stock[START..STOP])? == stock,
        "Could not reconstruct the pinned stock file",
    )
}
fn file(path: &Path, min: u64, max: u64) -> Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)?;
    check(
        meta.is_file() && (min..=max).contains(&meta.len()),
        "Expected a bounded regular board file",
    )?;
    Ok(fs::read(path)?)
}

pub fn build() -> Result<()> {
    let dir=env::var_os("AVH_BOARD").ok_or(
        "No controller build. AVH_BOARD must contain the real board-linked application.elf and application.rom with the Pioneer startup, drivers and Material. No AVH was created.")?;
    let dir = Path::new(&dir);
    let rom = file(&dir.join("application.rom"), BYTES as u64, BYTES as u64)?;
    let elf = file(&dir.join("application.elf"), 52, 256 * 1024 * 1024)?;
    let stock = crate::checked_image()?;
    base(&stock)?;
    payload(&stock, &rom)?;
    let source = String::from_utf8(crate::run(Command::new("tools/source.sh").arg("--digest"))?)?;
    let source = source.trim();
    let spans = linked(&elf, &rom, source)?;
    covered(&stock[START..STOP], &rom, &spans)?;
    let image = replace(&stock, &rom)?;
    readback(&stock, &image, &rom)?;
    let key = sha(&image);
    check(
        fs::symlink_metadata("Builds")?.is_dir(),
        "Missing local build directory",
    )?;
    let dir = Path::new("Builds").join(format!("AVH-Z5190BT-controller-{}", &key[..16]));
    fs::create_dir(&dir)?;
    let pending = dir.join("engineering-image.partial");
    fs::write(&pending, &image)?;
    let result = fs::read(&pending)?;
    readback(&stock, &result, &rom)?;
    check(result == image, "Controller image readback failed")?;
    let report = json!({
        "component":"full board-linked controller","sha256":key,"file":NAME,
        "source_sha256":source,"application_elf_sha256":sha(&elf),"application_rom_sha256":sha(&rom),
        "base_sha256":crate::SHA,"base_region_assumed":"India /XNID","version_unchanged":"8.11",
        "linux_unchanged":true,"sums_verified":37,"stock_file_round_trip":true,
        "hardware_validated":false,"boot_verified":false,"updater_acceptance":null,
        "physical_recovery":null,"recommended_for_usb":false
    });
    fs::write(dir.join("DO-NOT-FLASH.txt"),"Engineering assembly only. Physical startup, update acceptance and independent recovery have not been established. Keep off USB.\n")?;
    fs::write(
        dir.join("controller.json"),
        serde_json::to_string_pretty(&report)? + "\n",
    )?;
    fs::write(dir.join("SHA256SUMS"), format!("{key}  {NAME}\n"))?;
    fs::rename(pending, dir.join(NAME))?;
    println!(
        "Verified controller container in {}. Hardware unverified. Keep off USB.",
        dir.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cannot_use_objects_or_arbitrary_bytes() {
        assert!(linked(b"not an executable", &[], "").is_err());
        assert!(linked(include_bytes!("../../panel/port/material_home.h"), &[], "").is_err());
        let span = Span {
            offset: 9,
            run: BASE,
            len: 66,
            exec: true,
        };
        assert_eq!(span.contains(BASE + 2, 64), Some(11));
        assert_eq!(span.contains(BASE + 3, 64), None);
        assert_eq!(span.contains(BASE - 1, 0), None);
        assert_eq!(span.contains(BASE + 5, usize::MAX), None);
    }
    // Tiny, inert ELF with a single file-backed segment. No ARM instructions,
    // valid startup vectors, receiver file, third-party tools or real ROM.
    fn link_fixture() -> (Vec<u8>, Vec<u8>, String) {
        fn put(data: &mut [u8], i: usize, n: usize) {
            data[i..i + 4].copy_from_slice(&(n as u32).to_le_bytes());
        }
        const CODE: usize = 128;
        const SYMS: usize = 256;
        const STR: usize = 512;
        const SHDR: usize = 1024;
        let mut bytes = vec![0u8; SHDR + 4 * 40];
        let source = "bc".repeat(32);
        bytes[..7].copy_from_slice(b"\x7fELF\x01\x01\x01");
        let names = b"\x00.code\x00.symtab\x00.strtab\x00";
        bytes[STR..STR + names.len()].copy_from_slice(names);
        let mut name = names.len();
        for (i, id) in REQUIRED.into_iter().chain(["MATERIAL_SOURCE"]).enumerate() {
            let sym = SYMS + (1 + i) * 16;
            let tag = id == "MATERIAL_SOURCE";
            put(&mut bytes, sym, name);
            put(&mut bytes, sym + 4, BASE + if tag { 64 } else { 4 * i });
            put(&mut bytes, sym + 8, if tag { 64 } else { 4 });
            put(&mut bytes, sym + 12, if tag { 0x10011 } else { 0x10012 });
            bytes[STR + name..STR + name + id.len()].copy_from_slice(id.as_bytes());
            name += id.len() + 1;
        }
        let mut fields = |start, values: &[usize]| {
            for (i, &v) in values.iter().enumerate() {
                put(&mut bytes, start + 4 * i, v);
            }
        };
        fields(
            16,
            &[
                0x280002, 1, BASE, 52, SHDR, 0x05000000, 0x200034, 0x280001, 0x30004,
            ],
        );
        fields(52, &[1, CODE, BASE, BASE, 128, 128, 5, 4]);
        fields(SHDR + 40, &[1, 1, 6, BASE, CODE, 128, 0, 0, 4, 0]);
        fields(
            SHDR + 80,
            &[7, 2, 0, 0, SYMS, (REQUIRED.len() + 2) * 16, 3, 1, 4, 16],
        );
        fields(SHDR + 120, &[15, 3, 0, 0, STR, name, 0, 0, 1, 0]);
        bytes[CODE + 64..CODE + 128].copy_from_slice(source.as_bytes());
        let mut memory = bytes[CODE..CODE + 128].to_vec();
        memory.resize(256, 0xff);
        (bytes, memory, source)
    }
    #[test]
    fn board_link_checks_source_image_and_placement() {
        let (elf, mut rom, source) = link_fixture();
        let spans = linked(&elf, &rom, &source).unwrap();
        assert_eq!(spans.len(), 1);
        let stock = vec![0xff; rom.len()];
        covered(&stock, &rom, &spans).unwrap();
        assert!(linked(&elf, &rom, &"a".repeat(64)).is_err());
        rom[48] ^= 1;
        assert!(linked(&elf, &rom, &source).is_err());
        rom[48] ^= 1;
        rom[170] ^= 1;
        assert!(covered(&stock, &rom, &spans).is_err());
        for index in [4, 16, 18, 24, 52, 64, 68, 76, 256 + 16 + 12] {
            let mut invalid = elf.clone();
            invalid[index] ^= 1;
            assert!(linked(&invalid, &rom, &source).is_err(), "field {index}");
        }
    }
    #[test]
    fn controller_container_roundtrip_in_memory() {
        if !Path::new(crate::AVH).exists() {
            return;
        }
        let stock = crate::checked_image().unwrap();
        base(&stock).unwrap();
        assert!(payload(&stock, &stock[START..STOP]).is_err());
        let mut data = stock[START..STOP].to_vec();
        assert!(payload(&stock, &data[..BYTES - 4]).is_err());
        data[BYTES - 3] ^= 1;
        assert!(payload(&stock, &data).is_err());
        data[BYTES - 3] ^= 1;
        // Exercise every word-sum boundary with an in-memory test pattern.
        // This does not run the writer and emits no image.
        for n in 0..31 {
            data[(n + 1) * 1024 * 1024 - 512] ^= 1;
        }
        payload(&stock, &data).unwrap();
        let mut package = replace(&stock, &data).unwrap();
        assert!((0..31).all(|n| word(&stock, TABLE + 4 * n) != word(&package, TABLE + 4 * n)));
        readback(&stock, &package, &data).unwrap();
        package[STOP + 5000] ^= 1;
        assert!(readback(&stock, &package, &data).is_err());
        assert!(linked(b"", &data, "").is_err());
    }
}
