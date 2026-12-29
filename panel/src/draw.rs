//! Software rendering for the 840 x 480 AVH application surface. No GPU, window
//! manager, external font service, browser, or online resources are needed.
use ab_glyph::{point, Font, FontRef, ScaleFont};
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Stroke, Transform,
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
            (1, true) => [0x7cd9c7, 0x074e43, 0xb9efe6, 0x345750, 0x00382e],
            (2, true) => [0xd5baff, 0x4e3475, 0xeaddff, 0x544865, 0x381b60],
            (3, true) => [0xffc473, 0x643700, 0xffdfb3, 0x5c4a35, 0x442400],
            (4, true) => [0xffb0ca, 0x72203f, 0xffd9e4, 0x654350, 0x590b2c],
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
                    0x032e6b, 0x354461,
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
    fn path(self, r: i32) -> Path {
        let r = r.min(self.2 / 2).min(self.3 / 2) as f32;
        let (x, y, h, v) = (
            self.0 as f32,
            self.1 as f32,
            (self.0 + self.2) as f32,
            (self.1 + self.3) as f32,
        );
        let mut p = PathBuilder::new();
        p.move_to(x + r, y);
        p.line_to(h - r, y);
        p.quad_to(h, y, h, y + r);
        p.line_to(h, v - r);
        p.quad_to(h, v, h - r, v);
        p.line_to(x + r, v);
        p.quad_to(x, v, x, v - r);
        p.line_to(x, y + r);
        p.quad_to(x, y, x + r, y);
        p.close();
        p.finish().unwrap()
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
// Keep one copy for the whole boot. Construct one at a time so a paint never
// carries three font parsers through the UI task's stack.
#[inline(never)]
fn font(slot: usize) -> &'static FontRef<'static> {
    static PARSED: [spin::Once<FontRef<'static>>; 3] = [const { spin::Once::new() }; 3];
    static BYTES: [&[u8]; 3] = [
        include_bytes!("../../third_party/material/roboto-400.ttf"),
        include_bytes!("../../third_party/material/roboto-500.ttf"),
        include_bytes!("../../third_party/material/symbols.ttf"),
    ];
    PARSED[slot].call_once(|| FontRef::try_from_slice(BYTES[slot]).unwrap())
}
impl Canvas {
    pub fn new(t: Theme) -> Self {
        let mut pixels = Pixmap::new(W, H).unwrap();
        pixels.fill(rgb(t.canvas));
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
        self.pixels.fill_path(
            &r.path(corner),
            &Self::paint(c),
            FillRule::Winding,
            Transform::identity(),
            None,
        )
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
            let mut glyph = font.scaled_glyph(ch);
            glyph.position = point(libm::roundf(x), y);
            x += font.h_advance(glyph.id);
            if let Some(outline) = font.outline_glyph(glyph) {
                let bounds = outline.px_bounds();
                outline.draw(|dx, dy, a| {
                    let px = bounds.min.x as i32 + dx as i32;
                    let py = bounds.min.y as i32 + dy as i32;
                    if (px as u32) < W && (py as u32) < H {
                        let start = (py as usize * W as usize + px as usize) * 4;
                        let coverage = libm::roundf(a * 255.).clamp(0., 255.) as u32;
                        for (dest, src) in buf[start..start + 3].iter_mut().zip(rgba) {
                            *dest = ((u32::from(*dest) * (255 - coverage)
                                + u32::from(src) * coverage
                                + 127)
                                / 255) as u8;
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
