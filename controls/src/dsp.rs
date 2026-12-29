//! Allocation-free stereo EQ, mid/side width and a genuine 2.1 split.
//! Coefficients follow the W3C Audio EQ Cookbook. Stored in f64 to retain
//! precision near 25 Hz. Audio inputs and outputs use floating-point PCM.
pub mod cabin;
pub mod dolby;
use crate::{Tuning, CROSSOVERS, HZ};
use core::f64::consts::{FRAC_1_SQRT_2, PI};
use libm::{cos, pow, round, sin};

pub const MIN_RATE: u32 = 32000;
pub const MAX_RATE: u32 = 192000;
const DELAY_LEN: usize = 2048;
#[cfg(feature = "delay-buffers")]
type History<const N: usize> = alloc::boxed::Box<[f32; N]>;
#[cfg(not(feature = "delay-buffers"))]
type History<const N: usize> = [f32; N];
#[cfg(feature = "delay-buffers")]
fn history<const N: usize>() -> History<N> {
    alloc::vec![0.0;N].into_boxed_slice().try_into().unwrap()
}
#[cfg(not(feature = "delay-buffers"))]
fn history<const N: usize>() -> History<N> {
    [0.; N]
}
pub const EQ_Q: f64 = 2.1;

#[derive(Clone, Copy)]
struct Section {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Section {
    const UNITY: Self = Self {
        b: [1., 0., 0.],
        a: [0., 0.],
        z: [0., 0.],
    };
    fn new(b: [f64; 3], a: [f64; 3]) -> Self {
        Self {
            b: b.map(|x| x / a[0]),
            a: [a[1] / a[0], a[2] / a[0]],
            z: [0., 0.],
        }
    }
    fn peak(rate: f64, center: f64, db: i8) -> Self {
        if db == 0 {
            return Self::UNITY;
        }
        let w = 2. * PI * center / rate;
        let alpha = sin(w) / (2. * EQ_Q);
        let a = pow(10., db as f64 / 40.);
        let k = -2. * cos(w);
        Self::new(
            [1. + alpha * a, k, 1. - alpha * a],
            [1. + alpha / a, k, 1. - alpha / a],
        )
    }
    fn butterworth(rate: f64, fc: f64, high: bool) -> Self {
        let w = 2. * PI * fc / rate;
        let k = cos(w);
        let alpha = sin(w) * FRAC_1_SQRT_2;
        let sign = if high { -1. } else { 1. };
        let b = (1. - sign * k) * 0.5;
        Self::new([b, sign * 2. * b, b], [1. + alpha, -2. * k, 1. - alpha])
    }
    #[inline]
    fn tick(&mut self, x: f64) -> f64 {
        let y = x * self.b[0] + self.z[0];
        self.z = [
            self.b[1] * x - self.a[0] * y + self.z[1],
            self.b[2] * x - self.a[1] * y,
        ];
        y
    }
}
#[inline]
fn cascade<const N: usize>(filters: &mut [Section; N], mut x: f64) -> f64 {
    for filter in filters {
        x = filter.tick(x)
    }
    x
}
/// Three discrete buses. The browser uses monitor() to audition them on two speakers.
#[derive(Clone, Copy, Debug, Default)]
pub struct Frame {
    pub left: f32,
    pub right: f32,
    pub sub: f32,
}
impl Frame {
    pub fn monitor(self, solo_sub: bool) -> [f32; 2] {
        if solo_sub {
            [self.sub; 2]
        } else {
            [self.left + self.sub, self.right + self.sub]
        }
    }
}
#[derive(Clone)]
pub struct Processor {
    eq: [[Section; 13]; 2],
    high: [[Section; 2]; 2],
    low: [Section; 2],
    width: f64,
    bass: bool,
    sub_gain: f64,
    delay: History<DELAY_LEN>,
    lag: usize,
    head: usize,
}
impl Processor {
    pub fn new(rate: u32, t: Tuning) -> Option<Self> {
        if !(MIN_RATE..=MAX_RATE).contains(&rate) || !t.valid() {
            return None;
        }
        let rate = rate as f64;
        let fc = CROSSOVERS[t.cutoff as usize] as f64 / 10.;
        let eq = core::array::from_fn(|i| Section::peak(rate, HZ[i] as f64, t.gains[i]));
        let lag = round(rate * (t.delay as f64 * 0.025) / 343.) as usize;
        if lag >= DELAY_LEN {
            return None;
        }
        Some(Self {
            eq: [eq; 2],
            // Two second-order Butterworth sections per path give LR4, 24 dB/octave.
            high: [[Section::butterworth(rate, fc, true); 2]; 2],
            low: [Section::butterworth(rate, fc, false); 2],
            width: t.width as f64 / 100.,
            bass: t.sub_enabled,
            sub_gain: pow(10., t.sub_db as f64 / 20.) * if t.reversed { -1. } else { 1. },
            delay: history(),
            lag,
            head: 0,
        })
    }
    pub fn delay_samples(&self) -> usize {
        self.lag
    }
    #[inline]
    pub fn tick(&mut self, l: f32, r: f32) -> Frame {
        self.tick_inner(l, r, 0.)
    }
    /// Mix a discrete, already band-limited LFE signal into the bass bus.
    /// Shares phase, trim and delay with redirected bass. No playback gain is assumed.
    pub fn tick_with_lfe(&mut self, l: f32, r: f32, lfe: f32) -> Option<Frame> {
        if !self.bass {
            return None;
        }
        Some(self.tick_inner(l, r, if lfe.is_finite() { lfe } else { 0. }))
    }
    fn tick_inner(&mut self, l: f32, r: f32, lfe: f32) -> Frame {
        let clean = |x: f32| if x.is_finite() { x as f64 } else { 0. };
        let l = cascade(&mut self.eq[0], clean(l));
        let r = cascade(&mut self.eq[1], clean(r));
        let mid = (l + r) * 0.5;
        let side = (l - r) * 0.5 * self.width;
        if !self.bass {
            return Frame {
                left: (mid + side) as f32,
                right: (mid - side) as f32,
                sub: 0.,
            };
        }
        self.delay[self.head] = ((cascade(&mut self.low, mid) + lfe as f64) * self.sub_gain) as f32;
        let sub = self.delay[(self.head + DELAY_LEN - self.lag) % DELAY_LEN];
        self.head = (self.head + 1) % DELAY_LEN;
        Frame {
            left: cascade(&mut self.high[0], mid + side) as f32,
            right: cascade(&mut self.high[1], mid - side) as f32,
            sub,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn response(freq: f64, t: Tuning) -> [f64; 3] {
        let mut p = Processor::new(48000, t).unwrap();
        let mut energy = [0.; 3];
        let mut input = 0.;
        for i in 0..48000 {
            let x = sin((2. * PI * freq / 48000.) * (i as f64)) as f32;
            let frame = p.tick(x, x);
            if i >= 24000 {
                input += (x as f64) * (x as f64);
                for (e, v) in
                    energy
                        .iter_mut()
                        .zip([frame.left, frame.sub, frame.monitor(false)[0]])
                {
                    *e += (v as f64) * (v as f64)
                }
            }
        }
        energy.map(|e| libm::sqrt(e / input))
    }
    #[test]
    fn crossover() {
        let t = Tuning {
            sub_enabled: true,
            ..Tuning::FLAT
        };
        let [h, l, total] = response(80., t);
        assert!(
            (h - 0.5).abs() < 0.0001 && (l - 0.5).abs() < 0.0001 && (total - 1.).abs() < 0.0001
        );
        for f in [20., 40., 160., 320., 1000., 12500.] {
            let [hi, lo, sum] = response(f, t);
            assert!((sum - 1.).abs() < 0.0002);
            if f == 20. {
                assert!(hi < 0.004 && lo > 0.996)
            }
            if f == 320. {
                assert!(lo < 0.004 && hi > 0.996)
            }
        }
        assert!(
            response(
                80.,
                Tuning {
                    reversed: true,
                    ..t
                }
            )[2] < 0.0002
        );
        assert!((response(80., Tuning { sub_db: 6, ..t })[1] - 0.99763).abs() < 0.0002);
    }
    #[test]
    fn eq_band_gain() {
        for (i, f) in HZ.iter().enumerate() {
            let mut t = Tuning::FLAT;
            t.gains[i] = 6;
            let measured = response(*f as f64, t)[0];
            assert!(
                (measured - 1.995262).abs() < 0.001,
                "frequency {f} response {measured}"
            );
        }
    }
    #[test]
    fn width_and_polarity() {
        for width in [0, 50, 100, 150] {
            let mut p = Processor::new(
                48000,
                Tuning {
                    width,
                    ..Tuning::FLAT
                },
            )
            .unwrap();
            assert_eq!(p.tick(0.25, 0.25).monitor(false), [0.25, 0.25]);
            let expected = width as f32 / 400.;
            assert_eq!(p.tick(0.25, -0.25).monitor(false), [expected, -expected]);
            assert_eq!(p.tick(f32::NAN, f32::INFINITY).monitor(false), [0., 0.]);
        }
    }
    #[test]
    fn limits_and_delay() {
        assert!(Processor::new(22050, Tuning::FLAT).is_none());
        assert!(Processor::new(
            48000,
            Tuning {
                cutoff: 11,
                ..Tuning::FLAT
            }
        )
        .is_none());
        let t = Tuning {
            sub_enabled: true,
            delay: 140,
            ..Tuning::FLAT
        };
        let mut p = Processor::new(48000, t).unwrap();
        assert_eq!(p.delay_samples(), 490);
        for i in 0..490 {
            let x = if i == 0 { 1. } else { 0. };
            assert_eq!(p.tick(x, x).sub, 0.)
        }
        assert!(p.tick(0., 0.).sub > 0.);
        assert_eq!(Processor::new(192000, t).unwrap().delay_samples(), 1959);
    }
}
