// Rasterize common sizes once on the build host. Store immutable alpha masks
// in XIP so the controller needs neither a bigger heap nor floating-point
// outline rasterization for each new page.
use ab_glyph::{point, Font, FontRef, ScaleFont};
use std::{env, fmt::Write, fs, path::PathBuf};

fn main() {
    let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let mut masks = Vec::new();
    let mut index = String::from("&[\n");
    let mut rows = Vec::new();
    for (face, name) in ["roboto-400", "roboto-500", "symbols"].iter().enumerate() {
        let path = format!("../third_party/material/{name}.ttf");
        println!("cargo:rerun-if-changed={path}");
        let bytes = fs::read(path).unwrap();
        let font = FontRef::try_from_slice(&bytes).unwrap();
        let mut chars: Vec<_> = if face == 2 {
            font.codepoint_ids()
                .map(|(_, ch)| ch)
                .filter(|&c| c >= '\u{e000}')
                .collect()
        } else {
            (' '..='~').chain(['·', '–', '—', '…', '−', '°']).collect()
        };
        chars.sort_unstable();
        chars.dedup();
        let sizes: &[u8] = match face {
            0 => &[14, 15, 16, 17, 18, 19, 20, 22, 24, 27, 30],
            // Keep Settings headings and page titles out of the runtime
            // glyph cache even after navigating the entire catalog.
            1 => &[13, 14, 15, 16, 17, 18, 19, 20, 22, 24, 28, 30],
            _ => &[18, 20, 22, 24, 25, 26, 28, 32, 40],
        };
        for &size in sizes {
            let scale =
                f32::from(size) * font.height_unscaled() / font.units_per_em().unwrap_or(1000.);
            let f = font.as_scaled(scale);
            for &ch in &chars {
                let id = f.glyph_id(ch);
                if id.0 == 0 {
                    continue;
                }
                let offset = masks.len();
                let mut bounds = [0i8; 4];
                if let Some(outline) =
                    f.outline_glyph(id.with_scale_and_position(scale, point(0., 0.)))
                {
                    let b = outline.px_bounds();
                    let (w, h) = (b.width() as usize, b.height() as usize);
                    bounds = [
                        b.min.x as i8,
                        b.min.y as i8,
                        w.try_into().unwrap(),
                        h.try_into().unwrap(),
                    ];
                    masks.resize(offset + w * h, 0u8);
                    outline.draw(|x, y, a| {
                        masks[offset + y as usize * w + x as usize] = if a <= 0.002 {
                            0
                        } else if a >= 0.996 {
                            255
                        } else {
                            (a * 255.0 + 0.5) as u8
                        }
                    });
                }
                let key = ((face as u32) << 24) | (u32::from(size) << 16) | (ch as u32);
                rows.push((key, offset, f.h_advance(id).to_bits(), bounds));
            }
        }
    }
    for (key, offset, advance, bounds) in rows {
        writeln!(index, "Glyph({key}, {offset}, {advance}, {bounds:?}),").unwrap();
    }
    index.push(']');
    fs::write(dir.join("glyphs.bin"), masks).unwrap();
    fs::write(dir.join("glyphs.rs"), index).unwrap();
}
