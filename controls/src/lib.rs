#![no_std]
//! Host, WebAssembly and freestanding ARM share this UI model. No hardware I/O.
//! Tables are validated against the official update by the host-side inspector.
#[cfg(feature = "delay-buffers")]
extern crate alloc;
pub const HZ: [u16; 13] = [
    50, 80, 125, 200, 315, 500, 800, 1250, 2000, 3150, 5000, 8000, 12500,
];
pub const DUTY: [u8; 48] = [
    4, 5, 6, 7, 8, 9, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28, 30, 32, 34, 36, 38, 40, 42, 44, 46,
    48, 50, 52, 54, 56, 58, 60, 62, 64, 66, 68, 70, 72, 74, 76, 78, 80, 84, 86, 88, 92, 96, 100,
];
pub mod dsp;
pub use dsp::dolby::{
    compose_hardware_dsp, DapProcessor, DialogueFilter, DolbyConfig, DolbyIeq, DolbyProfile,
    HardwareDspTarget,
};
pub type Curve = [i8; 13];
/// Test chart only. Approximate picture controls in YIQ so hue and saturation
/// don't change neutral grays. Never modify the framebuffer's electrical drive.
pub fn picture_sample(rgb: u32, black: i32, contrast: i32, color: i32, hue: i32, temp: i32) -> u32 {
    let r = ((rgb >> 16) & 255) as f64;
    let g = ((rgb >> 8) & 255) as f64;
    let b = (rgb & 255) as f64;
    let y = 0.299 * r + 0.587 * g + 0.114 * b;
    let i = 0.596 * r - 0.274 * g - 0.322 * b;
    let q = 0.211 * r - 0.523 * g + 0.312 * b;
    let angle = hue as f64 * core::f64::consts::PI / 96.;
    let k = 1. + color as f64 / 24.;
    let (sin, cos) = libm::sincos(angle);
    let (i, q) = ((i * cos - q * sin) * k, (i * sin + q * cos) * k);
    let l = (y - 127.5) * (1. + contrast as f64 / 32.) + 127.5 + black as f64 * 2.;
    let t = temp as f64 * 7.;
    let byte = |v: f64| libm::round(v).clamp(0., 255.) as u32;
    (byte(l + 0.956 * i + 0.621 * q + t) << 16)
        | (byte(l - 0.272 * i - 0.647 * q) << 8)
        | byte(l - 1.106 * i + 1.703 * q - t)
}
/// Standard mode crossover frequencies in tenths of one hertz.
pub const CROSSOVERS: [u16; 11] = [250, 315, 400, 500, 630, 800, 1000, 1250, 1600, 2000, 2500];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tuning {
    pub gains: Curve,
    pub sub_enabled: bool,
    pub cutoff: u8,
    pub sub_db: i8,
    pub reversed: bool,
    /// Delay applied to the sub output in 2.5 cm distance-equivalent increments.
    pub delay: u8,
    pub width: u8,
}
impl Tuning {
    pub const FLAT: Self = Self {
        gains: [0; 13],
        sub_enabled: false,
        cutoff: 5,
        sub_db: 0,
        reversed: false,
        delay: 0,
        width: 100,
    };
    pub fn valid(&self) -> bool {
        self.gains
            .iter()
            .all(|x| (-12..=12).contains(x) && x % 2 == 0)
            && self.cutoff < 11
            && (-24..=10).contains(&self.sub_db)
            && self.delay <= 140
            && self.width <= 150
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Controls {
    presets: [Tuning; 2],
    previous: [Option<Tuning>; 2],
    slot: usize,
    night: bool,
    levels: [u8; 2],
    order: [u8; 6],
    source: u8,
}

impl Default for Controls {
    fn default() -> Self {
        Self::new()
    }
}

impl Controls {
    pub const fn new() -> Self {
        Self {
            presets: [Tuning::FLAT; 2],
            previous: [None; 2],
            slot: 0,
            night: false,
            levels: [48, 14],
            order: [0, 1, 2, 3, 4, 5],
            source: 0,
        }
    }
    pub fn reset_all(&mut self) {
        *self = Self::new();
    }
    pub fn hz(&self, i: usize) -> u16 {
        HZ.get(i).copied().unwrap_or(0)
    }
    pub fn tuning(&self) -> Tuning {
        self.presets[self.slot]
    }
    pub fn curve(&self) -> Curve {
        self.tuning().gains
    }
    pub fn gain(&self, i: usize) -> i8 {
        self.curve().get(i).copied().unwrap_or(0)
    }
    pub fn slot(&self) -> usize {
        self.slot
    }
    pub fn select_slot(&mut self, n: usize) {
        if n < 2 {
            self.slot = n;
        }
    }
    pub fn copy_slot(&mut self) {
        let t = self.tuning();
        self.slot ^= 1;
        self.apply(t);
    }
    /// Original starting curves in the categories listed in Pioneer's manual.
    /// These values do not purport to match the proprietary preset tables.
    pub fn recipe(&mut self, index: usize) {
        const RECIPES: [Curve; 5] = [
            [8, 8, 6, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0],
            [4, 4, 2, 0, -2, -2, 0, 0, 2, 2, 4, 4, 2],
            [6, 4, 4, 2, 0, -2, -2, 0, 0, 2, 2, 2, 0],
            [-4, -4, -2, -2, 0, 2, 2, 4, 4, 2, 2, 0, 0],
            [0; 13],
        ];
        if let Some(&gains) = RECIPES.get(index) {
            self.apply(Tuning {
                gains,
                ..self.tuning()
            })
        }
    }
    pub fn apply(&mut self, next: Tuning) {
        if next.valid() && self.tuning() != next {
            self.previous[self.slot] = Some(self.tuning());
            self.presets[self.slot] = next;
        }
    }
    pub fn sub(&self) -> bool {
        self.tuning().sub_enabled
    }
    pub fn cutoff(&self) -> u8 {
        self.tuning().cutoff
    }
    pub fn frequency(&self) -> u16 {
        CROSSOVERS[self.cutoff() as usize]
    }
    pub fn trim(&self) -> i8 {
        self.tuning().sub_db
    }
    pub fn reversed(&self) -> bool {
        self.tuning().reversed
    }
    pub fn delay(&self) -> u8 {
        self.tuning().delay
    }
    pub fn width(&self) -> u8 {
        self.tuning().width
    }
    pub fn set_sub(&mut self, enabled: i32) {
        self.apply(Tuning {
            sub_enabled: enabled != 0,
            ..self.tuning()
        })
    }
    pub fn set_cutoff(&mut self, i: i32) {
        self.apply(Tuning {
            cutoff: i.clamp(0, 10) as u8,
            ..self.tuning()
        })
    }
    pub fn set_trim(&mut self, v: i32) {
        self.apply(Tuning {
            sub_db: v.clamp(-24, 10) as i8,
            ..self.tuning()
        })
    }
    pub fn set_reversed(&mut self, v: i32) {
        self.apply(Tuning {
            reversed: v != 0,
            ..self.tuning()
        })
    }
    pub fn set_delay(&mut self, v: i32) {
        self.apply(Tuning {
            delay: v.clamp(0, 140) as u8,
            ..self.tuning()
        })
    }
    pub fn set_width(&mut self, v: i32) {
        self.apply(Tuning {
            width: v.clamp(0, 150) as u8,
            ..self.tuning()
        })
    }
    pub fn reset_bass(&mut self) {
        self.apply(Tuning {
            gains: self.curve(),
            ..Tuning::FLAT
        })
    }
    /// A group moves as a unit so adjacent bands retain their relative gains.
    pub fn change(&mut self, first: usize, last: usize, direction: i32) {
        if first > last || last >= HZ.len() || !matches!(direction, -1 | 1) {
            return;
        }
        let mut next = self.curve();
        for value in &mut next[first..=last] {
            *value += 2 * direction as i8;
            if value.abs() > 12 {
                return;
            }
        }
        self.apply(Tuning {
            gains: next,
            ..self.tuning()
        });
    }
    /// Center a group slider on its gain range, in 2 dB detents. A band's
    /// individual adjustment survives moving the group, even near the limits.
    pub fn group(&self, first: usize, last: usize) -> i32 {
        if first > last || last >= HZ.len() {
            return 0;
        }
        let curve = self.curve();
        let values = &curve[first..=last];
        let lo = i32::from(*values.iter().min().unwrap());
        let hi = i32::from(*values.iter().max().unwrap());
        (lo + hi).div_euclid(4) * 2
    }
    pub fn move_group(&mut self, first: usize, last: usize, gain: i32) {
        if first > last || last >= HZ.len() || !(-12..=12).contains(&gain) || gain % 2 != 0 {
            return;
        }
        let mut curve = self.curve();
        let values = &mut curve[first..=last];
        let lo = i32::from(*values.iter().min().unwrap());
        let hi = i32::from(*values.iter().max().unwrap());
        let delta = (gain - self.group(first, last)).clamp(-12 - lo, 12 - hi);
        for value in values {
            *value += delta as i8;
        }
        self.apply(Tuning {
            gains: curve,
            ..self.tuning()
        });
    }
    pub fn flatten(&mut self) {
        self.apply(Tuning {
            gains: [0; 13],
            ..self.tuning()
        })
    }
    pub fn undo_ready(&self) -> bool {
        self.previous[self.slot].is_some()
    }
    pub fn undo(&mut self) {
        if let Some(v) = self.previous[self.slot].take() {
            self.presets[self.slot] = v
        }
    }
    pub fn clear_undo(&mut self) {
        self.previous[self.slot] = None
    }
    pub fn night(&self) -> bool {
        self.night
    }
    pub fn set_night(&mut self, enabled: bool) {
        self.night = enabled
    }
    pub fn step(&self) -> u8 {
        self.levels[self.night as usize]
    }
    /// Requested units only. The physical output still depends on the panel controller.
    pub fn request(&self) -> u8 {
        DUTY[(self.step() - 1) as usize]
    }
    pub fn set_step(&mut self, step: i32) {
        self.levels[self.night as usize] = step.clamp(1, 48) as u8
    }
    pub fn source_at(&self, i: usize) -> i32 {
        self.order.get(i).map_or(-1, |&v| v as i32)
    }
    pub fn swap_sources(&mut self, a: usize, b: usize) {
        if a < 6 && b < 6 {
            self.order.swap(a, b)
        }
    }
    pub fn active_source(&self) -> u8 {
        self.source
    }
    pub fn choose_source(&mut self, id: usize) {
        if id < 6 {
            self.source = id as u8
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod browser;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quick_slider_preserves_fine_tuning_and_undo() {
        let mut c = Controls::new();
        c.change(2, 2, 1);
        let prior = c.curve();
        c.move_group(0, 3, 12);
        assert_eq!(&c.curve()[..5], &[10, 10, 12, 10, 0]);
        assert_eq!(c.group(0, 3), 10);
        c.undo();
        assert_eq!(c.curve(), prior);
        c.move_group(0, 3, -12);
        assert_eq!(&c.curve()[..4], &[-12, -12, -10, -12]);
        c.move_group(2, 3, 5);
        c.move_group(41, usize::MAX, 0);
        assert_eq!(c.group(0, 3), -12);
    }
    #[test]
    fn bounds_and_undo() {
        let mut c = Controls::new();
        for i in 0..13 {
            for _ in 0..10 {
                c.change(i, i, 1)
            }
            assert_eq!(c.gain(i), 12);
            for _ in 0..17 {
                c.change(i, i, -1)
            }
            assert_eq!(c.gain(i), -12);
        }
        c.flatten();
        c.undo();
        assert_eq!(c.curve(), [-12; 13]);
        assert!(!c.undo_ready());
        c.select_slot(1);
        assert_eq!(c.curve(), [0; 13]);
        c.change(3, 2, 1);
        c.change(0, 13, 1);
        c.change(0, 12, i32::MAX);
        assert!(!c.undo_ready());
        for _ in 0..6 {
            c.change(2, 2, 1)
        }
        c.change(0, 3, 1);
        assert_eq!(c.gain(0), 0);
        c.undo();
        assert_eq!(c.gain(2), 10);
        c.select_slot(0);
        assert_eq!(c.gain(2), -12);
    }
    #[test]
    fn curve_and_modes() {
        let mut c = Controls::new();
        assert_eq!(c.request(), 100);
        c.set_night(true);
        assert_eq!(c.step(), 14);
        c.set_step(-1);
        assert_eq!(c.request(), 4);
        for n in 2..=48 {
            let last = c.request();
            c.set_step(n);
            assert!(c.request() > last);
        }
        c.set_step(i32::MAX);
        assert_eq!(c.step(), 48);
        c.set_step(24);
        assert_eq!(c.request(), 44);
        c.set_night(false);
        assert_eq!(c.step(), 48);
        c.set_night(true);
        assert_eq!(c.step(), 24);
    }
    #[test]
    fn reorder_keeps_active_id() {
        let mut c = Controls::new();
        c.choose_source(2);
        c.swap_sources(0, 2);
        c.swap_sources(0, usize::MAX);
        c.choose_source(42);
        assert_eq!(
            (c.source_at(0), c.source_at(2), c.active_source()),
            (2, 0, 2)
        );
    }
}
