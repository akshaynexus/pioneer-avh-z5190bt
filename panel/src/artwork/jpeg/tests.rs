use super::*;
use crate::artwork::{block_colors, record, BYTES};

pub(crate) mod fixtures;
use fixtures::*;

const RED: [i32; 3] = [200, 40, 40];
const GREEN: [i32; 3] = [40, 180, 60];
const BLUE: [i32; 3] = [40, 60, 200];
const WHITE: [i32; 3] = [230, 230, 230];

fn pixel(blocks: &[u8], x: usize, y: usize) -> [i32; 3] {
    let block = &blocks[(y / 4 * (SIDE / 4) + x / 4) * STRIDE..][..STRIDE];
    let palette = block_colors([block[0], block[1]], [block[2], block[3]]);
    palette[usize::from(block[4 + y % 4] >> (2 * (x % 4))) & 3].map(i32::from)
}
fn near(a: [i32; 3], b: [i32; 3], limit: i32) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() <= limit)
}
fn decode(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0; BYTES];
    assert!(cover(data, &mut out));
    out
}
fn quadrants(out: &[u8], expected: [[i32; 3]; 4]) {
    for (i, color) in expected.into_iter().enumerate() {
        let (x, y) = (56 + (i % 2) * 112, 56 + (i / 2) * 112);
        let got = pixel(out, x, y);
        assert!(near(got, color, 16), "quadrant {i}: {got:?} != {color:?}");
    }
}

#[test]
fn color_formats_decode() {
    for data in [QUAD_420, QUAD_422_RESTART, QUAD_SMALL, QUAD_PROGRESSIVE] {
        quadrants(&decode(data), [RED, GREEN, BLUE, WHITE]);
    }
    let gray = [RED, GREEN, BLUE, WHITE].map(|[r, g, b]| [(299 * r + 587 * g + 114 * b) / 1000; 3]);
    quadrants(&decode(QUAD_GRAY), gray);
}

#[test]
fn gradient_keeps_geometry() {
    // 300 px decodes at full size, so this covers the 8×8 path and resampling.
    let out = decode(GRADIENT);
    for y in (6..SIDE).step_by(23) {
        for x in (6..SIDE).step_by(17) {
            let scale = |v: usize| (v * 255 / (SIDE - 1)) as i32;
            let want = [scale(x), scale(y), 128];
            let got = pixel(&out, x, y);
            assert!(near(got, want, 14), "{x},{y}: {got:?} != {want:?}");
        }
    }
}

#[test]
fn malformed_input_is_rejected_without_panicking() {
    let mut out = vec![0; BYTES];
    assert!(!cover(&[], &mut out));
    assert!(!cover(&[0xff, 0xd8, 0xff, 0xd9], &mut out));
    assert!(!cover(QUAD_420, &mut out[..8]));
    // Truncation anywhere before the end of the entropy data.
    for (name, data) in [("420", QUAD_420), ("restart", QUAD_422_RESTART)] {
        for end in (0..data.len() - 2).step_by(7) {
            assert!(
                !cover(&data[..end], &mut out),
                "{name}: accepted {end} bytes"
            );
        }
    }
    // A progressive preview only needs the headers and the first scan.
    for end in (0..256).step_by(7) {
        assert!(!cover(&QUAD_PROGRESSIVE[..end], &mut out));
    }
    // Seeded mutations and splices. Any result is fine, a panic is not.
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut next = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n.max(1) as u64) as usize
    };
    for data in [
        QUAD_420,
        QUAD_422_RESTART,
        QUAD_PROGRESSIVE,
        QUAD_GRAY,
        QUAD_SMALL,
    ] {
        let runs = option_env!("AVH_FUZZ_RUNS")
            .and_then(|n| n.parse().ok())
            .unwrap_or(if cfg!(debug_assertions) { 8 } else { 64 });
        for _ in 0..runs {
            let mut bad = data.to_vec();
            for _ in 0..1 + next(6) {
                // Bias toward the headers, where the structure lives.
                let at = if next(2) == 0 {
                    next(bad.len().min(620))
                } else {
                    next(bad.len())
                };
                bad[at] = match next(4) {
                    0 => 0xff,
                    1 => 0,
                    _ => next(256) as u8,
                };
            }
            if next(4) == 0 {
                bad.truncate(next(bad.len()));
            }
            cover(&bad, &mut out);
        }
    }
}

#[test]
fn raw_pixels_follow_byte_order() {
    let (w, h) = (100usize, 80usize);
    let red = 0xf800u16;
    for big in [false, true] {
        let bytes: Vec<u8> = (0..w * h)
            .flat_map(|_| {
                if big {
                    red.to_be_bytes()
                } else {
                    red.to_le_bytes()
                }
            })
            .collect();
        let mut out = vec![0; BYTES];
        assert!(rgb565_cover(&bytes, w, h, big, &mut out));
        assert_eq!(pixel(&out, 100, 100), [255, 0, 0]);
        assert!(!rgb565_cover(&bytes[1..], w, h, big, &mut out));
    }
}

/// Lay out a stock record: format and length at +8, payload at `offset`.
fn slot(format: u32, offset: usize, payload: &[u8]) -> Vec<u8> {
    let mut slot = vec![0; record::SLOT];
    slot[8..12].copy_from_slice(&format.to_le_bytes());
    slot[12..16].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    slot[offset..offset + payload.len()].copy_from_slice(payload);
    slot
}

#[test]
fn stock_records_follow_their_announcing_screen() {
    let mut out = vec![0; BYTES];
    let usb = slot(1, 0x10, QUAD_420);
    assert!(record::cover(&usb, record::USB_EVENT, &mut out));
    quadrants(&out, [RED, GREEN, BLUE, WHITE]);
    assert!(!record::cover(&usb, record::IPOD_EVENT, &mut out));

    let ipod = slot(4, 0x21, QUAD_420);
    assert!(record::cover(&ipod, record::IPOD_EVENT, &mut out));
    assert!(!record::cover(&ipod, record::USB_EVENT, &mut out));

    // PNG on the USB screen is not decoded.
    assert!(!record::cover(
        &slot(2, 0x10, b"\x89PNG"),
        record::USB_EVENT,
        &mut out
    ));

    let mut raw = slot(3, 0x21, &[0x07, 0xe0].repeat(64 * 64));
    raw[0x11..0x15].copy_from_slice(&[0, 64, 0, 64]);
    assert!(record::cover(&raw, record::IPOD_EVENT, &mut out));
    assert_eq!(pixel(&out, 10, 10), [0, 255, 0]);
    raw[0x11] = 0xff;
    assert!(!record::cover(&raw, record::IPOD_EVENT, &mut out));

    let mut long = slot(1, 0x10, QUAD_420);
    long[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(!record::cover(&long, record::USB_EVENT, &mut out));
    assert!(!record::cover(&long[..15], record::USB_EVENT, &mut out));
}
