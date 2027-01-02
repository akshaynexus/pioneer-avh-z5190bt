//! Bluetooth cover art arrives from Linux as numbered JPEG chunks. Keep the
//! latest complete image so another track on the same album can reuse it.
use alloc::vec::Vec;

/// Data bytes per chunk, `ART_DATA` in `linux-dap/avh_art.h`.
pub const CHUNK: usize = 88;
/// Largest thumbnail accepted, `ART_MAX` in `linux-dap/avh_art.h`.
pub const MAX: usize = 48 * 1024;

/// One image being received.
#[derive(Default)]
pub struct Chunks {
    generation: u16,
    total: usize,
    bytes: Vec<u8>,
}

impl Chunks {
    /// Take chunk `index` of image `generation`. Chunk 0 starts over. Returns
    /// false for a chunk that does not continue the image.
    pub fn push(&mut self, generation: u16, total: usize, index: usize, data: &[u8]) -> bool {
        if index == 0 {
            self.bytes = Vec::new();
            self.generation = generation;
            self.total = 0;
            if total == 0 || total > MAX || self.bytes.try_reserve_exact(total).is_err() {
                return false;
            }
            self.total = total;
        }
        let have = self.bytes.len();
        if generation != self.generation
            || total != self.total
            || have >= total
            || index.checked_mul(CHUNK) != Some(have)
        {
            return false;
        }
        let Some(data) = data.get(..(total - have).min(CHUNK)) else {
            return false;
        };
        self.bytes.extend_from_slice(data);
        true
    }

    /// The image, once every byte of `generation` has arrived.
    pub fn image(&self, generation: u16) -> Option<&[u8]> {
        (self.total != 0 && generation == self.generation && self.bytes.len() == self.total)
            .then_some(&self.bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assembles_in_order_and_rejects_the_rest() {
        let image: Vec<u8> = (0..CHUNK * 2 + 7).map(|i| i as u8).collect();
        let mut c = Chunks::default();
        let part = |i: usize| {
            let mut frame = [0; CHUNK];
            let at = i * CHUNK;
            let n = (image.len() - at).min(CHUNK);
            frame[..n].copy_from_slice(&image[at..at + n]);
            frame
        };
        assert!(!c.push(3, image.len(), 1, &part(1)));
        assert!(c.push(3, image.len(), 0, &part(0)));
        assert!(!c.push(3, image.len(), 2, &part(2)), "gap");
        assert!(!c.push(4, image.len(), 1, &part(1)), "other image");
        assert!(c.push(3, image.len(), 1, &part(1)));
        assert_eq!(c.image(3), None);
        assert!(c.push(3, image.len(), 2, &part(2)));
        assert!(!c.push(3, image.len(), 3, &part(2)), "past the end");
        assert_eq!(c.image(3), Some(&image[..]));
        assert_eq!(c.image(4), None);
        assert!(!c.push(5, MAX + 1, 0, &part(0)));
        assert_eq!(c.image(3), None);
    }
}
