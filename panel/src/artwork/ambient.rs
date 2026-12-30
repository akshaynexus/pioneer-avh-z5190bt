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
pub(super) fn paint(dst: &mut [u8], field: &Field, canvas: u32, night: bool, radius: u8) {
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
        let weight = strength[i % GRID] * (16 - i32::from(radius)) / 16;
        for c in 0..3 {
            let value = (i32::from(rgb[c]) * 2 - luma).clamp(0, 255);
            let base = base[c] as i32;
            cell[c] = base + (((value - base) * weight) >> 8);
        }
    }
    const WIDTH: usize = W as usize;
    const DX: usize = (WIDTH - 40) / (GRID - 1);
    const DY: usize = 480 / (GRID - 1);
    for (y, line) in dst
        .as_chunks_mut::<{ WIDTH * 4 }>()
        .0
        .iter_mut()
        .enumerate()
    {
        let mut knots = [[0i32; 3]; GRID];
        for (x, knot) in knots.iter_mut().enumerate() {
            let i = y / DY * GRID + x;
            for (c, v) in knot.iter_mut().enumerate() {
                let a = colors[i][c];
                *v = (a << 16) + ((colors[i + GRID][c] - a) * (y % DY) as i32 * 65536) / DY as i32;
            }
        }
        for (x, span) in line[20 * 4..820 * 4]
            .as_chunks_mut::<{ DX * 4 }>()
            .0
            .iter_mut()
            .enumerate()
        {
            let mut color = knots[x];
            let step: [i32; 3] = core::array::from_fn(|c| (knots[x + 1][c] - color[c]) / DX as i32);
            for px in span.as_chunks_mut::<4>().0 {
                for c in 0..3 {
                    px[c] = ((color[c] + 32768) >> 16) as u8;
                    color[c] += step[c];
                }
                px[3] = 255;
            }
        }
    }
}

// Separable, edge-clamped box blur. Each scan reuses a single line of
// scratch space. Rounded corners never pull in the background color.
pub(super) fn soften(pixels: &mut [u8], rect: Area, radius: usize, insets: &[u8; 288]) {
    let Area(x, y, w, _) = rect;
    let origin = y as usize * W as usize + x as usize;
    let stride = W as usize;
    let mut buf = [[0u8; 4]; 288];
    let pixels = pixels.as_chunks_mut::<4>().0;
    let scale = 65536 / (2 * radius + 1) as i32;
    for (dx, dy) in [(1, stride), (stride, 1)] {
        for (i, &inset) in insets[..w as usize].iter().enumerate() {
            let first = origin + dy * i + dx * inset as usize;
            let n = w as usize - 2 * inset as usize;
            for (j, p) in buf[..n].iter_mut().enumerate() {
                *p = pixels[first + j * dx];
            }
            let mut sum = buf[0].map(|v| i32::from(v) * radius as i32);
            for p in &buf[..=radius] {
                for c in 0..3 {
                    sum[c] += i32::from(p[c]);
                }
            }
            for j in 0..n {
                let out = &mut pixels[first + j * dx];
                let a = buf[j.saturating_sub(radius)];
                let b = buf[(j + radius + 1).min(n - 1)];
                for c in 0..3 {
                    out[c] = ((sum[c] * scale + 32768) >> 16) as u8;
                    sum[c] += i32::from(b[c]) - i32::from(a[c]);
                }
            }
        }
    }
}
