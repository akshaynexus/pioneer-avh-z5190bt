//! Software rendering for the 840 x 480 AVH application surface. No GPU, window
//! manager, external font service, browser, or online resources are needed.
use ab_glyph::{point, Font, FontRef, ScaleFont};
use alloc::boxed::Box;
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform,
};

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
fn rgb(ink: Ink) -> Color {
    Color::from_rgba8((ink >> 16) as u8, (ink >> 8) as u8, ink as u8, 255)
}
pub struct Canvas {
    pub pixels: Pixmap,
    fonts: [&'static FontRef<'static>; 3],
    pub t: Theme,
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
fn isqrt_u32(n: u32) -> u32 {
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
    let x1 = x1.min(W as i32) as usize;
    if x0 >= x1 || y < 0 || y >= H as i32 {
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
        mid.fill(word);
    } else {
        for chunk in slice.as_chunks_mut::<4>().0 {
            *chunk = px;
        }
    }
}

impl Canvas {
    pub fn new(t: Theme) -> Self {
        Self::reuse(None, t)
    }
    /// Reuse an existing 840x480 Pixmap when available to avoid 1.61 MiB
    /// allocation/free churn and double-zeroing on every touch/repaint.
    pub fn reuse(existing: Option<Pixmap>, t: Theme) -> Self {
        let mut pixels = match existing {
            Some(p) if p.width() == W && p.height() == H => p,
            _ => Pixmap::new(W, H).unwrap(),
        };
        let bg = ink_rgba(t.canvas);
        let word = u32::from_ne_bytes(bg);
        let data = pixels.data_mut();
        // SAFETY: data length is 840*480*4 (multiple of 4) and aligned for u32 writes.
        let (pre, mid, post) = unsafe { data.align_to_mut::<u32>() };
        if pre.is_empty() && post.is_empty() {
            mid.fill(word);
        } else {
            for chunk in data.as_chunks_mut::<4>().0 {
                *chunk = bg;
            }
        }
        let fonts = [font(0), font(1), font(2)];
        Self { pixels, fonts, t }
    }
    fn paint(c: Ink) -> Paint<'static> {
        let mut p = Paint::default();
        p.set_color(rgb(c));
        p
    }
    pub fn block(&mut self, r: Area, corner: i32, c: Ink) {
        if r.2 <= 0 || r.3 <= 0 {
            return;
        }
        let x0 = r.0;
        let y0 = r.1;
        let x1 = r.0 + r.2;
        let y1 = r.1 + r.3;
        if x1 <= 0 || y1 <= 0 || x0 >= W as i32 || y0 >= H as i32 {
            return;
        }
        let px = ink_rgba(c);
        let rgb3 = [px[0], px[1], px[2]];
        let buf = self.pixels.data_mut();
        let rad = corner.max(0).min(r.2 / 2).min(r.3 / 2);
        if rad == 0 {
            let cy0 = y0.max(0);
            let cy1 = y1.min(H as i32);
            for y in cy0..cy1 {
                fill_span(buf, y, x0, x1, px);
            }
            return;
        }
        // Full-width center band (zero soft-float / zero tiny_skia allocations).
        let mid_y0 = (y0 + rad).max(0);
        let mid_y1 = (y1 - rad).min(H as i32);
        for y in mid_y0..mid_y1 {
            fill_span(buf, y, x0, x1, px);
        }
        // Rounded top and bottom caps with 4x sub-pixel integer AA edges.
        let r2_16 = (rad as u32 * 2) * (rad as u32 * 2); // (2*r)^2 in half-pixel units
        for row in 0..rad {
            // Distance from circle center in half-pixel units: 2*(rad - row) - 1
            let dy2 = (2 * (rad - row) - 1) as u32;
            let dy2_sq = dy2 * dy2;
            let dx2 = if r2_16 > dy2_sq {
                isqrt_u32(r2_16 - dy2_sq)
            } else {
                0
            };
            let full = (dx2 >> 1) as i32; // completely covered pixels from center of corner arc
            let frac = ((dx2 & 1) * 160 + 48).min(255); // smooth edge pixel coverage
            let inset = rad - full;
            let span_l = x0 + inset;
            let span_r = x1 - inset;
            for y in [y0 + row, y1 - 1 - row] {
                if y < 0 || y >= H as i32 {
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
    pub fn dot(&mut self, x: i32, y: i32, r: f32, c: Ink) {
        self.pixels.fill_path(
            &PathBuilder::from_circle(x as f32, y as f32, r).unwrap(),
            &Self::paint(c),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    pub fn guide_line(&mut self, points: &[(i32, i32)], width: f32, c: Ink) {
        let mut p = PathBuilder::new();
        p.move_to(points[0].0 as f32, points[0].1 as f32);
        for &(x, y) in &points[1..] {
            p.line_to(x as f32, y as f32)
        }
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        self.pixels.stroke_path(
            &p.finish().unwrap(),
            &Self::paint(c),
            &stroke,
            Transform::identity(),
            None,
        );
    }
    pub fn response(&mut self, points: &[(i32, i32)]) {
        let mut p = PathBuilder::new();
        p.move_to(points[0].0 as f32, points[0].1 as f32);
        for pair in points.windows(2) {
            let mid = (pair[0].0 + pair[1].0) as f32 * 0.5;
            p.cubic_to(
                mid,
                pair[0].1 as f32,
                mid,
                pair[1].1 as f32,
                pair[1].0 as f32,
                pair[1].1 as f32,
            );
        }
        let stroke = Stroke {
            width: 3.,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        self.pixels.stroke_path(
            &p.finish().unwrap(),
            &Self::paint(self.t.key),
            &stroke,
            Transform::identity(),
            None,
        );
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
        let face = self.fonts[font_index];
        let scale = pt as f32 * face.height_unscaled() / face.units_per_em().unwrap_or(1000.);
        let mut font = face.as_scaled(scale);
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
        let rgba = [(c >> 16) as u8, (c >> 8) as u8, c as u8];
        let buf = self.pixels.data_mut();
        for ch in label.chars() {
            let gid = font.glyph_id(ch);
            let adv = font.h_advance(gid);
            if ch == ' ' {
                x += adv;
                continue;
            }
            let glyph = gid.with_scale_and_position(font.scale(), point(libm::roundf(x), y));
            x += adv;
            if let Some(outline) = font.outline_glyph(glyph) {
                let bounds = outline.px_bounds();
                let bx = bounds.min.x as i32;
                let by = bounds.min.y as i32;
                outline.draw(|dx, dy, a| {
                    if a <= 0.002 {
                        return;
                    }
                    let px = bx + dx as i32;
                    let py = by + dy as i32;
                    if (px as u32) < W && (py as u32) < H {
                        let start = (py as usize * W as usize + px as usize) * 4;
                        if a >= 0.996 {
                            buf[start] = rgba[0];
                            buf[start + 1] = rgba[1];
                            buf[start + 2] = rgba[2];
                        } else {
                            let cov = (a * 255.0 + 0.5) as u32;
                            blend_px(&mut buf[start..start + 3], rgba, cov);
                        }
                    }
                });
            }
        }
    }
    pub fn label(&mut self, r: Area, s: &str, size: i32, c: Ink) {
        self.text(r, s, size, c, true, true)
    }
    pub fn left(&mut self, r: Area, s: &str, size: i32, c: Ink) {
        self.text(r, s, size, c, true, false)
    }
    pub fn note(&mut self, r: Area, s: &str, pt: i32) {
        self.text(r, s, pt, self.t.hint, false, false)
    }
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
