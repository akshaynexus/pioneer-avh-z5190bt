//! Covers are scoped to a source session and track. The receiver decodes USB
//! records into eight bytes per 4×4 block in the private ARM arena.
use crate::{
    draw::{kernel, Area, Canvas, Theme, W},
    media::Now,
    tones::TONES,
};
use alloc::sync::Arc;

mod ambient;
pub mod chunks;
#[cfg(not(target_os = "none"))]
pub mod encode;
pub mod jpeg;
pub mod record;

pub const SIDE: usize = 224;
pub const BYTES: usize = SIDE * SIDE / 2;
/// Bytes per 4×4 block: two endpoints and four rows of indices.
pub const STRIDE: usize = 8;

#[derive(Clone)]
pub struct Cover {
    session: u32,
    source: u32,
    item: u32,
    side: usize,
    blocks: bool,
    pixels: Arc<[u8]>,
    hues: Option<(usize, usize)>,
    field: ambient::Field,
}

pub fn rgb565(bytes: [u8; 2]) -> [u8; 3] {
    let c = u16::from_le_bytes(bytes);
    let (r, g, b) = ((c >> 11) as u8, ((c >> 5) & 63) as u8, (c & 31) as u8);
    [
        (r << 3) | (r >> 2),
        (g << 2) | (g >> 4),
        (b << 3) | (b >> 2),
    ]
}

// Opaque four-color interpolation. Each row has four two-bit palette indices.
pub fn block_colors(a: [u8; 2], b: [u8; 2]) -> [[u8; 3]; 4] {
    let a = rgb565(a);
    let b = rgb565(b);
    let blend = |n: u16| {
        core::array::from_fn(|i| ((n * u16::from(a[i]) + (3 - n) * u16::from(b[i])) / 3) as u8)
    };
    [a, b, blend(2), blend(1)]
}

/// Encode one 4×4 RGB565 cell using its two most distant pixels as endpoints.
pub fn encode_cell(cell: [[u8; 2]; 16]) -> [u8; STRIDE] {
    let dist = |a: [u8; 3], b: [u8; 3]| -> i32 {
        (0..3)
            .map(|i| (i32::from(a[i]) - i32::from(b[i])).pow(2))
            .sum()
    };
    let colors = cell.map(rgb565);
    let mut best = (-1, 0, 0);
    for j in 0..16 {
        for i in 0..j {
            best = best.max((dist(colors[i], colors[j]), i, j));
        }
    }
    let (a, b) = (cell[best.1], cell[best.2]);
    let mut out = [a[0], a[1], b[0], b[1], 0, 0, 0, 0];
    let table = block_colors(a, b);
    for (bits, row) in out[4..].iter_mut().zip(colors.as_chunks::<4>().0) {
        for (i, &pixel) in row.iter().enumerate() {
            let mut index = 0;
            for j in 1..4 {
                if dist(pixel, table[j]) < dist(pixel, table[index]) {
                    index = j;
                }
            }
            *bits |= (index as u8) << (2 * i);
        }
    }
    out
}

// Weight by population and chroma. Ignore near-neutrals, shadows and glare.
// Smooth adjacent buckets to keep near-identical hues together at boundaries.
fn seeds(cover: &Cover) -> Option<(usize, usize)> {
    let mut score = [0u32; 24];
    let step = (cover.side / 48).max(1);
    let mut row = [[0u8; 3]; 288];
    for y in (0..cover.side).step_by(step) {
        cover.row(y, &mut row);
        for pixel in row[..cover.side].iter().step_by(step) {
            let [r, g, b] = pixel.map(i32::from);
            let hi = r.max(g).max(b);
            let lo = r.min(g).min(b);
            let d = hi - lo;
            if d < 26 || hi < 82 || lo > 215 {
                continue;
            }
            let hue = if hi == r {
                g - b
            } else if hi == g {
                2 * d + b - r
            } else {
                4 * d + r - g
            };
            let bin = ((8 * hue + 49 * d) / (2 * d)) as usize % 24;
            score[bin] += (d * d) as u32;
        }
    }
    let rank = |i: usize| (score[(i + 23) % 24] + 2 * score[i] + score[(i + 1) % 24], i);
    let (best, primary) = (0..24).map(rank).max().filter(|(count, _)| *count > 8192)?;
    // Use a second family for surface tones only when it is well represented
    // and separated from the primary by at least 60 degrees.
    let surface = (0usize..24)
        .filter(|&i| (4..=20).contains(&i.abs_diff(primary)))
        .map(rank)
        .max()
        .filter(|(count, _)| *count > best / 5)
        .map_or(primary, |(_, i)| i);
    Some((primary, surface))
}

