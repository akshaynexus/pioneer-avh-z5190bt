//! Lossless transport for the private virtual display. Each packet is a
//! complete UYVY frame. A dropped connection never leaves a delta base.
//! Length zero means unchanged. A full-size packet is sent as raw bytes.
//! Short packets contain runs of up to 128 blocks. The high bit means
//! repeat one 4-byte UYVY pair, otherwise the run holds literal blocks.
const BLOCK: usize = 32;

// The no_std ARM worker includes this file directly.
#[allow(dead_code)]
pub fn encode(input: &[u8], storage: &mut [u8]) -> Option<usize> {
    if input.is_empty() || !input.len().is_multiple_of(BLOCK) || storage.len() < input.len() {
        return None;
    }
    let mut used = 0;
    let mut literal = 0;
    let mut repeated = 0;
    let mut previous = [0; 4];
    for block in input.as_chunks::<BLOCK>().0 {
        let pairs = block.as_chunks::<4>().0;
        let (&color, other) = pairs.split_first()?;
        if other.iter().all(|p| *p == color) {
            literal = 0;
            if repeated != 0 && repeated < 128 && color == previous {
                *storage.get_mut(used - 5)? += 1;
                repeated += 1;
                continue;
            }
            if used + 5 >= input.len() {
                return None;
            }
            *storage.get_mut(used)? = 0x80;
            *storage.get_mut(used + 1..)?.first_chunk_mut::<4>()? = color;
            previous = color;
            repeated = 1;
            used += 5;
        } else {
            repeated = 0;
            if used + 1 + BLOCK >= input.len() {
                return None;
            }
            if literal == 0 {
                *storage.get_mut(used)? = 0;
                used += 1;
            } else {
                *storage.get_mut(used - literal * BLOCK - 1)? += 1;
            }
            *storage.get_mut(used..)?.first_chunk_mut::<BLOCK>()? = *block;
            used += BLOCK;
            literal = (literal + 1) % 128;
        }
    }
    Some(used)
}

#[allow(dead_code)]
pub fn decode(mut input: &[u8], mut dest: &mut [u8]) -> bool {
    if input.is_empty() || input.len() >= dest.len() {
        return false;
    }
    while let Some((&tag, data)) = input.split_first() {
        let bytes = (1 + usize::from(tag & 127)) * BLOCK;
        let Some((region, rest)) = dest.split_at_mut_checked(bytes) else {
            return false;
        };
        dest = rest;
        if tag & 128 != 0 {
            let Some((color, tail)) = data.split_first_chunk::<4>() else {
                return false;
            };
            region.as_chunks_mut::<4>().0.fill(*color);
            input = tail;
        } else {
            let Some((pixels, tail)) = data.split_at_checked(bytes) else {
                return false;
            };
            region.copy_from_slice(pixels);
            input = tail;
        }
    }
    dest.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_panels_glyphs_and_photo_preserve_all_pixels() {
        let size = crate::uyvy::SIZE;
        let mut src = vec![0u8; size + 1];
        let mut temp = vec![0u8; size + 1];
        let mut dst = vec![0u8; size];
        for run in [1, 2, 127, 128, 129, 257, 2048] {
            for (i, block) in src[1..].as_chunks_mut::<BLOCK>().0.iter_mut().enumerate() {
                let entry = i / run;
                block.as_chunks_mut::<4>().0.fill([0, entry as u8, 128, 71]);
                if entry % 3 == 1 {
                    block[31] ^= 1;
                }
            }
            let n = encode(&src[1..], &mut temp[1..]).unwrap();
            assert!(decode(&temp[1..=n], &mut dst));
            assert_eq!(dst, &src[1..]);
            assert!(!decode(&temp[1..n], &mut dst));
        }
        for (i, pixel) in src.iter_mut().enumerate() {
            *pixel = i as u8;
        }
        assert!(encode(&src[1..], &mut temp).is_none());
    }

    #[test]
    fn malformed_runs_cannot_cross_the_frame_boundary() {
        let mut dst = [0u8; BLOCK];
        assert!(!decode(&[], &mut dst));
        assert!(!decode(&[128, 1, 2, 3], &mut dst));
        assert!(!decode(&[129, 1, 2, 3, 4], &mut dst));
        assert!(!decode(&[128, 1, 2, 3, 4, 0], &mut dst));
        assert!(!decode(&[0, 1], &mut dst));
        assert!(!decode(&[127], &mut dst));
        assert!(encode(&[1; 31], &mut dst).is_none());
        assert!(encode(&[1; BLOCK * 2], &mut dst).is_none());
    }
}
