//! Host encoder for the compact cover format used by the VM and capture tools.
use super::{block_colors, rgb565, BYTES, SIDE};

pub fn blocks(pixels: &[u8]) -> Vec<u8> {
    assert_eq!(pixels.len(), SIDE * SIDE * 2);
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
