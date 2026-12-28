//! Software scanout into a layer supplied by the board owner. No register I/O.
use super::{Reply, INVALID, SPACE};
use avh_state::surface::{HEIGHT, WIDTH};
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Format {
    Rgba = 1,
    Bgra = 2,
    Rgb565 = 3,
    Bgr565 = 4,
    Uyvy = 5,
}
impl TryFrom<u32> for Format {
    type Error = i32;
    fn try_from(code: u32) -> Reply<Self> {
        match code {
            1 => Ok(Self::Rgba),
            2 => Ok(Self::Bgra),
            3 => Ok(Self::Rgb565),
            4 => Ok(Self::Bgr565),
            5 => Ok(Self::Uyvy),
            _ => Err(INVALID),
        }
    }
}
pub fn write(src: &[u8], dst: &mut [u8], stride: usize, format: Format) -> Reply<()> {
    let width = WIDTH as usize;
    if src.len() != avh_state::surface::FRAME {
        return Err(INVALID);
    }
    let packed = matches!(format, Format::Rgb565 | Format::Bgr565 | Format::Uyvy);
    let bytes = width * if packed { 2 } else { 4 };
    let need = (HEIGHT as usize - 1)
        .checked_mul(stride)
        .and_then(|n| n.checked_add(bytes))
        .ok_or(INVALID)?;
    if bytes > stride || need > dst.len() {
        return Err(SPACE);
    }
    for (row, line) in src
        .chunks_exact(width * 4)
        .zip(dst[..need].chunks_mut(stride))
    {
        let line = &mut line[..bytes];
        match format {
            Format::Rgba => line.copy_from_slice(row),
            Format::Uyvy => avh_state::uyvy::pairs(row, line),
            Format::Bgra => {
                for (&[r, g, b, a], p) in row
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(line.as_chunks_mut::<4>().0)
                {
                    *p = [b, g, r, a];
                }
            }
            Format::Rgb565 | Format::Bgr565 => {
                for (&[r, g, b, _], p) in row
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(line.as_chunks_mut::<2>().0)
                {
                    let (hi, lo) = if format == Format::Rgb565 {
                        (r, b)
                    } else {
                        (b, r)
                    };
                    let word =
                        (u16::from(hi >> 3) << 11) | (u16::from(g >> 2) << 5) | u16::from(lo >> 3);
                    *p = word.to_le_bytes();
                }
            }
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn video_sink_uyvy_and_padding() {
        let rgba = [
            0, 0, 0, 255, 255, 255, 255, 255, 255, 0, 0, 255, 255, 0, 0, 255,
        ]
        .repeat(840 * 480 / 4);
        let mut dest = vec![0xa1; 1696 * 480];
        write(&rgba, &mut dest, 1696, Format::Uyvy).unwrap();
        for row in dest.as_chunks::<1696>().0 {
            assert!(row[..1680]
                .as_chunks::<8>()
                .0
                .iter()
                .all(|p| *p == [128, 16, 128, 235, 90, 82, 240, 82]));
            assert_eq!(&row[1680..], &[0xa1; 16]);
        }
        assert_eq!(
            write(&rgba[4..], &mut dest, 1696, Format::Uyvy),
            Err(INVALID)
        );
    }
    #[test]
    fn rgb_order_padding_and_rejection() {
        let rgba = [0xf8, 0x80, 0x08, 0xff].repeat(840 * 480);
        for (f, b) in [
            (Format::Rgba, vec![248, 128, 8, 255]),
            (Format::Bgra, vec![8, 128, 248, 255]),
            (Format::Rgb565, vec![1, 252]),
            (Format::Bgr565, vec![31, 12]),
        ] {
            let active = 840 * b.len();
            let stride = active + 17;
            let mut out = vec![0x49; stride * 480];
            let short = out.len() - 18;
            assert_eq!(write(&rgba, &mut out[..short], stride, f), Err(SPACE));
            assert_eq!(write(&rgba, &mut out, usize::MAX, f), Err(INVALID));
            assert_eq!(write(&rgba, &mut out, active - 1, f), Err(SPACE));
            assert!(out.iter().all(|&p| p == 0x49));
            write(&rgba, &mut out, stride, f).unwrap();
            for line in out.chunks_exact(stride) {
                assert!(line[..active].chunks_exact(b.len()).all(|p| p == b));
                assert_eq!(&line[active..], &[0x49; 17]);
            }
        }
    }
}
