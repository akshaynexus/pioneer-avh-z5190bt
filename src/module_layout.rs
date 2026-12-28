//! Read the module descriptor emitted by the ARM toolchain. Three fields can
//! rule out a build, but matching them cannot prove the rest of its ABI.
use crate::{
    check,
    inspect::{half, word},
    Result,
};
use serde_json::json;
use std::{collections::BTreeMap, fs};

#[derive(Debug, PartialEq)]
struct Layout {
    size: usize,
    init: Option<usize>,
    exit: Option<usize>,
}

fn describe(elf: &[u8]) -> Result<Layout> {
    check(
        elf.len() > 52 && elf.starts_with(b"\x7fELF\x01\x01") && half(elf, 18) == 40,
        "Expected ARM ELF32 LE",
    )?;
    let table = word(elf, 32);
    let len = half(elf, 46);
    let count = half(elf, 48);
    check(
        len == 40 && count != 0 && table + len * count <= elf.len(),
        "ELF section table",
    )?;
    let section = |i: usize| -> Result<&[u8]> {
        check(i < count, "Section index")?;
        let head = table + len * i;
        let off = word(elf, head + 16);
        let size = word(elf, head + 20);
        elf.get(off..off + size)
            .ok_or_else(|| "Section outside ELF".into())
    };
    let labels = section(half(elf, 50))?;
    let name = |i: usize| -> Result<&str> {
        let off = word(elf, table + len * i);
        let bytes = labels.get(off..).ok_or("Section label")?;
        Ok(std::str::from_utf8(
            bytes.split(|b| *b == 0).next().unwrap_or_default(),
        )?)
    };
    let mut size = None;
    let mut init = None;
    let mut exit = None;
    for i in 0..count {
        match name(i)? {
            ".gnu.linkonce.this_module" => size = Some(section(i)?.len()),
            ".rel.gnu.linkonce.this_module" => {
                let sym_index = word(elf, table + len * i + 24);
                let syms = section(sym_index)?;
                let names = section(word(elf, table + len * sym_index + 24))?;
                for entry in section(i)?.as_chunks::<8>().0 {
                    let symbol = (word(entry, 4) >> 8) * 16;
                    let label = word(syms.get(symbol..symbol + 16).ok_or("Symbol index")?, 0);
                    let text = names.get(label..).ok_or("Symbol name")?;
                    if text.starts_with(b"init_module\0") {
                        init = Some(word(entry, 0))
                    }
                    if text.starts_with(b"cleanup_module\0") {
                        exit = Some(word(entry, 0))
                    }
                }
            }
            _ => {}
        }
    }
    Ok(Layout {
        size: size.ok_or("Missing module descriptor")?,
        init,
        exit,
    })
}

pub fn compare(read: impl Fn(&str) -> Result<Vec<u8>>) -> Result<serde_json::Value> {
    let baseline = Layout {
        size: 0x178,
        init: Some(0xd8),
        exit: Some(0x170),
    };
    let mut entries = BTreeMap::new();
    let mut same = true;
    for path in [
        "extra/gerda_pcm.ko",
        "extra/iscdrv.ko",
        "extra/vpu.ko",
        "kernel/drivers/usb/gadget/g_carplay.ko",
        "drivers/reference/brcmfmac.ko",
        "drivers/reference/brcmutil.ko",
        "drivers/reference/usbip-core.ko",
        "drivers/reference/vhci-hcd.ko",
    ] {
        let bytes = if path.starts_with("drivers/") {
            fs::read(path)?
        } else {
            read(&format!("lib/modules/3.14.19/{path}"))?
        };
        let got = describe(&bytes)?;
        // brcmutil is a pure support library with no init or exit relocation.
        same &= if path.ends_with("/brcmutil.ko") {
            got.size == baseline.size && got.init.is_none() && got.exit.is_none()
        } else {
            got == baseline
        };
        entries.insert(
            path,
            json!({"bytes":got.size,"init_offset":got.init,"exit_offset":got.exit}),
        );
    }
    Ok(json!({"descriptor_match":same,"layout":entries}))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reference_layout() {
        let b = fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/drivers/reference/brcmfmac.ko"
        ))
        .unwrap();
        assert_eq!(
            describe(&b).unwrap(),
            Layout {
                size: 376,
                init: Some(216),
                exit: Some(368)
            }
        );
        assert!(describe(&b[..52]).is_err());
    }
}
