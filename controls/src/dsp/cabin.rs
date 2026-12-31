//! Real-time four-speaker and bass management for stereo PCM. The optional
//! reflected side signal is a stereo effect. It does not reconstruct objects.
use super::{
    cascade,
    dolby::{DapProcessor, DolbyConfig},
    Frame, Processor, Section, Tuning, CROSSOVERS, PI,
};
use libm::{cos, exp, pow, round, sin};
// Time alignment can add 350 cm (~10.2 ms) to the 8 ms rear effect at 192 kHz.
const DELAY_LEN: usize = 4096;
pub const MUSIC_HP_HZ: [u8; 10] = [0, 25, 32, 35, 40, 50, 63, 80, 100, 125];
pub const FIELDS: [&str; 33] = [
    "gain0",
    "gain1",
    "gain2",
    "gain3",
    "dist0",
    "dist1",
    "dist2",
    "dist3",
    "dist4",
    "time_align",
    "balance",
    "fader",
    "seat",
    "space",
    "front_hp",
    "rear_hp",
    "hp_order",
    "lp_order",
    "boost",
    "loudness",
    "leveler",
    "retriever",
    "preamp",
    "source_trim",
    "rear_lag",
    "monitor_db",
    "monitor_mute",
    // Append only. The browser sends the original indices one at a time.
    "pcm_hp",
    "pcm_shape",
    "pcm_slope",
    "pcm_left",
    "pcm_right",
    "speaker_mode",
];
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scene(pub [i16; FIELDS.len()]);
impl Scene {
    pub const FLAT: Self = Self([
        0, 0, 0, 0, 100, 100, 100, 100, 100, 0, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0,
    ]);
    /// Geometric delay relative to the farthest enabled speaker. The native
    /// distance calculator can preview this without enabling the mixer's TA.
    pub fn alignment_cm(self, bass: bool) -> [u16; 5] {
        let mut out = [0; 5];
        let distances = &self.0[4..if bass { 9 } else { 8 }];
        let max = distances.iter().copied().max().unwrap_or(0);
        for (target, cm) in out.iter_mut().zip(distances) {
            *target = max.saturating_sub(*cm) as u16;
        }
        out
    }
    pub fn delays_cm(self, bass: bool) -> [u16; 5] {
        if self.0[9] == 1 {
            self.alignment_cm(bass)
        } else {
            [0; 5]
        }
    }
    fn valid(&self) -> bool {
        let min = [
            -24, -24, -24, -24, 0, 0, 0, 0, 0, 0, -15, -15, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, -12, -4,
            0, -60, 0, 0, 0, 0, 0, 0, 0,
        ];
        let max = [
            10, 10, 10, 10, 350, 350, 350, 350, 350, 1, 15, 15, 4, 2, 10, 10, 1, 1, 6, 3, 2, 2, 0,
            4, 8, 0, 1, 9, 1, 2, 80, 80, 1,
        ];
        (0..self.0.len()).all(|i| (min[i]..=max[i]).contains(&self.0[i]))
    }
}
impl Default for Scene {
    fn default() -> Self {
        Self::FLAT
    }
}

