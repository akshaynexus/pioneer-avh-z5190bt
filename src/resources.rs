//! Optional stock reference export. No re-encoding or writes to the AVH image.
use crate::{
    check,
    inspect::{self, half, word, ROOTFS},
    sha, Result,
};
use std::{fmt::Write, fs, path::Path};
const DESC: usize = 0x797ef8;
const PAL: usize = 0xf01a00;
const BIAS: usize = 0x20100000 - 0x1a00;
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

fn label(i: usize) -> &'static str {
    match i {
        0 => "EQ icon",
        1555 => "Pioneer loading screen",
        1556 => "Carrozzeria screen",
        1619 => "Media interface artwork",
        1622 => "Color gradient",
        1623 => "Geometric background",
        1624 => "Brushed metal",
        1625 => "Diagonal light",
        1626 => "Neon grid",
        1672 => "Wave background",
        1699 => "Dotted background",
        3085 => "Blue halftone",
        3124 => "Android Auto sample",
        3125 | 3126 => "CarPlay NEX sample",
        3127 | 3128 => "CarPlay AV sample",
        other if other <= 3085 => "UI graphic",
        _ => "Demonstration image",
    }
}
/// LSB-first flags. The reference is a ring position rather than a distance.
/// Overlapping runs can reference bytes emitted earlier in the same run.
fn unpack(src: &[u8], n: usize) -> Result<(Vec<u8>, usize)> {
    let mut ring = [b' '; 4096];
    let mut head = 4096 - 18;
    let mut out = Vec::with_capacity(n);
    let mut iter = src.iter().copied();
    let mut next = || iter.next().ok_or("Truncated LZSS run");
    while out.len() < n {
        let flags = next()?;
        for i in 0..8 {
            if flags & (1 << i) != 0 {
                let ch = next()?;
                out.push(ch);
                ring[head] = ch;
                head = (head + 1) & 4095;
            } else {
                let val = next()? as usize;
                let ctl = next()? as usize;
                let len = 3 + (ctl & 15);
                let start = val | ((ctl & 240) << 4);
                check(out.len() + len <= n, "LZSS run exceeds dimensions")?;
                for k in 0..len {
                    let ch = ring[(start + k) & 4095];
                    out.push(ch);
                    ring[head] = ch;
                    head = (head + 1) & 4095;
                }
            }
            if out.len() == n {
                break;
            }
        }
    }
    Ok((out, src.len() - iter.len()))
}
fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32fast::hash(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}
fn png(w: usize, h: usize, indices: &[u8], bgra: &[u8]) -> Vec<u8> {
    let mut out = PNG.to_vec();
    let mut header = (w as u32).to_be_bytes().to_vec();
    header.extend((h as u32).to_be_bytes());
    header.extend([8, 3, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &header);
    let mut rgb = Vec::with_capacity(768);
    let mut alpha = Vec::with_capacity(256);
    for c in bgra.as_chunks::<4>().0 {
        rgb.extend([c[2], c[1], c[0]]);
        alpha.push(c[3])
    }
    chunk(&mut out, b"PLTE", &rgb);
    chunk(&mut out, b"tRNS", &alpha);
    let mut raw = Vec::with_capacity(indices.len() + h);
    for row in indices.chunks_exact(w) {
        raw.push(0);
        raw.extend_from_slice(row)
    }
    chunk(
        &mut out,
        b"IDAT",
        &miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6),
    );
    chunk(&mut out, b"IEND", &[]);
    out
}
fn banks(d: &[u8]) -> Result<Vec<(usize, usize)>> {
    check(
        (word(d, 0x7aa450), word(d, 0x7aa454)) == (2297, 789),
        "Sprite count changed",
    )?;
    check(
        0x225f400 + word(d, 0x225f400 + 40).next_multiple_of(4096) == 0x354b400,
        "Tail location",
    )?;
    let first = |i: usize| PAL + word(d, 0x794eb0 + i * 4);
    let tail = |i: usize| {
        if i == 789 {
            d.len()
        } else {
            0x354b400 + word(d, 0x7972a0 + i * 4)
        }
    };
    let mut pairs = Vec::new();
    for i in 0..2296 {
        pairs.push((first(i), first(i + 1)))
    }
    for i in 0..789 {
        pairs.push((tail(i), tail(i + 1)))
    }
    pairs.push((first(2296), 0x14d8e8c));
    Ok(pairs)
}
fn export_ui(d: &[u8], dir: &Path) -> Result<()> {
    for name in ["ui", "samples", "other"] {
        fs::create_dir_all(dir.join(name))?
    }
    let ranges = banks(d)?;
    check(
        (0..596).all(|i| word(d, 0x794550 + 4 * i) == i * 1024),
        "Palette references changed",
    )?;
    fs::write(dir.join("palettes.bgra"), &d[PAL..PAL + 596 * 1024])?;
    let mut csv=String::from("id,name,width,height,encoding,offset,stored_bytes,palette,palette_offset,file,export_sha256\n");
    for i in 0..3129 {
        let off = DESC + 24 * i;
        let (kind, w, h) = (word(d, off), half(d, off + 4), half(d, off + 6));
        let (n, ptr, stride, palette) = (
            word(d, off + 8),
            word(d, off + 12),
            word(d, off + 16),
            word(d, off + 20),
        );
        check(
            n == stride * h && (1..=840).contains(&w) && (1..=480).contains(&h),
            "Image geometry",
        )?;
        let (a, used, pal, encoding, path, blob) = if kind == 2 {
            check(
                stride == w && ptr == 0 && palette < 596,
                "Palette or stride",
            )?;
            let &(a, end) = ranges.get(i).ok_or("Unknown sprite bank")?;
            let (indices, used) = unpack(d.get(a..end).ok_or("Bad sprite span")?, n)?;
            let remaining = end - a - used;
            check(
                remaining <= 3 || (i == 3084 && remaining == 149),
                "Unexpected padding",
            )?;
            let base = PAL + palette * 1024;
            (
                a,
                used,
                format!("{palette},{base:#010x}"),
                "LZSS",
                format!("ui/{i:04}.png"),
                png(w, h, &indices, &d[base..base + 1024]),
            )
        } else {
            check(
                matches!(kind, 8 | 9) && stride == 2 * w,
                "Invalid demo descriptor",
            )?;
            let a = ptr - BIAS;
            let end = if i == 3128 {
                0x18e2438
            } else {
                word(d, off + 36) - BIAS
            };
            let buf = &d[a..end];
            let size = buf.iter().rposition(|x| *x != 0).ok_or("Empty demo")? + 1;
            let (header, trailer, ext, enc): (&[u8], &[u8], _, _) = if kind == 8 {
                (b"\xff\xd8", b"\xff\xd9", "jpg", "JPG")
            } else {
                (PNG, b"IEND\xaeB\x60\x82", "png", "PNG")
            };
            check(
                buf.starts_with(header) && buf[..size].ends_with(trailer),
                "Bad demo image",
            )?;
            (
                a,
                size,
                ",".to_string(),
                enc,
                format!("samples/{i:04}.{ext}"),
                buf[..size].to_vec(),
            )
        };
        fs::write(dir.join(&path), &blob)?;
        writeln!(
            csv,
            "{i},{},{w},{h},{encoding},{a:#010x},{used},{pal},{path},{}",
            label(i),
            sha(&blob)
        )?;
    }
    fs::write(dir.join("graphics.csv"), csv)?;
    fs::write(
        dir.join("other/00591780.png"),
        &d[0x591780..0x591780 + 4702],
    )?;
    fs::write(
        dir.join("other/005af1e0.bmp"),
        &d[0x5af1e0..0x5af1e0 + 6206],
    )?;
    println!("Exported 3,086 indexed graphics, 43 sample pictures, and two separate bitmaps.");
    Ok(())
}
pub fn evidence(d: &[u8], dir: &Path) -> Result<()> {
    let mut result = String::new();
    for term in [
        "AVH-Z5190BT",
        "GERDAVER:08.11",
        "USB_DETECTOR:Carplay connect",
        "/opt/icon/OEMicons_Pioneer_256x256.png",
        "/opt/data/BT_Ringtone.WAV",
    ] {
        let p = d
            .windows(term.len())
            .position(|x| x == term.as_bytes())
            .ok_or("Missing application literal")?;
        writeln!(result, "AVH {p:#010x}  {term}")?;
    }
    for path in [
        "usr/bin/funcmng",
        "usr/bin/airplayclient",
        "usr/lib/libAirPlay.so",
    ] {
        let data = inspect::squash(&["-cat", ROOTFS, path])?;
        for text in data
            .split(|&c| !(32..127).contains(&c))
            .filter(|s| s.len() >= 5)
        {
            let s = std::str::from_utf8(text)?;
            let lc = s.to_ascii_lowercase();
            if ["carplay usb", "oemicon", "wifims"]
                .iter()
                .any(|word| lc.contains(word))
                || lc
                    .split_once("carplay_")
                    .is_some_and(|(_, t)| t.contains("usb"))
            {
                writeln!(result, "/{path}  {s}")?;
            }
        }
    }
    fs::write(dir.join("carplay-evidence.txt"), result)?;
    Ok(())
}
pub fn extract(d: &[u8]) -> Result<()> {
    let dir = Path::new("analysis/resources");
    inspect::analyze(d)?;
    export_ui(d, dir)?;
    let names = fs::read_to_string(dir.join("filesystem-list.txt"))?;
    let mut icons: Vec<_> = names
        .lines()
        .filter_map(|l| l.split("squashfs-root/").nth(1))
        .filter(|p| p.starts_with("opt/icon/") && p.ends_with(".png"))
        .collect();
    check(icons.len() == 10, "Icons changed")?;
    icons.push("opt/data/BT_Ringtone.WAV");
    for name in icons {
        let path = dir.join(name);
        fs::create_dir_all(path.parent().unwrap())?;
        let content = inspect::squash(&["-cat", ROOTFS, name])?;
        check(
            if name.ends_with(".png") {
                content.starts_with(PNG)
            } else {
                content.starts_with(b"RIFF")
                    && half(&content, 22) == 1
                    && word(&content, 24) == 22050
                    && half(&content, 34) == 16
            },
            "Media format changed",
        )?;
        fs::write(path, content)?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ring_copy() {
        let encoded = [1, b'Q', 0xee, 0xff, 0x00, 0x04];
        assert_eq!(unpack(&encoded, 26).unwrap(), (vec![b'Q'; 26], 6));
        assert!(unpack(&encoded, 25).is_err());
        assert!(unpack(&encoded[..4], 26).is_err());
        assert_eq!(unpack(&[0, 0, 0], 3).unwrap().0, b"   ");
    }
}
