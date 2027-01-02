//! Software rendering for the 840 x 480 AVH application surface. No GPU, window
//! manager, external font service, browser, or online resources are needed.
use ab_glyph::{point, Font, FontRef, ScaleFont};
use alloc::{boxed::Box, vec, vec::Vec};
use tiny_skia::Pixmap;

pub use avh_state::surface::{HEIGHT as H, WIDTH as W};
pub type Ink = u32;
#[derive(Clone, Copy)]
pub struct Theme {
    pub canvas: Ink,
    pub rail: Ink,
    pub edge: Ink,
    pub text: Ink,
    pub hint: Ink,
    pub key: Ink,
    pub on_key: Ink,
    pub shade: Ink,
    pub on_shade: Ink,
    pub track: Ink,
    pub night: bool,
    pub contrast: bool,
}
impl Theme {
    pub fn accent(mut self, index: i16, soft: bool) -> Self {
        let colors = match (index, self.night) {
            (1, false) => [0x00695e, 0xb9efe6, 0x00201a, 0xc5e3de, 0xffffff],
            (2, false) => [0x6744a5, 0xeaddff, 0x29005b, 0xe5daf5, 0xffffff],
            (3, false) => [0x874d00, 0xffdfb3, 0x321b00, 0xf2e0c5, 0xffffff],
            (4, false) => [0xa02b58, 0xffd9e4, 0x3d0020, 0xf1d9e2, 0xffffff],
            (1, true) => [0x7cd9c7, 0x074e43, 0xb9efe6, 0x345750, 0x00201a],
            (2, true) => [0xd5baff, 0x4e3475, 0xeaddff, 0x544865, 0x22004a],
            (3, true) => [0xffc473, 0x643700, 0xffdfb3, 0x5c4a35, 0x2b1500],
            (4, true) => [0xffb0ca, 0x72203f, 0xffd9e4, 0x654350, 0x380018],
            _ => [self.key, self.shade, self.on_shade, self.track, self.on_key],
        };
        if !self.contrast {
            [self.key, self.shade, self.on_shade, self.track, self.on_key] = colors;
            if soft {
                self.canvas = tint(self.key, self.canvas, 5)
            }
        }
        self
    }
    pub fn new(night: bool, contrast: bool) -> Self {
        let [canvas, rail, text, hint, edge, key, shade, on_shade, on_key, track] =
            match (night, contrast) {
                (false, false) => [
                    0xfafbff, 0xedf2fa, 0x1a1c20, 0x44474e, 0xdce2eb, 0x0b57d0, 0xd3e3fd, 0x041e49,
                    0xffffff, 0xd9e3f8,
                ],
                (true, false) => [
                    0x111318, 0x1d2129, 0xe5e7ed, 0xc2c6d0, 0x343943, 0xabc7ff, 0x254779, 0xd7e3ff,
                    0x001a41, 0x354461,
                ],
                (false, true) => [
                    0xffffff, 0xf0f0f0, 0, 0x121212, 0x7b7b7b, 0x00215a, 0xbdd5ff, 0, 0xffffff,
                    0xa1b6d0,
                ],
                (true, true) => [
                    0, 0x101010, 0xffffff, 0xffffff, 0x888888, 0xffe390, 0x554009, 0xffffff, 0,
                    0x68582d,
                ],
            };
        Self {
            canvas,
            rail,
            text,
            hint,
            edge,
            key,
            shade,
            on_shade,
            on_key,
            track,
            night,
            contrast,
        }
    }
}
pub fn tint(a: Ink, b: Ink, percent: u32) -> Ink {
    [0, 8, 16]
        .into_iter()
        .map(|i| {
            let channel = |c: Ink| (c >> i) & 255u32;
            ((channel(a) * percent + channel(b) * (100 - percent) + 50) / 100) << i
        })
        .sum()
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Area(pub i32, pub i32, pub i32, pub i32);
impl Area {
    pub fn cx(self) -> i32 {
        self.0 + self.2 / 2
    }
    pub fn cy(self) -> i32 {
        self.1 + self.3 / 2
    }
    pub fn has(self, x: i32, y: i32) -> bool {
        (self.0..self.0 + self.2).contains(&x) && (self.1..self.1 + self.3).contains(&y)
    }
}
mod dirty;
pub(crate) mod kernel;
#[cfg(feature = "vm-display")]
mod vm;
pub(crate) use dirty::{Dirty, Tiles};
pub trait Surface {
    fn data_mut(&mut self) -> &mut [u8];
}
impl Surface for Pixmap {
    fn data_mut(&mut self) -> &mut [u8] {
        Pixmap::data_mut(self)
    }
}
pub struct Canvas<P = Pixmap> {
    pub pixels: P,
    fonts: [&'static FontRef<'static>; 3],
    pub t: Theme,
    /// Rows from here down keep their pixels. The full height except while
    /// [`Canvas::strip`] repaints the top of a page.
    pub(crate) bottom: i32,
}

// Each parsed font has a sizeable table of references to the embedded file.
// Keep one copy for the whole boot, boxed onto the ARENA to stay out of LOCAL
// RAM (.bss). Construct one at a time so a paint never carries three font
// parsers through the UI task's stack.
#[inline(never)]
fn font(slot: usize) -> &'static FontRef<'static> {
    static PARSED: [spin::Once<Box<FontRef<'static>>>; 3] = [const { spin::Once::new() }; 3];
    static BYTES: [&[u8]; 3] = [
        include_bytes!("../../third_party/material/roboto-400.ttf"),
        include_bytes!("../../third_party/material/roboto-500.ttf"),
        include_bytes!("../../third_party/material/symbols.ttf"),
    ];
    PARSED[slot].call_once(|| Box::new(FontRef::try_from_slice(BYTES[slot]).unwrap()))
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct GlyphKey {
    font: u8,
    gid: u16,
    scale_bits: u32,
}

struct CachedGlyph {
    key: GlyphKey,
    bx: i16,
    by: i16,
    w: u16,
    h: u16,
    alpha: Box<[u8]>,
}

const GLYPH_SETS: usize = 64;
const GLYPH_CACHE_SLOTS: usize = GLYPH_SETS * 2;
const GLYPH_CACHE_MAX_BYTES: usize = 36 * 1024;

struct GlyphCache {
    slots: [Option<CachedGlyph>; GLYPH_CACHE_SLOTS],
    bytes: usize,
    tick: u32,
}

impl GlyphCache {
    fn new() -> Box<Self> {
        Box::new(Self {
            slots: [const { None }; GLYPH_CACHE_SLOTS],
            bytes: 0,
            tick: 0,
        })
    }

    #[inline(always)]
    fn set_index(key: GlyphKey) -> usize {
        let mut h = (key.scale_bits ^ (u32::from(key.gid) << 11) ^ (u32::from(key.font) << 27))
            .wrapping_mul(0x9e37_79b1);
        h ^= h >> 16;
        (h as usize) & (GLYPH_SETS - 1)
    }

    fn get_or_rasterize(
        &mut self,
        font_index: usize,
        font: &ab_glyph::PxScaleFont<&FontRef<'static>>,
        gid: ab_glyph::GlyphId,
    ) -> &CachedGlyph {
        let scale = font.scale();
        let key = GlyphKey {
            font: font_index as u8,
            gid: gid.0,
            scale_bits: scale.x.to_bits(),
        };
        let base = Self::set_index(key) * 2;
        if self.slots[base].as_ref().is_some_and(|e| e.key == key) {
            return self.slots[base].as_ref().unwrap();
        }
        if self.slots[base + 1].as_ref().is_some_and(|e| e.key == key) {
            return self.slots[base + 1].as_ref().unwrap();
        }
        let glyph = gid.with_scale_and_position(scale, point(0.0, 0.0));
        let entry = if let Some(outline) = font.outline_glyph(glyph) {
            let bounds = outline.px_bounds();
            let bx = bounds.min.x as i32;
            let by = bounds.min.y as i32;
            let w = (bounds.max.x - bounds.min.x).max(0.0) as usize;
            let h = (bounds.max.y - bounds.min.y).max(0.0) as usize;
            let mut alpha = vec![0u8; w.saturating_mul(h)];
            if !alpha.is_empty() {
                outline.draw(|dx, dy, a| {
                    if a <= 0.002 {
                        return;
                    }
                    let ix = dx as usize;
                    let iy = dy as usize;
                    if ix < w && iy < h {
                        alpha[iy * w + ix] = if a >= 0.996 {
                            255
                        } else {
                            (a * 255.0 + 0.5) as u32 as u8
                        };
                    }
                });
            }
            CachedGlyph {
                key,
                bx: bx as i16,
                by: by as i16,
                w: w as u16,
                h: h as u16,
                alpha: alpha.into_boxed_slice(),
            }
        } else {
            CachedGlyph {
                key,
                bx: 0,
                by: 0,
                w: 0,
                h: 0,
                alpha: Box::new([]),
            }
        };

        let add = entry.alpha.len();
        if self.bytes + add > GLYPH_CACHE_MAX_BYTES {
            for slot in &mut self.slots {
                *slot = None;
            }
            self.bytes = 0;
        }
        let idx = if self.slots[base].is_none() {
            base
        } else if self.slots[base + 1].is_none() {
            base + 1
        } else {
            self.tick = self.tick.wrapping_add(1);
            base + (self.tick as usize & 1)
        };
        if let Some(old) = self.slots[idx].take() {
            self.bytes = self.bytes.saturating_sub(old.alpha.len());
        }
        self.bytes += add;
        self.slots[idx] = Some(entry);
        self.slots[idx].as_ref().unwrap()
    }
}

static GLYPH_CACHE: spin::Mutex<Option<Box<GlyphCache>>> = spin::Mutex::new(None);

#[inline(always)]
fn ink_rgba(c: Ink) -> [u8; 4] {
    [(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]
}

/// Bit-exact `(x / 255)` for all `0 <= x <= 65534` without calling `__aeabi_uidiv`.
#[inline(always)]
fn div255(x: u32) -> u8 {
    ((x + 1 + (x >> 8)) >> 8) as u8
}

/// Integer square root via Newton iteration (exact floor(sqrt(n)), zero soft-float).
#[inline(always)]
const fn isqrt_u32(n: u32) -> u32 {
    if n < 2 {
        return n;
    }
    let mut x = 1u32 << ((32 - n.leading_zeros()).div_ceil(2));
    loop {
        let next = (x + n / x) >> 1;
        if next >= x {
            return x;
        }
        x = next;
    }
}

// Each radius has exactly `r` cap rows. A triangular table covers the common
// buttons and cards in 1176 bytes of ROM without allocating any local RAM.
const CAP_RADIUS: usize = 48;
static CAP_WIDTHS: [u8; CAP_RADIUS * (CAP_RADIUS + 1) / 2] = {
    let mut widths = [0; CAP_RADIUS * (CAP_RADIUS + 1) / 2];
    let mut r = 1;
    let mut i = 0;
    while r <= CAP_RADIUS {
        let mut y = 0;
        while y < r {
            widths[i] = cap_width(r as u32, y as u32) as u8;
            i += 1;
            y += 1;
        }
        r += 1;
    }
    widths
};

#[inline]
const fn cap_width(r: u32, row: u32) -> u32 {
    let y = (r - row) * 2 - 1;
    isqrt_u32(4 * r * r - y * y)
}

// Slider handles and EQ dots are snapped to whole or half pixels. With
// Q4 coordinates the squared distances are then multiples of 64. Cache
// their exact roots through radius 24 plus the half-pixel AA boundary.
// No working RAM or floating point is needed on the ARM controller.
static DOT_ROOTS: [u16; 49 * 49 + 1] = {
    let mut table = [0; 49 * 49 + 1];
    let mut i = 0;
    while i < table.len() {
        table[i] = isqrt_u32(i as u32 * 64) as u16;
        i += 1;
    }
    table
};

#[inline]
fn dot_distance(squared: u32) -> u32 {
    if squared.is_multiple_of(64) {
        if let Some(&value) = DOT_ROOTS.get((squared / 64) as usize) {
            return u32::from(value);
        }
    }
    isqrt_u32(squared)
}

#[inline(always)]
fn fill_words(words: &mut [u32], pixel: u32) {
    // Group stores on the word-aligned ARM framebuffer. Keep the tail exact
    // for clipped corners, text backgrounds and narrow progress indicators.
    let (blocks, rest) = words.as_chunks_mut::<8>();
    blocks.fill([pixel; 8]);
    rest.fill(pixel);
}

#[inline(always)]
fn blend_px(dst: &mut [u8], rgba: [u8; 3], cov: u32) {
    if cov >= 255 {
        dst[0] = rgba[0];
        dst[1] = rgba[1];
        dst[2] = rgba[2];
        return;
    }
    if cov == 0 {
        return;
    }
    let inv = 255 - cov;
    dst[0] = div255(u32::from(dst[0]) * inv + u32::from(rgba[0]) * cov + 127);
    dst[1] = div255(u32::from(dst[1]) * inv + u32::from(rgba[1]) * cov + 127);
    dst[2] = div255(u32::from(dst[2]) * inv + u32::from(rgba[2]) * cov + 127);
}

#[inline(always)]
fn fill_span(buf: &mut [u8], y: i32, x0: i32, x1: i32, px: [u8; 4]) {
    let x0 = x0.max(0) as usize;
    let x1 = x1.clamp(0, W as i32) as usize;
    if x0 >= x1 || y < 0 || (y as usize + 1) * W as usize * 4 > buf.len() {
        return;
    }
    let row = y as usize * W as usize;
    let start = (row + x0) * 4;
    let end = (row + x1) * 4;
    let slice = &mut buf[start..end];
    let word = u32::from_ne_bytes(px);
    // SAFETY: slice length is a multiple of 4 and Pixmap backing Vec is 4-byte aligned on ARMv7.
    let (pre, mid, post) = unsafe { slice.align_to_mut::<u32>() };
    if pre.is_empty() && post.is_empty() {
        fill_words(mid, word);
    } else {
        for chunk in slice.as_chunks_mut::<4>().0 {
            *chunk = px;
        }
    }
}

/// Save only the pixels clipped off a sliding page, or covered by a ripple.
/// Solid canvas pixels are implicit. Bound memory even for photos and glyphs.
#[derive(Default)]
pub(crate) struct MotionPatch {
    runs: Vec<Run>,
    area: Option<Area>,
}

/// Opaque pixels of one color within columns 96..820: the first column
/// relative to 96 in bits 0..10, the length in 10..20 and the row in 20..29.
struct Run(u32, [u8; 4]);

impl Run {
    fn new(x: usize, n: usize, y: i32, pixel: [u8; 4]) -> Self {
        Self((x - 96) as u32 | (n as u32) << 10 | (y as u32) << 20, pixel)
    }
    fn span(&self) -> (i32, i32, i32) {
        let x0 = 96 + (self.0 & 1023) as i32;
        (x0, x0 + (self.0 >> 10 & 1023) as i32, (self.0 >> 20) as i32)
    }
}

impl MotionPatch {
    const LIMIT: usize = 18 * 1024 / core::mem::size_of::<Run>();

    pub fn clear(&mut self) {
        self.runs.clear();
        self.area = None;
    }

    pub fn area(&self) -> Option<Area> {
        self.area
    }

    pub fn start_slide(&mut self, canvas: &mut Canvas, (dx, dy): (i32, i32)) {
        // Slides use a single axis and move monotonically back to zero.
        let edge = if dy != 0 {
            Area(96, if dy > 0 { 480 - dy } else { 0 }, 724, dy.abs())
        } else {
            Area(if dx > 0 { 820 - dx } else { 96 }, 0, dx.abs(), 480)
        };
        self.capture(canvas, edge);
        canvas.shift_content(dx, dy, canvas.t.canvas, 96, 820);
    }

    pub fn capture(&mut self, canvas: &Canvas, area: Area) {
        self.clear();
        let Area(x, y, w, h) = area;
        if x < 96
            || y < 0
            || w <= 0
            || h <= 0
            || x + w > 820
            || y + h > 480
            || self.runs.try_reserve_exact(Self::LIMIT).is_err()
        {
            return;
        }
        let bg = ink_rgba(canvas.t.canvas);
        let pixels = canvas.pixels.data().as_chunks::<4>().0;
        for row in y..y + h {
            let start = (row * W as i32 + x) as usize;
            let line = &pixels[start..start + w as usize];
            let mut i = 0;
            while i < line.len() {
                let from = i;
                let pixel = line[i];
                i += 1;
                while i < line.len() && line[i] == pixel {
                    i += 1;
                }
                if pixel != bg {
                    if self.runs.len() == Self::LIMIT {
                        // Let the renderer draw the complete animated frame instead.
                        self.clear();
                        return;
                    }
                    self.runs
                        .push(Run::new(x as usize + from, i - from, row, pixel));
                }
            }
        }
        self.area = Some(area);
    }

    /// The caller has already cleared the exposed strip or control to canvas.
    pub fn restore(&self, canvas: &mut Canvas, (dx, dy): (i32, i32)) {
        let buf = canvas.pixels.data_mut();
        for run in &self.runs {
            let (x0, x1, y) = run.span();
            fill_span(buf, y + dy, (x0 + dx).max(96), (x1 + dx).min(820), run.1);
        }
    }
}

// Index and masks are generated together from the embedded fonts. Rare
// Unicode characters and labels shrunk to fit still use the outline cache.
struct Glyph(u32, u32, u32, [i8; 4]);
static GLYPHS: &[Glyph] = include!(concat!(env!("OUT_DIR"), "/glyphs.rs"));
static MASKS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/glyphs.bin"));

fn lookup(face: usize, size: i32, ch: char) -> Option<&'static Glyph> {
    if !(1..=255).contains(&size) || ch as u32 > 0xffff {
        return None;
    }
    let key = ((face as u32) << 24) | ((size as u32) << 16) | ch as u32;
    GLYPHS
        .binary_search_by_key(&key, |g| g.0)
        .ok()
        .map(|i| &GLYPHS[i])
}

pub(crate) fn atlas_width(font_index: usize, pt: i32, label: &str) -> Option<f32> {
    label.chars().try_fold(0.0, |sum, ch| {
        lookup(font_index, pt, ch).map(|g| sum + f32::from_bits(g.2))
    })
}

fn draw_mask(buf: &mut [u8], bx: i32, by: i32, w: usize, h: usize, alpha: &[u8], rgba: [u8; 3]) {
    let rows = (buf.len() / (W as usize * 4)) as u32;
    for dy in 0..h {
        let py = by + dy as i32;
        if (py as u32) >= rows {
            continue;
        }
        let row_px = py as usize * W as usize;
        let row_a = dy * w;
        for dx in 0..w {
            let cov = alpha[row_a + dx];
            if cov == 0 {
                continue;
            }
            let px = bx + dx as i32;
            if (px as u32) < W {
                let start = (row_px + px as usize) * 4;
                if cov == 255 {
                    buf[start] = rgba[0];
                    buf[start + 1] = rgba[1];
                    buf[start + 2] = rgba[2];
                } else {
                    blend_px(&mut buf[start..start + 3], rgba, u32::from(cov));
                }
            }
        }
    }
}

impl Canvas {
    pub fn new(t: Theme) -> Self {
        Self::strip(None, t, H as i32)
    }
    /// Reuse an existing 840x480 Pixmap when available to avoid 1.61 MiB
    /// allocation/free churn and double-zeroing on every touch/repaint.
    /// Clear and draw only the rows above `bottom`.
    pub(crate) fn strip(existing: Option<Pixmap>, t: Theme, bottom: i32) -> Self {
        let pixels = match existing {
            Some(p) if p.width() == W && p.height() == H => p,
            _ => Pixmap::new(W, H).unwrap(),
        };
        let fonts = [font(0), font(1), font(2)];
        #[cfg(all(feature = "vm-display", target_os = "none"))]
        if vm::send(vm::BLOCK, Area(0, 0, 840, 480), t.canvas, [0; 4], "") {
            return Self { pixels, fonts, t, bottom: H as i32 };
        }
        let mut canvas = Self { pixels, fonts, t, bottom };
        let word = u32::from_ne_bytes(ink_rgba(t.canvas));
        fill_words(kernel::words(canvas.rows()), word);
        canvas
    }
}
impl<P: Surface> Canvas<P> {
    /// The pixels that may change, whole rows from the top.
    pub(crate) fn rows(&mut self) -> &mut [u8] {
        let end = self.bottom as usize * W as usize * 4;
        &mut self.pixels.data_mut()[..end]
    }
    /// Cover columns `x0..x1` of a row with one translucent color.
    fn blend_span(buf: &mut [u8], y: i32, x0: i32, x1: i32, c: [u8; 4], alpha: u32) {
        let (x0, x1) = (x0.max(0), x1.min(W as i32));
        let row = y as usize * W as usize * 4;
        if alpha == 0 || x0 >= x1 || y < 0 || row >= buf.len() {
            return;
        }
        let line = &mut buf[row + x0 as usize * 4..row + x1 as usize * 4];
        kernel::blend(kernel::words(line), u32::from_ne_bytes(c), alpha);
    }
    /// Pure-integer anti-aliased thick segment (zero tiny_skia, zero allocs).
    fn thick_segment(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, radius_q4: u32, c: Ink) {
        let r_out = radius_q4 + 8;
        let r_in = radius_q4.saturating_sub(8);
        let pad = (r_out / 16 + 1) as i32;
        let min_x = x0.min(x1).saturating_sub(pad).max(0);
        let max_x = x0.max(x1).saturating_add(pad).min(W as i32 - 1);
        let min_y = y0.min(y1).saturating_sub(pad).max(0);
        let max_y = y0.max(y1).saturating_add(pad).min(self.bottom - 1);
        let dx = i64::from(x1 - x0);
        let dy = i64::from(y1 - y0);
        let len2 = dx * dx + dy * dy;
        let px = ink_rgba(c);
        let rgb3 = [px[0], px[1], px[2]];
        let buf = self.rows();
        for py in min_y..=max_y {
            let row = py as usize * W as usize;
            let vy = i64::from(py - y0);
            for pxx in min_x..=max_x {
                let vx = i64::from(pxx - x0);
                let dist_q4 = if len2 == 0 {
                    isqrt_u32(((vx * vx + vy * vy) as u32) << 8)
                } else {
                    let dot = vx * dx + vy * dy;
                    let d2_q8 = if dot <= 0 {
                        (vx * vx + vy * vy) << 8
                    } else if dot >= len2 {
                        let ex = i64::from(pxx - x1);
                        let ey = i64::from(py - y1);
                        (ex * ex + ey * ey) << 8
                    } else {
                        let cross = vx * dy - vy * dx;
                        ((cross * cross) << 8) / len2
                    };
                    if d2_q8 >= i64::from(r_out * r_out) {
                        continue;
                    }
                    isqrt_u32(d2_q8 as u32)
                };
                if dist_q4 >= r_out {
                    continue;
                }
                let cov = if dist_q4 <= r_in {
                    255
                } else {
                    (((r_out - dist_q4) * 255 + 8) >> 4).min(255)
                };
                let off = (row + pxx as usize) * 4;
                if cov == 255 {
                    buf[off..off + 4].copy_from_slice(&px);
                } else {
                    blend_px(&mut buf[off..off + 3], rgb3, cov);
                }
            }
        }
    }
    pub fn block(&mut self, r: Area, corner: i32, c: Ink) {
        #[cfg(all(feature = "vm-display", target_os = "none"))]
        if vm::send(vm::BLOCK, r, c, [corner, 0, 0, 0], "") {
            return;
        }
        if r.2 <= 0 || r.3 <= 0 {
            return;
        }
        let x0 = r.0;
        let y0 = r.1;
        let x1 = r.0 + r.2;
        let y1 = r.1 + r.3;
        if x1 <= 0 || y1 <= 0 || x0 >= W as i32 || y0 >= self.bottom {
            return;
        }
        let px = ink_rgba(c);
        let rgb3 = [px[0], px[1], px[2]];
        let bottom = self.bottom;
        let buf = self.rows();
        let rad = corner.max(0).min(r.2 / 2).min(r.3 / 2);
        if rad == 0 {
            let cy0 = y0.max(0);
            let cy1 = y1.min(bottom);
            for y in cy0..cy1 {
                fill_span(buf, y, x0, x1, px);
            }
            return;
        }
        // Full-width center band (zero soft-float / zero tiny_skia allocations).
        let mid_y0 = (y0 + rad).max(0);
        let mid_y1 = (y1 - rad).min(bottom);
        for y in mid_y0..mid_y1 {
            fill_span(buf, y, x0, x1, px);
        }
        // Rounded top and bottom caps with 4x sub-pixel integer AA edges.
        let radius = rad as usize;
        let widths = (radius <= CAP_RADIUS).then(|| {
            let start = radius * (radius - 1) / 2;
            &CAP_WIDTHS[start..start + radius]
        });
        for row in 0..rad {
            let dx2 = match widths {
                Some(span) => u32::from(span[row as usize]),
                None => cap_width(rad as u32, row as u32),
            };
            let full = (dx2 >> 1) as i32; // completely covered pixels from center of corner arc
            let frac = ((dx2 & 1) * 160 + 48).min(255); // smooth edge pixel coverage
            let inset = rad - full;
            let span_l = x0 + inset;
            let span_r = x1 - inset;
            for y in [y0 + row, y1 - 1 - row] {
                if y < 0 || y >= bottom {
                    continue;
                }
                fill_span(buf, y, span_l, span_r, px);
                if inset > 0 {
                    let lx = span_l - 1;
                    if lx >= 0 && lx < W as i32 {
                        let off = (y as usize * W as usize + lx as usize) * 4;
                        blend_px(&mut buf[off..off + 3], rgb3, frac);
                    }
                    let rx = span_r;
                    if rx >= 0 && rx < W as i32 && rx != lx {
                        let off = (y as usize * W as usize + rx as usize) * 4;
                        blend_px(&mut buf[off..off + 3], rgb3, frac);
                    }
                }
            }
        }
    }
    /// Zero-alloc in-place Material 3 Shared-Axis content shift on the visible
    /// content pane (`x = rail_w..right_edge`, preserving left rail and right bezel).
    pub fn shift_content(&mut self, dx: i32, dy: i32, fill: Ink, rail_w: usize, right_edge: usize) {
        if dx == 0 && dy == 0 {
            return;
        }
        #[cfg(all(feature = "vm-display", target_os = "none"))]
        if vm::send(
            vm::SHIFT,
            Area(dx, dy, rail_w as i32, right_edge as i32),
            fill,
            [0; 4],
            "",
        ) {
            return;
        }
        let right = right_edge.min(W as usize);
        if rail_w >= right {
            return;
        }
        let cw = right - rail_w;
        let w = W as usize;
        let h = H as usize;
        let bg = ink_rgba(fill);
        let buf = self.pixels.data_mut();
        let clear = |buf: &mut [u8], y: usize, x0: usize, x1: usize| {
            fill_span(buf, y as i32, x0 as i32, x1 as i32, bg);
        };

        // Vertical shift first (in-place row copy without extra framebuffer).
        let s = (dy.unsigned_abs() as usize).min(h);
        for i in 0..h - s {
            let (from, to) = if dy > 0 { (h - 1 - s - i, h - 1 - i) } else { (i + s, i) };
            if s != 0 {
                let px = kernel::words(buf);
                kernel::copy(px, from * w + rail_w, to * w + rail_w, cw);
            }
        }
        for y in if dy > 0 { 0..s } else { h - s..h } {
            clear(buf, y, rail_w, right);
        }

        // Horizontal shift second, strictly inside [rail_w..right).
        let s = (dx.unsigned_abs() as usize).min(cw);
        for y in 0..if s == 0 { 0 } else { h } {
            let row = y * w + rail_w;
            let (from, to) = if dx > 0 { (row, row + s) } else { (row + s, row) };
            kernel::copy(kernel::words(buf), from, to, cw - s);
            let x = if dx > 0 { rail_w } else { right - s };
            clear(buf, y, x, x + s);
        }
    }

    /// Zero-alloc Material 3 expanding circular touch ripple clipped cleanly
    /// to a rounded rectangle `clip`.
    pub fn ripple(
        &mut self,
        clip: Area,
        corner: i32,
        center: (i32, i32),
        radius: i32,
        c: Ink,
        alpha: u32,
    ) {
        let (cx, cy) = center;
        #[cfg(all(feature = "vm-display", target_os = "none"))]
        if corner == (clip.3 / 2).min(24)
            && vm::send(vm::RIPPLE, clip, c, [cx, cy, radius, alpha as i32], "")
        {
            return;
        }
        if alpha == 0 || radius <= 0 || clip.2 <= 4 || clip.3 <= 4 {
            return;
        }
        let x0 = clip.0;
        let y0 = clip.1;
        let x1 = clip.0 + clip.2;
        let y1 = clip.1 + clip.3;
        let rad = corner.max(0).min(clip.2 / 2).min(clip.3 / 2);
        let r_out_sq = (rad as u32 * 2) * (rad as u32 * 2);
        let rip_sq = (radius as u32) * (radius as u32);
        let px = ink_rgba(c);
        let bottom = self.bottom;
        let buf = self.rows();

        let sy0 = (cy - radius).max(y0).max(0);
        let sy1 = (cy + radius + 1).min(y1).min(bottom);
        for y in sy0..sy1 {
            let dy = (y - cy).unsigned_abs();
            let dy_sq = dy * dy;
            if dy_sq >= rip_sq {
                continue;
            }
            let rdx = isqrt_u32(rip_sq - dy_sq) as i32;
            let mut sx0 = (cx - rdx).max(x0);
            let mut sx1 = (cx + rdx + 1).min(x1);
            // Clip to rounded rectangle corners when inside top/bottom cap rows.
            let cap_row = if y < y0 + rad {
                Some(y - y0)
            } else if y >= y1 - rad {
                Some(y1 - 1 - y)
            } else {
                None
            };
            if let Some(row) = cap_row {
                let cdy2 = (2 * (rad - row) - 1) as u32;
                let cdy2_sq = cdy2 * cdy2;
                let cdx2 = if r_out_sq > cdy2_sq {
                    isqrt_u32(r_out_sq - cdy2_sq)
                } else {
                    0
                };
                let inset = rad - (cdx2 >> 1) as i32;
                sx0 = sx0.max(x0 + inset);
                sx1 = sx1.min(x1 - inset);
            }
            Self::blend_span(buf, y, sx0, sx1, px, alpha);
        }
    }

    /// Fast zero-alloc, zero-soft-float Material 3 translucent state layer + 2 px
    /// rounded perimeter ring blended directly over existing pixels inside `r`.
    pub fn state_layer(&mut self, r: Area, corner: i32, c: Ink, fill_alpha: u32, ring_alpha: u32) {
        #[cfg(all(feature = "vm-display", target_os = "none"))]
        if vm::send(
            vm::LAYER,
            r,
            c,
            [corner, fill_alpha as i32, ring_alpha as i32, 0],
            "",
        ) {
            return;
        }
        if r.2 <= 4 || r.3 <= 4 {
            return;
        }
        let x0 = r.0;
        let y0 = r.1;
        let x1 = r.0 + r.2;
        let y1 = r.1 + r.3;
        if x1 <= 0 || y1 <= 0 || x0 >= W as i32 || y0 >= self.bottom {
            return;
        }
        let rad = corner.max(0).min(r.2 / 2).min(r.3 / 2);
        let px = ink_rgba(c);
        let bottom = self.bottom;
        let buf = self.rows();

        let blend_span = |buf: &mut [u8], y, sx0, sx1, alpha| {
            Self::blend_span(buf, y, sx0, sx1, px, alpha);
        };

        let width = |r: i32, row: i32| {
            let r = r as usize;
            if r <= CAP_RADIUS {
                u32::from(CAP_WIDTHS[r * (r - 1) / 2 + row as usize])
            } else {
                cap_width(r as u32, row as u32)
            }
        };
        let ring = 2i32;

        for row in 0..rad {
            let dx2 = width(rad, row);
            let full = (dx2 >> 1) as i32;
            let inset = rad - full;
            let span_l = x0 + inset;
            let span_r = x1 - inset;

            let inner_inset = if row < ring {
                span_r - span_l
            } else {
                let idx2 = width(rad - ring, row - ring);
                rad - (idx2 >> 1) as i32
            };

            for y in [y0 + row, y1 - 1 - row] {
                if row < ring {
                    blend_span(buf, y, span_l, span_r, ring_alpha);
                } else {
                    let in_l = (x0 + inner_inset).clamp(span_l, span_r);
                    let in_r = (x1 - inner_inset).clamp(in_l, span_r);
                    blend_span(buf, y, span_l, in_l, ring_alpha);
                    blend_span(buf, y, in_l, in_r, fill_alpha);
                    blend_span(buf, y, in_r, span_r, ring_alpha);
                }
            }
        }

        let mid_y0 = (y0 + rad).max(0);
        let mid_y1 = (y1 - rad).min(bottom);
        let in_l = (x0 + ring).min(x1);
        let in_r = (x1 - ring).max(in_l);
        for y in mid_y0..mid_y1 {
            if y < y0 + ring || y >= y1 - ring {
                blend_span(buf, y, x0, x1, ring_alpha);
            } else {
                blend_span(buf, y, x0, in_l, ring_alpha);
                blend_span(buf, y, in_l, in_r, fill_alpha);
                blend_span(buf, y, in_r, x1, ring_alpha);
            }
        }
    }
    pub fn dot(&mut self, cx: i32, cy: i32, r: f32, c: Ink) {
        if r <= 0.0 {
            return;
        }
        let r16 = libm::roundf(r * 16.0) as u32;
        #[cfg(all(feature = "vm-display", target_os = "none"))]
        if vm::send(vm::DOT, Area(cx, cy, 0, 0), c, [r16 as i32, 0, 0, 0], "") {
            return;
        }
        if r16 == 0 {
            return;
        }
        let r_out = r16 + 8;
        let r_in = r16.saturating_sub(8);
        let r_out_sq = r_out * r_out;
        let r_in_sq = r_in * r_in;
        let max_dy = (r_out / 16) as i32;
        let px = ink_rgba(c);
        let rgb3 = [px[0], px[1], px[2]];
        let bottom = self.bottom;
        let buf = self.rows();
        for dy in -max_dy..=max_dy {
            let py = cy + dy;
            if py < 0 || py >= bottom {
                continue;
            }
            let dy16 = (dy.unsigned_abs()) * 16;
            let dy16_sq = dy16 * dy16;
            if dy16_sq >= r_out_sq {
                continue;
            }
            let out_x = (dot_distance(r_out_sq - dy16_sq) / 16) as i32;
            let in_x = if dy16_sq < r_in_sq {
                let ix = (dot_distance(r_in_sq - dy16_sq) / 16) as i32;
                fill_span(buf, py, cx - ix, cx + ix + 1, px);
                ix
            } else {
                -1
            };
            let row_off = py as usize * W as usize;
            let edge_start = in_x + 1;
            for dx in edge_start..=out_x {
                let dx16 = (dx as u32) * 16;
                let d16 = dot_distance(dx16 * dx16 + dy16_sq);
                if d16 >= r_out {
                    continue;
                }
                let cov = (((r_out - d16) * 255 + 8) >> 4).min(255);
                if dx == 0 {
                    if (cx as u32) < W {
                        let off = (row_off + cx as usize) * 4;
                        blend_px(&mut buf[off..off + 3], rgb3, cov);
                    }
                } else {
                    let lx = cx - dx;
                    if (lx as u32) < W {
                        let off = (row_off + lx as usize) * 4;
                        blend_px(&mut buf[off..off + 3], rgb3, cov);
                    }
                    let rx = cx + dx;
                    if (rx as u32) < W {
                        let off = (row_off + rx as usize) * 4;
                        blend_px(&mut buf[off..off + 3], rgb3, cov);
                    }
                }
            }
        }
    }
    pub fn guide_line(&mut self, points: &[(i32, i32)], width: f32, c: Ink) {
        let rad_q4 = libm::roundf(width.max(1.0) * 8.0) as u32;
        for pair in points.windows(2) {
            self.thick_segment(pair[0].0, pair[0].1, pair[1].0, pair[1].1, rad_q4, c);
        }
    }
    pub fn response(&mut self, points: &[(i32, i32)]) {
        self.response_in(points, 0..W as i32);
    }

    /// Clip writes to the requested columns but retain the original Hermite
    /// endpoints and slopes. A drag can cut either neighboring segment in half.
    pub(crate) fn response_in(&mut self, points: &[(i32, i32)], columns: core::ops::Range<i32>) {
        let c = self.t.key;
        let px = ink_rgba(c);
        let rgb3 = [px[0], px[1], px[2]];
        let bottom = self.bottom;
        let buf = self.rows();
        const RAD_Q4: u32 = 24; // 1.5 px radius = 3.0 px stroke width
        const R_OUT: u32 = RAD_Q4 + 8;
        const R_IN: u32 = RAD_Q4 - 8;
        for pair in points.windows(2) {
            let (x0, y0) = pair[0];
            let (x1, y1) = pair[1];
            let left = x0.max(columns.start);
            let right = x1.min(columns.end - 1);
            if left > right {
                continue;
            }
            #[cfg(all(feature = "vm-display", target_os = "none"))]
            if vm::send(
                vm::CURVE,
                Area(x0, y0, x1, y1),
                c,
                [left, right + 1, 0, 0],
                "",
            ) {
                continue;
            }
            // The three-pixel stroke has full coverage on horizontal
            // segments. Skip the per-column slope and coverage divisions.
            if y0 == y1 && x0 <= x1 {
                for y in y0 - 1..=y0 + 1 {
                    fill_span(buf, y, left, right + 1, px);
                }
                continue;
            }
            let span = (x1 - x0).max(1);
            let dy = y1 - y0;
            for x in left..=right {
                if (x as u32) >= W {
                    continue;
                }
                // t in 0..=1024; smoothstep h(t) = 3t^2 - 2t^3 in Q12 (0..=4096).
                let t = ((x - x0) as u32 * 1024) / span as u32;
                let t2 = (t * t) >> 10; // 0..=1024
                let h = (t2 * (3072 - 2 * t) + 128) >> 8; // 0..=4096
                let y_q4 = (y0 << 4) + ((dy * h as i32 + 128) >> 8);
                // Slope correction for crisp constant-thickness stroke:
                // dh/dx = 6*t*(1-t)*dy / span; inv_cos ≈ sqrt(1 + slope^2).
                let slope_q4 = ((6 * t * (1024 - t)) >> 16) as i32 * dy.abs() / span;
                let scale_q4 = isqrt_u32(256 + (slope_q4 * slope_q4) as u32).max(16);
                let y_center = y_q4 >> 4;
                let half_span = ((R_OUT * scale_q4) >> 8) as i32 + 2;
                let py0 = (y_center - half_span).max(0);
                let py1 = (y_center + half_span).min(bottom - 1);
                for py in py0..=py1 {
                    let vdist_q4 = ((py << 4) - y_q4).unsigned_abs();
                    // Reject and fill by exact scaled thresholds. Only
                    // partially covered edge pixels need a division.
                    let distance = vdist_q4 << 4;
                    if distance >= R_OUT * scale_q4 {
                        continue;
                    }
                    let cov = if distance < (R_IN + 1) * scale_q4 {
                        255
                    } else {
                        let perp_q4 = distance / scale_q4;
                        (((R_OUT - perp_q4) * 255 + 8) >> 4).min(255)
                    };
                    let off = (py as usize * W as usize + x as usize) * 4;
                    if cov == 255 {
                        buf[off..off + 4].copy_from_slice(&px);
                    } else {
                        blend_px(&mut buf[off..off + 3], rgb3, cov);
                    }
                }
            }
        }
    }
    pub fn text(&mut self, r: Area, label: &str, pt: i32, c: Ink, medium: bool, center: bool) {
        self.paint_text(r, label, pt, c, medium as usize, center);
    }
    pub fn paint_text(
        &mut self,
        r: Area,
        label: &str,
        pt: i32,
        c: Ink,
        font_index: usize,
        center: bool,
    ) {
        #[cfg(all(feature = "vm-display", target_os = "none"))]
        if r.2 > 0
            && r.3 > 0
            && vm::send(
                vm::TEXT,
                r,
                c,
                [pt, font_index as i32, center as i32, 0],
                label,
            )
        {
            return;
        }
        // No glyph reaches further above its center than the font size.
        if r.cy() - pt >= self.bottom {
            return;
        }
        let face = self.fonts[font_index];
        let scale = pt as f32 * face.height_unscaled() / face.units_per_em().unwrap_or(1000.);
        let mut font = face.as_scaled(scale);
        let atlas_width = atlas_width(font_index, pt, label);
        let rgba = [(c >> 16) as u8, (c >> 8) as u8, c as u8];
        if let Some(width) = atlas_width.filter(|&w| w <= r.2 as f32) {
            let mut x = if center {
                r.cx() as f32 - width * 0.5
            } else {
                r.0 as f32
            };
            let iy = libm::roundf(r.cy() as f32 + (font.ascent() + font.descent()) * 0.5) as i32;
            let buf = self.rows();
            for ch in label.chars() {
                let &Glyph(_, offset, advance, [bx, by, w, h]) =
                    lookup(font_index, pt, ch).unwrap();
                draw_mask(
                    buf,
                    libm::roundf(x) as i32 + i32::from(bx),
                    iy + i32::from(by),
                    w as usize,
                    h as usize,
                    &MASKS[offset as usize..],
                    rgba,
                );
                x += f32::from_bits(advance);
            }
            return;
        }
        let measure = |f: &ab_glyph::PxScaleFont<&FontRef<'_>>| -> f32 {
            label.chars().map(|ch| f.h_advance(f.glyph_id(ch))).sum()
        };
        let mut width = measure(&font);
        if width > r.2 as f32 {
            font = face.as_scaled(scale * r.2 as f32 / width);
            width = measure(&font);
        }
        let mut x = if center {
            r.cx() as f32 - width / 2.
        } else {
            r.0 as f32
        };
        let y = libm::roundf(r.cy() as f32 + (font.ascent() + font.descent()) * 0.5);
        let iy = y as i32;
        let buf = self.rows();
        let mut guard = GLYPH_CACHE.lock();
        let cache = guard.get_or_insert_with(GlyphCache::new);
        for ch in label.chars() {
            let gid = font.glyph_id(ch);
            let adv = font.h_advance(gid);
            if ch == ' ' {
                x += adv;
                continue;
            }
            let ix = libm::roundf(x) as i32;
            x += adv;
            let entry = cache.get_or_rasterize(font_index, &font, gid);
            draw_mask(
                buf,
                ix + i32::from(entry.bx),
                iy + i32::from(entry.by),
                usize::from(entry.w),
                usize::from(entry.h),
                &entry.alpha,
                rgba,
            );
        }
    }
    pub fn label(&mut self, r: Area, s: &str, size: i32, c: Ink) {
        self.text(r, s, size, c, true, true)
    }
    pub fn left(&mut self, r: Area, s: &str, size: i32, c: Ink) {
        self.text(r, s, size, c, true, false)
    }
    pub fn right(&mut self, r: Area, s: &str, size: i32, c: Ink) {
        let width = atlas_width(0, size, s).unwrap_or_else(|| {
            let face = self.fonts[0];
            let font = face.as_scaled(
                size as f32 * face.height_unscaled() / face.units_per_em().unwrap_or(1000.),
            );
            s.chars().map(|ch| font.h_advance(font.glyph_id(ch))).sum()
        });
        let inset = (r.2 - libm::ceilf(width) as i32).max(0);
        self.text(
            Area(r.0 + inset, r.1, r.2 - inset, r.3),
            s,
            size,
            c,
            false,
            false,
        );
    }
    pub fn note(&mut self, r: Area, s: &str, pt: i32) {
        self.text(r, s, pt, self.t.hint, false, false)
    }
}

#[test]
fn dot_table_and_off_grid_distances_are_exact() {
    for n in 0..=64 * (DOT_ROOTS.len() as u32 + 10) {
        let v = dot_distance(n);
        assert!(v * v <= n && (v + 1) * (v + 1) > n);
    }
}

#[test]
fn rounded_caps_match_the_geometric_radius() {
    // Include cached shapes, the first computed radius and the largest
    // possible radius on this screen. Check the floor without using isqrt.
    for radius in 1..=H as usize / 2 {
        let start = radius * (radius - 1) / 2;
        for row in 0..radius {
            let width = if radius <= CAP_RADIUS {
                usize::from(CAP_WIDTHS[start + row])
            } else {
                cap_width(radius as u32, row as u32) as usize
            };
            let y = (radius - row) * 2 - 1;
            let square = 4 * radius * radius - y * y;
            assert!(width * width <= square && (width + 1) * (width + 1) > square);
        }
    }
}

#[test]
fn clipped_span_stores_match_bytewise_pixels_and_preserve_guards() {
    let color = [1, 36, 234, 255];
    let width = W as i32;
    for offset in 0..=3 {
        let mut buf = [0xa5; 4 * W as usize + 8];
        let mut expected = buf;
        for (left, right) in [
            (-40, -1),
            (-1, 0),
            (30, 22),
            (-1, width + 1),
            (width, width + 20),
        ]
        .into_iter()
        .chain((0..=33).map(|len| (3, 3 + len)))
        .chain((0..=33).map(|len| (width - len, width + 1)))
        {
            buf.fill(0xa5);
            expected.fill(0xa5);
            fill_span(&mut buf[offset..], 0, left, right, color);
            for x in left.max(0)..right.min(width) {
                let start = offset + x as usize * 4;
                expected[start..start + 4].copy_from_slice(&color);
            }
            assert!(buf == expected, "offset {offset} span {left}..{right}");
        }
    }
}

#[test]
fn compiled_glyph_masks_match_the_outline_renderer() {
    assert!(GLYPHS.windows(2).all(|pair| pair[0].0 < pair[1].0));
    let mut cache = GlyphCache::new();
    for &Glyph(key, offset, advance, [x, y, w, h]) in GLYPHS {
        let face = (key >> 24) as usize;
        let pt = ((key >> 16) & 255) as i32;
        let ch = char::from_u32(key & 65535).unwrap();
        let f = font(face);
        let scaled =
            f.as_scaled(pt as f32 * f.height_unscaled() / f.units_per_em().unwrap_or(1000.));
        let gid = f.glyph_id(ch);
        let glyph = cache.get_or_rasterize(face, &scaled, gid);
        assert_eq!(scaled.h_advance(gid).to_bits(), advance);
        assert_eq!((glyph.bx, glyph.by), (i16::from(x), i16::from(y)));
        assert_eq!((glyph.w, glyph.h), (w as u16, h as u16));
        let start = offset as usize;
        assert_eq!(&MASKS[start..start + glyph.alpha.len()], &*glyph.alpha);
    }
    assert!(lookup(0, 16, '🛻').is_none());
}

#[test]
fn both_text_faces_cover_the_menu_catalog() {
    let canvas = Canvas::new(Theme::new(true, false));
    for face in &canvas.fonts[..2] {
        for ch in avh_state::catalog::JSON.chars().filter(|c| !c.is_control()) {
            assert_ne!(face.glyph_id(ch).0, 0, "Missing menu glyph {ch:?}");
        }
    }
}

#[test]
fn shifting_moves_every_pixel_like_a_separate_copy() {
    let t = Theme::new(true, false);
    let mut px = Canvas::new(t);
    let mut seed = 3u32;
    for p in kernel::words(px.rows()) {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        *p = seed | 0xff00_0000;
    }
    let source = px.pixels.data().as_chunks::<4>().0.to_vec();
    let fill = ink_rgba(0x123456);
    for (rail, right) in [(96usize, 820usize), (88, 840), (0, 840), (101, 133)] {
        let columns = rail as i32..right as i32;
        for (dx, dy) in [
            (36, 0), (-36, 0), (1, 0), (-1, 0), (7, 0), (-9, 0), (0, 24), (0, -24), (0, 1),
            (0, -1), (0, 0), (31, 0), (-33, 0), (900, 0), (-900, 0), (0, 500), (0, -500), (5, -3),
        ] {
            px.pixels.data_mut().as_chunks_mut::<4>().0.copy_from_slice(&source);
            px.shift_content(dx, dy, 0x123456, rail, right);
            for (i, got) in px.pixels.data().as_chunks::<4>().0.iter().enumerate() {
                let (x, y) = (i as i32 % 840, i as i32 / 840);
                let (sx, sy) = (x - dx, y - dy);
                let want = if !columns.contains(&x) {
                    source[i]
                } else if columns.contains(&sx) && (0..480).contains(&sy) {
                    source[(sy * 840 + sx) as usize]
                } else {
                    fill
                };
                assert_eq!(*got, want, "({x}, {y}) moved by ({dx}, {dy}) in {columns:?}");
            }
        }
    }
}

#[test]
fn packed_runs_hold_every_column_row_and_length() {
    assert_eq!(size_of::<Run>(), 8);
    assert_eq!(MotionPatch::LIMIT, 2304);
    for (x, n, y) in [(96, 1, 0), (96, 724, 479), (819, 1, 479), (500, 320, 255), (400, 31, 256)] {
        let run = Run::new(x, n, y, [1, 2, 3, 255]);
        assert_eq!(run.span(), (x as i32, (x + n) as i32, y));
    }
}

#[test]
fn a_strip_draws_the_same_rows_and_keeps_the_rest() {
    let t = Theme::new(true, false);
    let draw = |p: &mut Canvas| {
        p.block(Area(100, 20, 300, 90), 30, 0x6080a0);
        p.dot(500, 60, 40., 0xa08060);
        p.guide_line(&[(600, 10), (700, 120)], 5., 0xffffff);
        p.response(&[(100, 40), (200, 90), (300, 50)]);
        p.left(Area(110, 30, 300, 60), "Strip", 40, 0xffffff);
        p.ripple(Area(400, 20, 200, 100), 24, (480, 60), 70, 0xff8800, 60);
        p.state_layer(Area(620, 30, 120, 80), 20, 0x00ff88, 40, 90);
    };
    let mut whole = Canvas::new(t);
    draw(&mut whole);
    let mut old = Canvas::new(t);
    old.pixels.data_mut().fill(0x5a);
    let mut strip = Canvas::strip(Some(old.pixels), t, 66);
    draw(&mut strip);
    let split = 66 * 840 * 4;
    assert!(strip.pixels.data()[..split] == whole.pixels.data()[..split]);
    assert!(strip.pixels.data()[split..].iter().all(|&v| v == 0x5a));
}
