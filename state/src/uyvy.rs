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
    pairs(frame, dest);
    Ok(())
}
/// Convert a checked row of adjacent RGBA pairs to UYVY. Output excludes
/// padding. The same arithmetic is used by Linux and the ARM controller.
pub fn pairs(frame: &[u8], dest: &mut [u8]) {
    debug_assert!(frame.len() == 2 * dest.len() && dest.len().is_multiple_of(4));
    let luma = |r, g, b| (((66 * r + 129 * g + 25 * b + 128) >> 8) + 16) as u8;
    for (src, out) in frame
        .as_chunks::<8>()
        .0
        .iter()
        .zip(dest.as_chunks_mut::<4>().0)
    {
        let [r, g, b, x, y, z] = [src[0], src[1], src[2], src[4], src[5], src[6]].map(i32::from);
        let (r2, g2, b2) = (r + x, g + y, b + z);
        out[0] = (((-38 * r2 - 74 * g2 + 112 * b2 + 256) >> 9) + 128) as u8;
        out[1] = luma(r, g, b);
        out[2] = (((112 * r2 - 94 * g2 - 18 * b2 + 256) >> 9) + 128) as u8;
        out[3] = luma(x, y, z);
    }
}
#[cfg(all(test, not(target_os = "none")))]
mod tests {
    use super::*;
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
