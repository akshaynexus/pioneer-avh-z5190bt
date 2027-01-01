//! Lossless display packets for one ordered local stream. Every connection
//! and Resume begins with a complete raw or run-length encoded UYVY frame.
//! A zero length means unchanged. Bit 31 marks replacements relative to
//! the last frame on this connection. A transport error ends the session.
//! No guest frame or reference is reused after disconnect.
pub const HELLO: &[u8; 4] = b"AVH6";
pub const PATCH: u32 = 1 << 31;
const BLOCK: usize = 32;
const GROUP: usize = 256;

/// The receiver and the forwarding process validate the header before
/// slicing the packet buffer. A patch must contain at least one whole run.
#[allow(dead_code)]
pub fn header(word: u32, frame: usize, has_base: bool) -> Option<(usize, bool)> {
    let patch = word & PATCH != 0;
    let len = (word & !PATCH) as usize;
    if len > frame
        || patch && (!has_base || len < BLOCK + 4 || len >= frame || !len.is_multiple_of(4))
    {
        return None;
    }
    Some((len, patch))
}

/// Write ascending runs of changed blocks as (first, count) u16 pairs
/// followed by the replacement pixels. Skip an unchanged cache-sized
/// group with one comparison. Fall back to a keyframe for dense changes.
#[allow(dead_code)]
pub fn changes(current: &[u8], previous: &[u8], storage: &mut [u8]) -> Option<usize> {
    if current.len() != previous.len()
        || !current.len().is_multiple_of(GROUP)
        || current.len() / BLOCK > u16::MAX as usize
    {
        return None;
    }
    let limit = (current.len() / 8).min(storage.len());
    let mut used = 0;
    let mut run = 0;
    let mut end = 0;
    for (i, (new, old)) in current
        .as_chunks::<GROUP>()
        .0
        .iter()
        .zip(previous.as_chunks::<GROUP>().0)
        .enumerate()
    {
        if new == old {
            continue;
        }
        for (j, (after, before)) in new
            .as_chunks::<BLOCK>()
            .0
            .iter()
            .zip(old.as_chunks::<BLOCK>().0)
            .enumerate()
        {
            if after == before {
                continue;
            }
            let index = i * (GROUP / BLOCK) + j;
            if used + BLOCK + 4 > limit {
                return None;
            }
            if used == 0 || index != end {
                run = used;
                *storage.get_mut(run..)?.first_chunk_mut::<2>()? = (index as u16).to_le_bytes();
                used += 4;
            }
            *storage.get_mut(used..)?.first_chunk_mut::<BLOCK>()? = *after;
            used += BLOCK;
            end = index + 1;
            let count = (used - run - 4) / BLOCK;
            *storage.get_mut(run + 2..)?.first_chunk_mut::<2>()? = (count as u16).to_le_bytes();
        }
    }
    (used != 0).then_some(used)
}

/// The caller must discard its session on malformed input. No run may
/// overlap an earlier run or end past either supplied slice.
#[allow(dead_code)]
pub fn apply(mut bytes: &[u8], frame: &mut [u8]) -> bool {
    if bytes.is_empty() || bytes.len() >= frame.len() {
        return false;
    }
    let mut cursor = 0;
    while !bytes.is_empty() {
        let Some((&[a, b, c, d], rest)) = bytes.split_first_chunk::<4>() else {
            return false;
        };
        let start = usize::from(u16::from_le_bytes([a, b])) * BLOCK;
        let size = usize::from(u16::from_le_bytes([c, d])) * BLOCK;
        if start < cursor || size == 0 || start + size > frame.len() || size > rest.len() {
            return false;
        }
        cursor = start + size;
        let (Some(dest), Some((data, tail))) =
            (frame.get_mut(start..cursor), rest.split_at_checked(size))
        else {
            return false;
        };
        dest.copy_from_slice(data);
        bytes = tail;
    }
    true
}

// Full packets use runs of up to 128 blocks. The high bit means repeat
// one 4-byte UYVY pair. Otherwise the run holds literal blocks.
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
    fn changes_cover_all_edges_and_never_require_a_base_after_resume() {
        let mut frame = vec![0; crate::uyvy::SIZE];
        let mut base = frame.clone();
        let mut storage = frame.clone();
        for (start, len) in [
            (0, 1),
            (31, 2),
            (255, 40),
            (704, 8321),
            (crate::uyvy::SIZE - 1, 1),
        ] {
            frame[start..start + len].fill(200);
            let size = changes(&frame, &base, &mut storage).unwrap();
            let word = size as u32 | PATCH;
            assert_eq!(header(word, frame.len(), true), Some((size, true)));
            assert!(header(word, frame.len(), false).is_none());
            assert!(apply(&storage[..size], &mut base));
            assert!(frame == base);
        }
        frame.fill(1);
        assert!(changes(&frame, &base, &mut storage).is_none());
        assert!(changes(&frame, &frame, &mut storage).is_none());
        assert!(changes(&frame, &base, &mut [0; 4]).is_none());
        assert_eq!(header(0, frame.len(), false), Some((0, false)));
        assert!(header(PATCH, frame.len(), true).is_none());
        assert!(header(PATCH | frame.len() as u32, frame.len(), true).is_none());
    }

    #[test]
    fn invalid_or_overlapping_video_runs_fail_closed() {
        let mut dest = [0; 512];
        let mut region = vec![0, 0, 1, 0];
        region.extend([7; 32]);
        for n in 0..region.len() {
            assert!(!apply(&region[..n], &mut dest));
        }
        assert!(!apply(&region.repeat(2), &mut dest));
        for header in [
            [0, 0, 0, 0],
            [16, 0, 1, 0],
            [0, 0, 255, 255],
            [255, 255, 255, 255],
        ] {
            region[..4].copy_from_slice(&header);
            assert!(!apply(&region, &mut dest));
        }
    }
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