/// WAVE channel order FL, FR, LFE, Ls, Rs.
#[derive(Default, Copy, Clone, Debug, PartialEq)]
pub struct Speakers(pub [f32; 5]);
impl Speakers {
    pub fn stereo_pair(self) -> Frame {
        let [fl, fr, sub, rl, rr] = self.0;
        Frame {
            left: (fl + rl) * 0.5,
            right: (fr + rr) * 0.5,
            sub,
        }
    }
    pub fn monitor(self, solo: bool) -> [f32; 2] {
        self.stereo_pair().monitor(solo)
    }
    pub fn blend(self, other: Self, w: f32) -> Self {
        Self(core::array::from_fn(|i| {
            self.0[i] + (other.0[i] - self.0[i]) * w
        }))
    }
}
fn split(rate: f64, hz: f64, high: bool, fourth: bool, butter: bool) -> [Section; 2] {
    if fourth && !butter {
        return [Section::butterworth(rate, hz, high); 2];
    }
    // Butterworth corners are -3 dB per bus. Linkwitz-Riley corners are
    // -6 dB and sum flat for matched slopes and a coherent mono source.
    let w = 2. * PI * hz / rate;
    let c = cos(w);
    let sign = if high { -1. } else { 1. };
    let b = (1. - sign * c) * 0.5;
    let pair = |damping: f64| {
        let alpha = sin(w) * damping;
        Section::new([b, sign * 2. * b, b], [1. + alpha, -2. * c, 1. - alpha])
    };
    if fourth {
        [pair(cos(PI / 8.)), pair(cos(3. * PI / 8.))]
    } else if butter {
        [Section::butterworth(rate, hz, high), Section::UNITY]
    } else {
        [pair(1.), Section::UNITY]
    }
}
pub fn gain(db: i16) -> f32 {
    pow(10., f64::from(db) / 20.) as f32
}
fn tilt(pan: i16) -> [f32; 2] {
    let quieter = 1. - f32::from(pan.abs()) / 15.;
    if pan >= 0 {
        [quieter, 1.]
    } else {
        [1., quieter]
    }
}
pub struct Mixer {
    stereo: Processor,
    high: [[Section; 2]; 4],
    trim: [f32; 4],
    input: f32,
    pub output_gain: f32,
    pub dolby: DolbyConfig,
    dap: DapProcessor,
    music_hp: Option<(u8, bool, bool)>,
    rate: u32,
    tone: [[Section; 2]; 2],
    delay: [super::History<DELAY_LEN>; 5],
    lag: [usize; 5],
    time: usize,
    side: super::History<DELAY_LEN>,
    reflection: usize,
    reflection_gain: f32,
    strength: f32,
    detector: f32,
    release: f32,
    attack: f32,
}
impl Mixer {
    pub fn new(rate: u32, t: Tuning, scene: Scene) -> Option<Self> {
        Self::new_with_dolby(rate, t, scene, DolbyConfig::default())
    }
    pub fn new_with_dolby(rate: u32, t: Tuning, scene: Scene, dolby: DolbyConfig) -> Option<Self> {
        if !scene.valid() || !dolby.valid() {
            return None;
        }
        let rate_u32 = rate;
        let [fl, fr, rl, rr, _, _, _, _, _, ta, bal, fade, seat, space, front, rear, hp, lp, boost, loud, leveler, detail, pre, src, rear_ms, volume, muted, cut, shape, slope, dl, dr, network] =
            scene.0;
        let butter = network == 0 && shape == 1;
        let fourth = |order| {
            if network != 0 || slope == 0 {
                order == 1
            } else {
                slope == 2
            }
        };
        // The stereo input trim is for full-range outputs only. Never pre-cut
        // the signal feeding a real subwoofer or another speaker high-pass.
        let music_hp = (network == 0 && cut > 0 && !t.sub_enabled && front < 2 && rear < 2)
            .then(|| (MUSIC_HP_HZ[cut as usize], butter, fourth(1)));
        let dap = DapProcessor::with_music_hp(rate, dolby, music_hp)?;
        let mut stereo = Processor::new(rate, t)?;
        // Preserve full-range left and right until the independently configured
        // front/rear filters. The sub bus is generated exactly once.
        stereo.high = [[Section::UNITY; 2]; 2];
        let rate = f64::from(rate);
        let fc = f64::from(CROSSOVERS[t.cutoff as usize]) / 10.;
        stereo.low = split(rate, fc, false, fourth(lp), butter);
        if !fourth(lp) {
            stereo.sub_gain *= -1.;
        }
        let pair = |index: i16| {
            let freq = match index {
                0 if t.sub_enabled => fc,
                0 | 1 => return [Section::UNITY; 2],
                n => f64::from(CROSSOVERS[n as usize]) / 10.,
            };
            split(rate, freq, true, fourth(hp), butter)
        };
        let front = pair(front);
        let rear = pair(rear);
        let mut lag = scene
            .delays_cm(t.sub_enabled)
            .map(|cm| round(rate * f64::from(cm) / 34300.) as usize);
        if ta == 0 && network == 0 {
            for (samples, tenths) in lag.iter_mut().zip([dl, dr, dl, dr]) {
                *samples = round(rate * f64::from(tenths) / 10000.) as usize;
            }
        }
        for samples in &mut lag[2..4] {
            *samples += round(rate * f64::from(rear_ms) / 1000.) as usize;
        }
        if lag.iter().any(|n| *n >= DELAY_LEN) {
            return None;
        }
        let [l, r] = tilt(bal);
        let [f, b] = tilt(fade);
        let focus = match seat {
            1 => [1., 0.8, 0.7, 0.6],
            2 => [0.8, 1., 0.6, 0.7],
            3 => [1., 1., 0.65, 0.65],
            _ => [1.; 4],
        };
        let weight = [l * f, r * f, l * b, r * b];
        let trim = core::array::from_fn(|i| weight[i] * focus[i] * gain([fl, fr, rl, rr][i]));
        let reflection = round(rate * [0., 0.004, 0.009][space as usize]) as usize;
        let tone = [
            Section::peak(rate, 84., (boost + loud) as i8),
            Section::peak(rate, 7200., (detail * 2 + loud) as i8),
        ];
        Some(Self {
            stereo,
            high: [front, front, rear, rear],
            input: gain(pre + src),
            output_gain: if muted == 1 { 0. } else { gain(volume) },
            dolby,
            dap,
            music_hp,
            rate: rate_u32,
            tone: [tone; 2],
            trim,
            delay: core::array::from_fn(|_| super::history()),
            lag,
            time: 0,
            side: super::history(),
            reflection,
            reflection_gain: [0., 0.13, 0.28][space as usize],
            strength: [0., 0.38, 0.68][leveler as usize],
            detector: 0.,
            release: exp(-1. / (rate * 0.35)) as f32,
            attack: exp(-1. / (rate * 0.005)) as f32,
        })
    }
    /// Update the active Dolby Atmos DSP configuration on this mixer without reallocating.
    pub fn set_dolby(&mut self, dolby: DolbyConfig) -> bool {
        let Some(dap) = DapProcessor::with_music_hp(self.rate, dolby, self.music_hp) else {
            return false;
        };
        self.dolby = dolby;
        self.dap = dap;
        true
    }
    pub fn delay_samples(&self) -> usize {
        self.stereo.delay_samples() + self.lag[4]
    }
    pub fn tick(&mut self, left: f32, right: f32) -> Speakers {
        self.tick_with_lfe(left, right, 0.)
    }
    /// Accept a separate, already band-limited LFE feed. Its trim and
    /// timing match the redirected bass. With the sub disabled it is muted.
    pub fn tick_with_lfe(&mut self, left: f32, right: f32, lfe: f32) -> Speakers {
        let [mut l, mut r] = [left, right].map(|v| if v.is_finite() { v * self.input } else { 0. });
        if self.dolby.is_active() || self.music_hp.is_some() {
            [l, r] = self.dap.tick(l, r);
        }
        if self.strength > 0. {
            let peak = l.abs().max(r.abs());
            let coeff = if peak > self.detector {
                self.attack
            } else {
                self.release
            };
            self.detector = coeff * self.detector + (1. - coeff) * peak;
            let multiplier = 1. / (1. + self.strength * (self.detector * 8. - 1.).max(0.));
            l *= multiplier;
            r *= multiplier;
        }
        let l = cascade(&mut self.tone[0], l as f64) as f32;
        let r = cascade(&mut self.tone[1], r as f64) as f32;
        let Frame { left, right, sub } = self.stereo.tick_inner(
            l,
            r,
            if lfe.is_finite() {
                lfe * self.input
            } else {
                0.
            },
        );
        self.side[self.time] = (left - right) * 0.5;
        let side =
            self.side[(self.time + DELAY_LEN - self.reflection) % DELAY_LEN] * self.reflection_gain;
        let raw = [left, right, left + side, right - side];
        let mut out = [0.; 5];
        for i in 0..5 {
            let v = if i == 4 {
                sub
            } else {
                cascade(&mut self.high[i], f64::from(raw[i])) as f32 * self.trim[i]
            };
            self.delay[i][self.time] = v;
            out[i] = self.delay[i][(self.time + DELAY_LEN - self.lag[i]) % DELAY_LEN];
        }
        self.time = (self.time + 1) % DELAY_LEN;
        Speakers([out[0], out[1], out[4], out[2], out[3]].map(|v| v * self.output_gain))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_match_stereo_and_sub() {
        for bass in [false, true] {
            let t = Tuning {
                sub_enabled: bass,
                ..Tuning::FLAT
            };
            let mut a = Processor::new(48000, t).unwrap();
            let mut b = Mixer::new(48000, t, Scene::default()).unwrap();
            for i in 0..2048 {
                let x = (i % 199) as f32 / 128. - 0.5;
                let f = a.tick(x, x * 0.25);
                let actual = b.tick(x, x * 0.25).stereo_pair();
                for (a, b) in [
                    (f.left, actual.left),
                    (f.right, actual.right),
                    (f.sub, actual.sub),
                ] {
                    assert!((a - b).abs() < 1e-6);
                }
            }
        }
    }
    #[test]
    fn crossover_routes_the_selected_curve_to_both_buses_once() {
        let t = Tuning {
            sub_enabled: true,
            ..Tuning::FLAT
        };
        for shape in [0, 1] {
            for slope in [1, 2] {
                let mut scene = Scene::FLAT;
                // A stored stereo HP must never strip bass from the LFE bus.
                scene.0[27..30].copy_from_slice(&[9, shape, slope]);
                let mut m = Mixer::new(48000, t, scene).unwrap();
                let mut energy = [0.; 3];
                for i in 0..12000 {
                    let x = sin(2. * PI * 80. * f64::from(i) / 48000.) as f32;
                    let [l, r, sub, rl, rr] = m.tick(x, x).0;
                    assert_eq!([l, r], [rl, rr]);
                    if i >= 6000 {
                        for (e, v) in energy.iter_mut().zip([l, sub, l + sub]) {
                            *e += f64::from(v * v);
                        }
                    }
                }
                let corner = if shape == 0 {
                    0.5
                } else {
                    core::f64::consts::FRAC_1_SQRT_2
                };
                for (e, target) in energy.into_iter().zip([corner, corner, corner * 2.]) {
                    assert!((libm::sqrt(e / 3000.) - target).abs() < 0.0002);
                }
            }
        }
    }
    #[test]
    fn music_filters_and_delays_follow_output_and_alignment_locks() {
        let mut scene = Scene::FLAT;
        scene.0[30..32].copy_from_slice(&[15, 30]);
        let mut m = Mixer::new(48000, Tuning::FLAT, scene).unwrap();
        for i in 0..200 {
            let x = if i == 0 { 0.5 } else { 0. };
            let l = if i == 72 { 0.5 } else { 0. };
            let r = if i == 144 { 0.5 } else { 0. };
            assert_eq!(m.tick(x, x).0, [l, r, 0., l, r]);
        }
        scene.0[9] = 1;
        assert_eq!(Mixer::new(48000, Tuning::FLAT, scene).unwrap().lag, [0; 5]);
        scene.0[9] = 0;
        scene.0[27] = 7;
        scene.0[32] = 1;
        let mut m = Mixer::new(48000, Tuning::FLAT, scene).unwrap();
        assert_eq!(m.tick(0.25, 0.5).0, [0.25, 0.5, 0., 0.25, 0.5]);
        scene.0[32] = 0;
        let mut m = Mixer::new(48000, Tuning::FLAT, scene).unwrap();
        for _ in 0..12000 {
            m.tick(0.25, 0.5);
        }
        assert!(m.tick(0.25, 0.5).0.iter().all(|x| x.abs() < 1e-5));
        scene.0[30] = 81;
        assert!(Mixer::new(48000, Tuning::FLAT, scene).is_none());
    }
    #[test]
    fn distance_preview_is_independent_of_playback_alignment() {
        let mut scene = Scene::default();
        scene.0[4..9].copy_from_slice(&[100, 150, 75, 250, 350]);
        assert_eq!(scene.alignment_cm(false), [150, 100, 175, 0, 0]);
        assert_eq!(scene.alignment_cm(true), [250, 200, 275, 100, 0]);
        assert_eq!(scene.delays_cm(true), [0; 5]);
        scene.0[9] = 1;
        assert_eq!(scene.delays_cm(true), scene.alignment_cm(true));
        assert_eq!(scene.delays_cm(false), scene.alignment_cm(false));
    }
    #[test]
    fn isolated_speaker_and_distance() {
        let mut s = Scene::default();
        s.0[10] = -15;
        s.0[11] = 15;
        s.0[6] = 0;
        s.0[4] = 343;
        s.0[9] = 1;
        let mut p = Mixer::new(48000, Tuning::FLAT, s).unwrap();
        assert_eq!(p.tick(1., 1.).0, [0.; 5]);
        for _ in 1..480 {
            assert_eq!(p.tick(0., 0.).0, [0.; 5])
        }
        assert_eq!(p.tick(0., 0.).0, [0., 0., 0., 1., 0.]);
        s.0[4] = 351;
        assert!(Mixer::new(48000, Tuning::FLAT, s).is_none());
    }
    #[test]
    fn media_volume_and_mute_cover_the_lfe_too() {
        let mut s = Scene::default();
        let t = Tuning {
            sub_enabled: true,
            ..Tuning::FLAT
        };
        s.0[25] = -6;
        let mut m = Mixer::new(48000, t, s).unwrap();
        assert!((m.tick_with_lfe(0., 0., 1.).0[2] - 0.5011872).abs() < 0.0001);
        s.0[26] = 1;
        let mut m = Mixer::new(48000, t, s).unwrap();
        assert_eq!(m.tick_with_lfe(0.9, -0.4, 0.2).0, [0.; 5]);
        s.0[25] = 1;
        assert!(Mixer::new(48000, t, s).is_none());
    }
    #[test]
    fn rear_delay_moves_only_the_rear_pair() {
        let mut scene = Scene::default();
        scene.0[24] = 7;
        let mut m = Mixer::new(48000, Tuning::FLAT, scene).unwrap();
        assert_eq!(m.tick(0.7, 0.3).0, [0.7, 0.3, 0., 0., 0.]);
        for _ in 1..336 {
            assert_eq!(m.tick(0., 0.).0, [0.; 5]);
        }
        assert_eq!(m.tick(0., 0.).0, [0., 0., 0., 0.7, 0.3]);
        scene.0[24] = 9;
        assert!(Mixer::new(48000, Tuning::FLAT, scene).is_none());
    }
    #[test]
    fn rear_ambience_preserves_mono() {
        let mut s = Scene::default();
        s.0[13] = 2;
        let mut p = Mixer::new(48000, Tuning::FLAT, s).unwrap();
        let mut q = Mixer::new(48000, Tuning::FLAT, s).unwrap();
        for i in 0..480 {
            let n = if i == 0 { 1. } else { 0. };
            let plain = p.tick(n, n);
            assert_eq!(plain.0, [n, n, 0., n, n]);
            let r = q.tick(n, -n);
            if i == 432 {
                assert_eq!(r.0, [0., 0., 0., 0.28, -0.28])
            }
        }
    }
    #[test]
    fn mixer_dolby_is_disabled_by_default_and_active_when_enabled() {
        use super::super::dolby::DolbyProfile;
        let default_m = Mixer::new(48000, Tuning::FLAT, Scene::default()).unwrap();
        assert_eq!(default_m.dolby, DolbyConfig::OFF);

        let mut plain = Mixer::new(48000, Tuning::FLAT, Scene::default()).unwrap();
        let mut dolby = Mixer::new_with_dolby(
            48000,
            Tuning::FLAT,
            Scene::default(),
            DolbyConfig {
                enabled: true,
                profile: DolbyProfile::Voice,
                dialogue: 3,
                ..DolbyConfig::OFF
            },
        )
        .unwrap();
        let mut e_plain = 0.0f64;
        let mut e_dolby = 0.0f64;
        for i in 0..48000 {
            let x = (sin(2.0 * PI * 2200.0 * (i as f64) / 48000.0) as f32) * 0.05;
            let a = plain.tick(x, x).0[0] as f64;
            let b = dolby.tick(x, x).0[0] as f64;
            if i >= 24000 {
                e_plain += a * a;
                e_dolby += b * b;
            }
        }
        assert!(e_dolby > e_plain * 3.0);
    }
}
