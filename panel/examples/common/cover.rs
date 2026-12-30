//! Test player inputs. PNG decoding and scaling run on the host only.
use avh_panel::media::{Now, PLAYBACK, PLAYING, REPEAT, SHUFFLE, SKIP};
use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};

pub fn track(session: u32, source: u32, title: &str, artist: &str) -> Now {
    let mut n = Now {
        session,
        source,
        item: 1,
        state: PLAYING,
        caps: PLAYBACK | SKIP | SHUFFLE | REPEAT,
        modes: 0,
        position_ms: 72000,
        duration_ms: 175000,
        band: 0,
        khz: 0,
        presets: [0; 6],
        title: [0; 96],
        artist: [0; 96],
    };
    for (dest, src) in [(&mut n.title, title), (&mut n.artist, artist)] {
        assert!(src.len() <= dest.len());
        dest[..src.len()].copy_from_slice(src.as_bytes());
    }
    n
}

pub fn thumbnail(path: &str, side: usize) -> Vec<u8> {
    let image = Pixmap::load_png(path).unwrap();
    // Supersample before reducing to the compact controller's thumbnail.
    let factor = if side <= 128 { 4 } else { 2 };
    let dim = side * factor;
    let mut pixels = Pixmap::new(dim as u32, dim as u32).unwrap();
    let scale = dim as f32 / image.width().max(image.height()) as f32;
    let x = (dim as f32 - image.width() as f32 * scale) / 2.;
    let y = (dim as f32 - image.height() as f32 * scale) / 2.;
    pixels.draw_pixmap(
        0,
        0,
        image.as_ref(),
        &PixmapPaint {
            quality: FilterQuality::Bicubic,
            ..Default::default()
        },
        Transform::from_row(scale, 0., 0., scale, x, y),
        None,
    );
    let mut rgb565 = Vec::with_capacity(side * side * 2);
    for y in 0..side {
        for x in 0..side {
            let (mut r, mut g, mut b) = (0u16, 0u16, 0u16);
            for j in 0..factor {
                let offset = (factor * y + j) * dim + x * factor;
                for px in &pixels.pixels()[offset..offset + factor] {
                    r += u16::from(px.red());
                    g += u16::from(px.green());
                    b += u16::from(px.blue());
                }
            }
            let count = (factor * factor) as u16;
            let raw = (((r / count) >> 3) << 11) | (((g / count) >> 2) << 5) | ((b / count) >> 3);
            rgb565.extend_from_slice(&raw.to_le_bytes());
        }
    }
    rgb565
}

// Pack 224² samples in the same space as 112² raw RGB565. Fit a palette
// independently in each 4x4 cell so edges survive without a full decoder.
pub fn blocks(path: &str) -> Vec<u8> {
    use avh_panel::artwork::{block_colors, rgb565, BYTES, SIDE};
    let pixels = thumbnail(path, SIDE);
    let pixels = pixels.as_chunks::<2>().0;
    let mut packed = Vec::with_capacity(BYTES);
    let dist = |a: [u8; 3], b: [u8; 3]| -> i32 {
        (0..3)
            .map(|i| (i32::from(a[i]) - i32::from(b[i])).pow(2))
            .sum()
    };
    for y in (0..SIDE).step_by(4) {
        for x in (0..SIDE).step_by(4) {
            let cell: [[u8; 2]; 16] =
                core::array::from_fn(|i| pixels[(y + i / 4) * SIDE + x + i % 4]);
            let colors = cell.map(rgb565);
            let mut best = (-1, 0, 0);
            for j in 0..16 {
                for i in 0..j {
                    best = best.max((dist(colors[i], colors[j]), i, j));
                }
            }
            let a = cell[best.1];
            let b = cell[best.2];
            packed.extend_from_slice(&a);
            packed.extend_from_slice(&b);
            let table = block_colors(a, b);
            for row in colors.as_chunks::<4>().0 {
                let mut bits = 0u8;
                for (i, &pixel) in row.iter().enumerate() {
                    let index = (0..4).min_by_key(|&j| dist(pixel, table[j])).unwrap();
                    bits |= (index as u8) << (2 * i);
                }
                packed.push(bits);
            }
        }
    }
    packed
}
