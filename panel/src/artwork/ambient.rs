//! A small box-filtered color field keeps the album's spatial colors while
//! removing lettering and detail. No second framebuffer or full-size blur.
use super::*;

const GRID: usize = 6;
pub(super) const BYTES: usize = GRID * GRID * 3;
pub(super) type Field = [u8; BYTES];

pub(super) fn sample(cover: &Cover) -> Field {
    let mut sums = [[0u32; 4]; GRID * GRID];
    let mut row = [[0u8; 3]; 288];
    let step = (cover.side / 60).max(1);
    for y in (0..cover.side).step_by(step) {
        cover.row(y, &mut row);
        for x in (0..cover.side).step_by(step) {
            let bin = &mut sums[(y * GRID / cover.side) * GRID + x * GRID / cover.side];
            for (sum, c) in bin.iter_mut().zip(row[x]) {
                *sum += u32::from(c);
            }
            bin[3] += 1;
        }
    }
    // Convolve the small grid with a separable 1:2:1 kernel.
    let mut field = [0; BYTES];
    for (i, rgb) in field.as_chunks_mut::<3>().0.iter_mut().enumerate() {
        let mut total = [0u32; 4];
        for (j, wy) in [1, 2, 1].into_iter().enumerate() {
            let y = (i / GRID + j).clamp(1, GRID) - 1;
            for (k, wx) in [1, 2, 1].into_iter().enumerate() {
                let x = (i % GRID + k).clamp(1, GRID) - 1;
                for (v, s) in total.iter_mut().zip(sums[y * GRID + x]) {
                    *v += wy * wx * s;
                }
            }
        }
        for c in 0..3 {
            rgb[c] = (total[c] / total[3].max(1)) as u8;
        }
    }
    field
}

// Bilinear upsampling in horizontal spans. Apply the scrim once per grid
// point, with extra attenuation under the title and time labels on the right.
// The color of a pixel does not depend on `area`.
pub(super) fn paint(dst: &mut [u8], field: &Field, canvas: u32, night: bool, area: Area) {
    let mut colors = [[0i32; 3]; GRID * GRID];
    let base = [(canvas >> 16) & 255, (canvas >> 8) & 255, canvas & 255];
    for (i, cell) in colors.iter_mut().enumerate() {
        let rgb = &field[3 * i..3 * i + 3];
        let luma = (i32::from(rgb[0]) + 2 * i32::from(rgb[1]) + i32::from(rgb[2])) / 4;
        let strength = if night {
            [112, 122, 105, 77, 61, 64]
        } else {
            [65, 78, 66, 48, 40, 42]
        };
        let weight = strength[i % GRID];
        for c in 0..3 {
            let value = (i32::from(rgb[c]) * 2 - luma).clamp(0, 255);
            let base = base[c] as i32;
            cell[c] = base + (((value - base) * weight) >> 8);
        }
    }
    const WIDTH: usize = W as usize;
    const DX: usize = (WIDTH - 40) / (GRID - 1);
    const DY: usize = 480 / (GRID - 1);
    let Area(x0, y0, w, h) = area;
    let (x0, x1) = (x0.max(20) as usize, (x0 + w).min(820) as usize);
    let lines = kernel::words(dst).as_chunks_mut::<WIDTH>().0;
    let rows = y0.max(0) as usize..((y0 + h).max(0) as usize).min(lines.len());
    for y in rows {
        let mut knots = [[0i32; 3]; GRID];
        for (x, knot) in knots.iter_mut().enumerate() {
            let i = y / DY * GRID + x;
            for (c, v) in knot.iter_mut().enumerate() {
                let a = colors[i][c];
                *v = (a << 16) + ((colors[i + GRID][c] - a) * (y % DY) as i32 * 65536) / DY as i32;
            }
        }
        let mut x = x0;
        while x < x1 {
            let cell = (x - 20) / DX;
            let left = 20 + cell * DX;
            let end = (left + DX).min(x1);
            let a = knots[cell];
            let step: [i32; 3] = core::array::from_fn(|c| (knots[cell + 1][c] - a[c]) / DX as i32);
            let from = core::array::from_fn(|c| a[c] + step[c] * (x - left) as i32);
            kernel::span(&mut lines[y][x..end], from, step);
            x = end;
        }
    }
}
