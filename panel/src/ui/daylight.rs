//! Day-bank correction for Material colors. Never filter the framebuffer,
//! change the backlight request, or change picture settings for other sources.
use super::{signed, Act, Area, Frame, Icon, Knob, Panel, Settings, Theme};
use crate::draw::Ink;
use avh_state::DayColors;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DayTone {
    Midtones,
    Contrast,
    Warmth,
}

impl DayTone {
    fn min(self) -> i32 {
        if self == Self::Contrast {
            0
        } else {
            -i32::from(DayColors::LIMIT)
        }
    }

    pub(super) fn steps(self) -> i32 {
        i32::from(DayColors::LIMIT) - self.min()
    }

    fn field(self, colors: &mut DayColors) -> &mut i8 {
        match self {
            Self::Midtones => &mut colors.midtones,
            Self::Contrast => &mut colors.contrast,
            Self::Warmth => &mut colors.warmth,
        }
    }

    pub(super) fn adjust(self, colors: &mut DayColors, delta: i32) {
        let field = self.field(colors);
        *field = i32::from(*field)
            .saturating_add(delta)
            .clamp(self.min(), i32::from(DayColors::LIMIT)) as i8;
    }

    pub(super) fn slide(self, colors: &mut DayColors, position: i32) {
        *self.field(colors) = (self.min() + position.clamp(0, self.steps())) as i8;
    }
}

// The parabolic weight peaks in the midtones and vanishes at both endpoints.
// Contrast pushes away from middle gray. Warmth tilts red and blue oppositely.
// Even the strongest combined adjustment keeps all channel ramps monotone.
fn correct(rgb: Ink, c: DayColors) -> Ink {
    let channel = |v: u32, temp: i32| {
        let v = (v & 255) as i32;
        let lift = 3 * i32::from(c.midtones) + temp * 2 * i32::from(c.warmth);
        let shift = 16 * lift + (v - 128) * i32::from(c.contrast);
        (v + ((v * (255 - v) * shift + (1 << 17)) >> 18)).clamp(0, 255) as u32
    };
    channel(rgb >> 16, 1) << 16 | channel(rgb >> 8, 0) << 8 | channel(rgb, -1)
}

pub(super) fn palette(mut t: Theme, settings: &Settings) -> Theme {
    let c = settings.day_colors;
    if settings.mixer.night() || c.neutral() {
        return t;
    }
    // Only ten colors before rasterization, even with album-derived accents.
    for role in [
        &mut t.canvas,
        &mut t.rail,
        &mut t.edge,
        &mut t.text,
        &mut t.hint,
        &mut t.key,
        &mut t.on_key,
        &mut t.shade,
        &mut t.on_shade,
        &mut t.track,
    ] {
        *role = correct(*role, c);
    }
    t
}

impl Frame {
    pub(super) fn day_colors(&mut self, panel: &Panel) {
        let t = self.p.t;
        let mut colors = panel.settings.day_colors;
        self.p.dot(132, 41, 26., t.rail);
        self.p.icon(Icon::Back, 132, 41, 28, t.key);
        self.add(Area(100, 8, 66, 66), Act::DayColors(false));
        self.p.left(Area(176, 8, 360, 66), "Day colors", 28, t.text);
        self.text_action(
            Area(659, 9, 153, 64),
            "Reset colors",
            Act::ResetDayColors,
            true,
        );

        // 12 adjacent gray patches plus red, green and blue at three levels.
        // Keep the endpoints visible even on white or black backgrounds.
        self.p.block(Area(114, 84, 700, 92), 0, t.edge);
        for i in 0..12 {
            let v = ((i * 255 + 5) / 11) as u32;
            self.p.block(
                Area(116 + 58 * i, 86, 58, 52),
                0,
                correct(v * 0x010101, colors),
            );
        }
        for (i, shift) in [16, 8, 0].into_iter().enumerate() {
            for (offset, width, v) in [(0, 77, 96), (77, 78, 176), (155, 77, 255)] {
                self.p.block(
                    Area(116 + i as i32 * 232 + offset, 140, width, 34),
                    0,
                    correct(v << shift, colors),
                );
            }
        }

        for (y, tone, label) in [
            (224, DayTone::Midtones, "Midtones"),
            (300, DayTone::Contrast, "Contrast"),
            (376, DayTone::Warmth, "Warmth"),
        ] {
            let value = *tone.field(&mut colors);
            self.p.left(Area(116, y - 28, 116, 56), label, 19, t.text);
            self.slider(
                Knob::DayTone(tone),
                y,
                i32::from(value) - tone.min(),
                tone.steps(),
                true,
                panel.factory_home,
            );
            self.p
                .label(Area(712, y - 28, 100, 56), &signed(value), 21, t.key);
        }
        self.p.note(
            Area(116, 420, 696, 44),
            if panel.settings.mixer.night() {
                "Night mode · The samples preview your Day colors."
            } else {
                "Affects Material in Day mode only. Keep each gray step visible."
            },
            16,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ratio(a: Ink, b: Ink) -> f64 {
        fn luminance(rgb: Ink) -> f64 {
            let linear = |v| {
                let v = f64::from(v) / 255.;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(rgb >> 16)
                + 0.7152 * linear((rgb >> 8) & 255)
                + 0.0722 * linear(rgb & 255)
        }
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn all_day_colors_preserve_ramp_and_theme_legibility() {
        let mut s = Settings::default();
        for midtones in -4..=4 {
            for contrast in 0..=4 {
                for warmth in -4..=4 {
                    let c = DayColors {
                        midtones,
                        contrast,
                        warmth,
                    };
                    s.day_colors = c;
                    assert_eq!(correct(0, c), 0);
                    assert_eq!(correct(0xffffff, c), 0xffffff);
                    let mut last = 0;
                    for v in 1..=255 {
                        let next = correct(v * 0x010101, c);
                        for mask in [0xff0000, 0xff00, 0xff] {
                            assert!(next & mask >= last & mask);
                        }
                        last = next;
                    }
                    for dark in [true, false] {
                        for bucket in &crate::tones::TONES {
                            let colors = bucket[dark as usize].map(|v| correct(v, c));
                            for (a, b) in [(0, 3), (1, 4), (5, 6), (7, 8)] {
                                assert!(ratio(colors[a], colors[b]) >= 4.5);
                            }
                        }
                        for high in [true, false] {
                            for accent in 0..5 {
                                let t = palette(Theme::new(dark, high).accent(accent, false), &s);
                                assert!(ratio(t.text, t.canvas) >= 7.);
                                for (a, b) in
                                    [(t.hint, t.rail), (t.key, t.on_key), (t.shade, t.on_shade)]
                                {
                                    assert!(ratio(a, b) >= 4.5, "{a:x}/{b:x} {c:?}");
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn night_skips_day_correction_even_with_light_theme() {
        let mut s = Settings::default();
        s.manual_light(true);
        s.day_colors.midtones = 4;
        let base = Theme::new(false, false);
        assert_eq!(palette(base, &s).key, base.key);
        s.manual_light(false);
        assert_ne!(palette(base, &s).key, base.key);
    }
}
