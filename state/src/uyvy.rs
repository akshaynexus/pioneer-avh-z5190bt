//! BT.601 studio-range 4:2:2 for the 8.11 omx_videosink caps. Each U,V
//! sample averages the adjacent pair. The UI surface is fully opaque.
pub const SIZE: usize = super::surface::FRAME / 2;
#[cfg(not(target_os = "none"))]
pub fn convert(frame: &[u8], dest: &mut [u8]) -> std::io::Result<()> {
    if frame.len() != SIZE * 2 || dest.len() != SIZE {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "Unexpected frame length",
        ));
    }
    convert_span(frame, dest)
}

/// Convert a touched run, preserving the alignment of chroma pairs.
/// All Linux damage regions use four-pixel widths.
#[cfg(not(target_os = "none"))]
pub fn convert_span(frame: &[u8], dest: &mut [u8]) -> std::io::Result<()> {
    if frame.is_empty() || !frame.len().is_multiple_of(16) || dest.len() != frame.len() / 2 {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    // A four-pixel block is short enough to reuse flat color beside glyphs.
    // Compare full pairs. A repeating AB pattern need not be a solid color.
    const _: () = assert!(SIZE.is_multiple_of(8));
    let mut last = ([0u8; 8], packed_pair(&[0; 8]));
    for (src, dst) in frame
        .as_chunks::<16>()
        .0
        .iter()
        .zip(dest.as_chunks_mut::<8>().0)
    {
        let pixels = src.as_chunks::<8>().0;
        let output = dst.as_chunks_mut::<4>().0;
        let first = pixels[0];
        if pixels[1] == first {
            if last.0 != first {
                last = (first, packed_pair(&first));
            }
            output.fill(last.1);
        } else {
            output[0] = packed_pair(&first);
            output[1] = packed_pair(&pixels[1]);
        }
    }
    Ok(())
}

// Compute two luma values in parallel in two halfwords. The largest lane
// is 220*255 + 16*256 + 128 = 60324, so no carry can cross into its peer.
// Halve the even chroma coefficients and bias each sum by 128.5 in Q8.
// The result fits 16 bits (4336..61456). Modular u32 arithmetic packs U
// below V without saturating, changing the rounding order or requiring SIMD.
#[cfg(not(target_os = "none"))]
#[inline(always)]
fn packed_pair(src: &[u8; 8]) -> [u8; 4] {
    let lo = u32::from_le_bytes(src[0..4].try_into().unwrap());
    let hi = u32::from_le_bytes(src[4..8].try_into().unwrap());
    let r = (lo & 255) | ((hi & 255) << 16);
    let g = ((lo >> 8) & 255) | ((hi & 0xff00) << 8);
    let b = ((lo >> 16) & 255) | (hi & 0xff0000);
    let y = r * 66 + g * 129 + b * 25 + 0x1080_1080;
    let sum = |n: u32| (n & 255) + (n >> 16);
    let uv = 0x8080_8080u32
        .wrapping_add(sum(r) * ((56 << 16) - 19))
        .wrapping_sub(sum(g) * ((47 << 16) + 37))
        .wrapping_sub(sum(b) * ((9 << 16) - 56));
    ((y & 0xff00_ff00) | ((uv >> 8) & 0x00ff_00ff)).to_le_bytes()
}
/// Convert a checked row of adjacent RGBA pairs to UYVY. Output excludes
/// padding. The same arithmetic is used by Linux and the ARM controller.
pub fn pairs(frame: &[u8], dest: &mut [u8]) {
    debug_assert!(frame.len() == 2 * dest.len() && dest.len().is_multiple_of(4));
    for (src, out) in frame
        .as_chunks::<8>()
        .0
        .iter()
        .zip(dest.as_chunks_mut::<4>().0)
    {
        *out = convert_pair(src);
    }
}
#[inline(always)]
fn convert_pair(src: &[u8; 8]) -> [u8; 4] {
    let luma = |r, g, b| (((66 * r + 129 * g + 25 * b + 128) >> 8) + 16) as u8;
    let [r, g, b, x, y, z] = [src[0], src[1], src[2], src[4], src[5], src[6]].map(i32::from);
    let (r2, g2, b2) = (r + x, g + y, b + z);
    [
        (((-38 * r2 - 74 * g2 + 112 * b2 + 256) >> 9) + 128) as u8,
        luma(r, g, b),
        (((112 * r2 - 94 * g2 - 18 * b2 + 256) >> 9) + 128) as u8,
        luma(x, y, z),
    ]
}
#[cfg(all(test, not(target_os = "none")))]
mod tests {
    use super::*;
    #[test]
    fn packed_color_preserves_scalar_rounding_and_extremes() {
        let mut src = [0u8; 8];
        for i in 0..256u16 {
            for (k, byte) in src.iter_mut().enumerate() {
                *byte = if i & (1 << k) != 0 { 255 } else { 0 };
            }
            assert_eq!(packed_pair(&src), convert_pair(&src));
        }
        let mut x = 0x1215_dace_u32;
        for _ in 0..100_000 {
            for half in src.as_chunks_mut::<4>().0 {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                *half = x.to_le_bytes();
            }
            assert_eq!(packed_pair(&src), convert_pair(&src));
        }
    }
    #[test]
    fn full_frame_matches_individual_pairs_at_every_block_edge() {
        let mut frame = vec![0; SIZE * 2 + 1];
        for (i, group) in frame[1..].as_chunks_mut::<64>().0.iter_mut().enumerate() {
            let color = [i as u8, 92, 12, 255, 255, 37, (i >> 4) as u8, 255];
            group.as_chunks_mut::<8>().0.fill(color);
            if i % 3 == 1 {
                group[(i / 3) % 64] ^= 255;
            } else if i % 3 == 2 {
                for (j, byte) in group.iter_mut().enumerate() {
                    *byte = (i + 5 * j) as u8;
                }
            }
        }
        let mut expected = vec![0; SIZE];
        pairs(&frame[1..], &mut expected);
        let mut actual = vec![0; SIZE + 1];
        convert(&frame[1..], &mut actual[1..]).unwrap();
        assert!(actual[1..] == expected);
    }
    #[test]
    fn packed_pairs_and_frame_length() {
        let mut frame = vec![0; SIZE * 2];
        let mut out = vec![0; SIZE];
        frame[..24].copy_from_slice(&[
            0, 0, 0, 255, 255, 255, 255, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 0, 0,
            255, 255,
        ]);
        convert(&frame, &mut out).unwrap();
        assert_eq!(
            &out[..12],
            &[128, 16, 128, 235, 90, 82, 240, 82, 165, 82, 175, 41]
        );
        assert_eq!(&out[SIZE - 4..], &[128, 16, 128, 16]);
        assert!(convert(&frame[..SIZE], &mut out).is_err());
        assert!(convert(&frame, &mut out[..4]).is_err());
    }
}
