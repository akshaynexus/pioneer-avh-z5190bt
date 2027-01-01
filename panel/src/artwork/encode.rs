//! Host encoder for the compact cover format used by the VM and capture tools.
use super::{encode_cell, BYTES, SIDE};

pub fn blocks(pixels: &[u8]) -> Vec<u8> {
    assert_eq!(pixels.len(), SIDE * SIDE * 2);
    let pixels = pixels.as_chunks::<2>().0;
    let mut packed = Vec::with_capacity(BYTES);
    for y in (0..SIDE).step_by(4) {
        for x in (0..SIDE).step_by(4) {
            let cell: [[u8; 2]; 16] =
                core::array::from_fn(|i| pixels[(y + i / 4) * SIDE + x + i % 4]);
            packed.extend_from_slice(&encode_cell(cell));
        }
    }
    packed
}