impl Cover {
    #[cfg(not(target_os = "none"))]
    pub fn from_rgb565(now: &Now, side: usize, bytes: &[u8]) -> Option<Self> {
        if !(1..=288).contains(&side) || bytes.len() != side * side * 2 {
            return None;
        }
        Self::new(now, side, bytes, false)
    }
    pub fn from_blocks(now: &Now, bytes: &[u8]) -> Option<Self> {
        if bytes.len() != BYTES {
            return None;
        }
        Self::new(now, SIDE, bytes, true)
    }
    fn new(now: &Now, side: usize, bytes: &[u8], blocks: bool) -> Option<Self> {
        if !matches!(now.source, 2 | 4) || now.state == 0 || !now.valid() {
            return None;
        }
        let mut cover = Self {
            session: now.session,
            source: now.source,
            item: now.item,
            side,
            blocks,
            pixels: Arc::from(bytes),
            hues: None,
            field: [0; ambient::BYTES],
        };
        cover.hues = seeds(&cover);
        cover.field = ambient::sample(&cover);
        Some(cover)
    }
    fn row(&self, y: usize, out: &mut [[u8; 3]; 288]) {
        if self.blocks {
            let offset = y / 4 * SIDE * 2;
            for (block, pixels) in self.pixels[offset..offset + SIDE * 2]
                .as_chunks::<8>()
                .0
                .iter()
                .zip(out.as_chunks_mut::<4>().0)
            {
                let palette = block_colors([block[0], block[1]], [block[2], block[3]]);
                let mut bits = block[4 + y % 4];
                for dest in pixels {
                    *dest = palette[(bits & 3) as usize];
                    bits >>= 2;
                }
            }
        } else {
            let offset = y * self.side * 2;
            for (dest, src) in out.iter_mut().zip(
                self.pixels[offset..offset + self.side * 2]
                    .as_chunks::<2>()
                    .0,
            ) {
                *dest = rgb565(*src);
            }
        }
    }
    pub fn matches(&self, n: &Now) -> bool {
        n.state != 0 && (n.session, n.source, n.item) == (self.session, self.source, self.item)
    }
    pub(crate) fn has_palette(&self) -> bool {
        self.hues.is_some()
    }
    pub fn theme(&self, t: Theme) -> Theme {
        let Some((primary, surface)) = self.hues.filter(|_| !t.contrast) else {
            return t;
        };
        // Keep filled controls and their selected states in one tonal family.
        // Only the quieter surfaces and neutral labels use the second seed.
        let [canvas, rail, edge, text, hint, ..] = TONES[surface][t.night as usize];
        let [_, _, _, _, _, key, on_key, shade, on_shade, track] = TONES[primary][t.night as usize];
        Theme {
            canvas,
            rail,
            edge,
            text,
            hint,
            key,
            on_key,
            shade,
            on_shade,
            track,
            ..t
        }
    }
    /// Paint the album colors behind the player, but only inside `area`.
    pub(crate) fn background(&self, canvas: &mut Canvas, area: Area) {
        let t = canvas.t;
        if t.contrast {
            return;
        }
        #[cfg(all(feature = "vm-display", target_os = "none"))]
        if vm_draw(&self.field, area, t.canvas, t.night, 0) {
            return;
        }
        ambient::paint(canvas.rows(), &self.field, t.canvas, t.night, area);
    }

    /// `veil` / 7 is how much of the canvas color still hides the cover.
    pub(crate) fn draw(&self, canvas: &mut Canvas, rect: Area, veil: u8) {
        let ink = canvas.t.canvas;
        #[cfg(all(feature = "vm-display", target_os = "none"))]
        if vm_draw(&self.pixels, rect, ink, false, veil) {
            return;
        }
        // A strip repaint keeps everything below its last row.
        if rect.1 < canvas.bottom {
            self.render(canvas.rows(), rect, veil, ink);
        }
    }

    // Linear filtering with fixed-point coordinates. No per-frame image
    // allocations. Stretch each source row once, then blend pairs of rows.
    fn render(&self, data: &mut [u8], rect: Area, veil: u8, ink: u32) {
        let Area(left, top, width, height) = rect;
        debug_assert!(width == height && width <= 288);
        let last = (self.side - 1) as i32;
        let sample = |i: i32| {
            let x = (((2 * i + 1) * self.side as i32 * 128) / width - 128).clamp(0, last * 256);
            (
                (x / 256) as usize,
                (x / 256 + 1).min(last) as usize,
                (x % 256) as u32,
            )
        };
        let mut cols = [(0u16, 0u16); 288];
        for (x, col) in cols[..width as usize].iter_mut().enumerate() {
            let (a, _, f) = sample(x as i32);
            *col = (a as u16, f as u16);
        }
        // Only two stretched rows are live, even while scaling a full cover.
        let mut source = [[0u8; 3]; 288];
        let mut rows = [[[0u16; 4]; 288]; 2];
        let mut cached = [usize::MAX; 2];
        let radius = 28;
        let ink = ink.swap_bytes() >> 8;
        let lines = kernel::words(data).as_chunks_mut::<{ W as usize }>().0;
        for y in 0..height {
            let Some(dst) = lines.get_mut((top + y) as usize) else {
                break;
            };
            let k = y.min(height - 1 - y);
            let mut inset = 0;
            if k < radius {
                let dy = radius - k;
                while (radius - inset) * (radius - inset) + dy * dy > radius * radius {
                    inset += 1;
                }
            }
            let (a, b, fy) = sample(y);
            for line in [a, b] {
                if cached[line % 2] != line {
                    self.row(line, &mut source);
                    for (wide, &(x, f)) in rows[line % 2].iter_mut().zip(&cols[..width as usize]) {
                        let x = usize::from(x);
                        let [r, g, b] = source[x];
                        let [r1, g1, b1] = source[(x + 1).min(last as usize)];
                        let (e, f) = (256 - u32::from(f), u32::from(f));
                        // Both halves stay below 65536, so they cannot mix.
                        let rb = (u32::from(r) | u32::from(b) << 16) * e
                            + (u32::from(r1) | u32::from(b1) << 16) * f;
                        let g = u32::from(g) * e + u32::from(g1) * f;
                        *wide = [rb as u16, (rb >> 16) as u16, g as u16, 0];
                    }
                    cached[line % 2] = line;
                }
            }
            let (l, r) = (inset as usize, (width - inset) as usize);
            let dst = &mut dst[left as usize + l..left as usize + r];
            kernel::lerp(dst, &rows[a % 2][l..r], &rows[b % 2][l..r], fy);
            if veil != 0 {
                kernel::blend(dst, ink, u32::from(veil) * 24);
            }
        }
    }
}

// Like the other VM raster commands, the guest owns the layout and the SDL
// host runs the same pixel kernel. Only compact artwork crosses the boundary.
#[cfg(all(feature = "vm-display", target_os = "none"))]
fn vm_draw(bytes: &[u8], r: Area, canvas: u32, night: bool, veil: u8) -> bool {
    extern "C" {
        fn avh_vm_draw(command: *const i32);
    }
    let cmd = [
        8,
        r.0,
        r.1,
        r.2,
        r.3,
        canvas as i32,
        i32::from(night),
        i32::from(veil),
        0,
        0,
        bytes.as_ptr() as i32,
        bytes.len() as i32,
    ];
    // SAFETY: The emulator copies the command and payload synchronously.
    unsafe { avh_vm_draw(cmd.as_ptr()) };
    true
}

/// # Safety
/// Called synchronously by the VM with exclusive access to a full RGBA
/// surface and independent, readable command and 224x224 block buffers.
#[cfg(all(feature = "vm-display", not(target_os = "none")))]
#[no_mangle]
pub unsafe extern "C" fn avh_vm_art(
    pixels: *mut u8,
    cmd: *const [i32; 12],
    data: *const [u8; BYTES],
) -> i32 {
    let [op, x, y, w, h, canvas, night, veil, _, _, _, len] = unsafe { *cmd };
    if op != 8 || !(0..=7).contains(&veil) {
        return -1;
    }
    let buf = unsafe { core::slice::from_raw_parts_mut(pixels, 840 * 480 * 4) };
    let bytes = unsafe { &*data };
    if len == ambient::BYTES as i32 && (x, y, w, h) == (0, 0, 840, 480) {
        ambient::paint(
            buf,
            bytes[..ambient::BYTES].try_into().unwrap(),
            canvas as u32,
            night != 0,
            Area(x, y, w, h),
        );
    } else if len == BYTES as i32
        && w == h
        && (96..=288).contains(&w)
        && (0..=840 - w).contains(&x)
        && (0..=480 - h).contains(&y)
    {
        let image = Cover {
            session: 0,
            source: 0,
            item: 0,
            side: SIDE,
            blocks: true,
            pixels: Arc::from(&bytes[..]),
            hues: None,
            field: [0; ambient::BYTES],
        };
        image.render(buf, Area(x, y, w, h), veil as u8, canvas as u32);
    } else {
        return -1;
    }
    0
}
