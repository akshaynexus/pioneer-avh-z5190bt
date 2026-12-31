//! Allocation-free `#![no_std]` Evolution X Dolby Atmos / DAX3 DSP engine.
//!
//! Includes:
//! - Verified Evolution X `hardware_dolby` (`dax-default.xml` / `dax-default-spatializer.xml`)
//!   20-band frequency grid and Q4 (`1/16 dB`) Intelligent Equalizer (IEQ) spectral targets for
//!   `ieq_balanced` (Open), `ieq_detailed` (Focused), and `ieq_warm` (Rich).
//! - Deterministic hardware DSP composer (`compose_hardware_dsp`) mapping Dolby Atmos profiles,
//!   IEQ, Dialogue Enhancer, Volume Leveler, and Virtualizer onto the Pioneer AVH-Z5190BT
//!   13-band even-dB GEQ and tone registers. Bass Enhancer runs once in the PCM path.
//! - Real-time stereo `DapProcessor` (zero heap allocations, `f64` biquad coefficients and state)
//!   implementing IEQ differential shaping, Mid-channel Dialogue Enhancer, Bass Enhancer +
//!   Virtual Bass harmonic synthesis (H2 = -2 dB, H3 = -9 dB), frequency-selective Surround
//!   Virtualizer (<200 Hz bass-mono, >200 Hz M/S widening + all-pass decorrelation), RMS-target
//!   Volume Leveler (-16 dBFS with +1..+4 dB `volmax-boost` cap), and Regulator soft-knee limiter
//!   (-12 dBFS knee, -0.3 dBFS hard ceiling).

use super::{MAX_RATE, MIN_RATE};
use crate::HZ;
use core::f64::consts::{FRAC_1_SQRT_2, PI};
use libm::{cos, exp, log, log10, pow, round, sin, sqrt, tanh};

/// Evolution X `hardware_dolby` (`dax-default.xml`) 20-band 48 kHz frequency grid in Hz.
pub const IEQ_FREQS_HZ: [u16; 20] = [
    47, 141, 234, 328, 469, 656, 844, 1031, 1313, 1688, 2250, 3000, 3750, 4688, 5813, 7125, 9000,
    11250, 13875, 19688,
];

/// Evolution X `ieq_balanced` (Open) spectral target in Q4 (`1/16 dB`) units.
pub const IEQ_BALANCED_Q4: [i16; 20] = [
    157, 167, 218, 218, 203, 188, 192, 192, 205, 213, 218, 209, 193, 159, 134, 97, 71, 22, -90,
    -283,
];

/// Evolution X `ieq_detailed` (Focused) spectral target in Q4 (`1/16 dB`) units.
pub const IEQ_DETAILED_Q4: [i16; 20] = [
    150, 142, 188, 216, 189, 195, 202, 199, 210, 225, 230, 236, 235, 235, 214, 165, 112, 49, -24,
    -217,
];

/// Evolution X `ieq_warm` (Rich) spectral target in Q4 (`1/16 dB`) units.
pub const IEQ_WARM_Q4: [i16; 20] = [
    114, 146, 183, 169, 170, 128, 103, 90, 98, 126, 127, 140, 96, 85, 80, 66, 38, -32, -132, -275,
];

/// Neutral pink-weighted reference spectral envelope in Q4 (`1/16 dB`) units used to extract
/// level-matched differential IEQ voicing curves without introducing artificial HF attenuation.
const IEQ_PINK_REF_Q4: [i16; 20] = [
    145, 158, 194, 196, 186, 184, 184, 184, 188, 192, 194, 188, 175, 150, 126, 94, 66, 16, -94,
    -278,
];

/// Evolution X DAX3 Virtual Bass harmonic sub-gains in Q4 (`1/16 dB`) units.
pub const VIRTUAL_BASS_H2_Q4: i16 = -32; // -2.0 dB
pub const VIRTUAL_BASS_H3_Q4: i16 = -144; // -9.0 dB
pub const VIRTUAL_BASS_H4_Q4: i16 = -192; // -12.0 dB

/// Match the receiver's Linux PCM bass tuning in linux-dap/avh_dap_dsp.c.
pub const VIRTUAL_BASS_SRC_LOW_HZ: f64 = 40.0;
pub const VIRTUAL_BASS_SRC_HIGH_HZ: f64 = 120.0;
pub const VIRTUAL_BASS_MIX_LOW_HZ: f64 = 85.0;
pub const VIRTUAL_BASS_MIX_HIGH_HZ: f64 = 360.0;

/// Dialogue Enhancer center frequency and Q factor.
pub const DIALOGUE_CENTER_HZ: f64 = 2200.0;
pub const DIALOGUE_Q: f64 = 0.85;

/// Surround Virtualizer bass-mono / M-S split frequency (Hz).
pub const VIRTUALIZER_SPLIT_HZ: f64 = 200.0;

/// Volume Leveler RMS target in dBFS.
pub const LEVELER_TARGET_DBFS: f64 = -16.0;

/// Regulator soft-knee threshold and hard ceiling in dBFS.
pub const REGULATOR_KNEE_DBFS: f64 = -12.0;
pub const REGULATOR_CEILING_DBFS: f64 = -0.3;

/// Eight octave-spaced IEQ filter bank centers (Hz) spanning the 20-band Evolution X grid.
const IEQ_BANK_HZ: [f64; 8] = [63.0, 160.0, 328.0, 750.0, 1500.0, 3000.0, 6000.0, 12000.0];
const IEQ_BANK_Q: f64 = 1.4;

/// Evolution X Dolby Atmos listening profiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DolbyProfile {
    #[default]
    Off,
    Dynamic,
    Movie,
    Music,
    Voice,
    Custom,
}

impl DolbyProfile {
    pub const fn from_index(index: i16) -> Self {
        match index {
            1 => Self::Dynamic,
            2 => Self::Movie,
            3 => Self::Music,
            4 => Self::Voice,
            5 => Self::Custom,
            _ => Self::Off,
        }
    }

    pub const fn as_index(self) -> u8 {
        match self {
            Self::Off => 0,
            Self::Dynamic => 1,
            Self::Movie => 2,
            Self::Music => 3,
            Self::Voice => 4,
            Self::Custom => 5,
        }
    }

    /// Profile `volmax-boost` cap in dB (+1..+4 dB when active).
    pub const fn volmax_boost_db(self) -> f64 {
        match self {
            Self::Off => 0.0,
            Self::Dynamic => 3.0,
            Self::Movie => 3.5,
            Self::Music => 1.5,
            Self::Voice => 4.0,
            Self::Custom => 2.5,
        }
    }

    /// Profile IEQ scaling weight (`ieq-amount` normalized to 0.0..=1.0).
    pub const fn ieq_amount(self) -> f64 {
        match self {
            Self::Off => 0.0,
            Self::Dynamic => 0.75,
            Self::Movie => 0.85,
            Self::Music => 0.70,
            Self::Voice => 0.80,
            Self::Custom => 0.85,
        }
    }

    /// Profile base spectral contour mapped onto the Pioneer 13-band GEQ (dB).
    const fn base_13band_db(self) -> [f64; 13] {
        // [50, 80, 125, 200, 315, 500, 800, 1250, 2000, 3150, 5000, 8000, 12500] Hz
        match self {
            Self::Off | Self::Custom => [0.0; 13],
            Self::Dynamic => [
                2.0, 2.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 2.0, 1.0,
            ],
            Self::Movie => [
                2.0, 2.0, 1.5, 1.0, 0.0, -1.0, 0.0, 1.0, 2.0, 2.0, 1.0, 2.0, 2.0,
            ],
            Self::Music => [
                2.0, 2.0, 2.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0,
            ],
            Self::Voice => [
                -4.0, -3.0, -2.0, -1.0, 0.0, 1.0, 2.0, 3.0, 4.0, 4.0, 2.0, 0.0, -1.0,
            ],
        }
    }
}

/// Evolution X Intelligent Equalizer (IEQ) preset selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DolbyIeq {
    #[default]
    Off,
    Detailed,
    Balanced,
    Warm,
}

impl DolbyIeq {
    pub const fn from_index(index: i16) -> Self {
        match index {
            1 => Self::Detailed,
            2 => Self::Balanced,
            3 => Self::Warm,
            _ => Self::Off,
        }
    }

    pub const fn as_index(self) -> u8 {
        match self {
            Self::Off => 0,
            Self::Detailed => 1,
            Self::Balanced => 2,
            Self::Warm => 3,
        }
    }

    /// Raw Q4 (`1/16 dB`) 20-band Evolution X spectral target table.
    pub const fn targets_q4(self) -> Option<&'static [i16; 20]> {
        match self {
            Self::Off => None,
            Self::Detailed => Some(&IEQ_DETAILED_Q4),
            Self::Balanced => Some(&IEQ_BALANCED_Q4),
            Self::Warm => Some(&IEQ_WARM_Q4),
        }
    }

    /// Compute the 20-band differential voicing curve in dB derived from the Evolution X Q4 table.
    pub fn differential_db(self) -> [f64; 20] {
        let Some(target) = self.targets_q4() else {
            return [0.0; 20];
        };
        // Level-match over core bands 0..16 (47..7125 Hz) against the neutral reference envelope.
        let mut target_sum = 0.0;
        let mut ref_sum = 0.0;
        let mut i = 0;
        while i < 16 {
            target_sum += target[i] as f64;
            ref_sum += IEQ_PINK_REF_Q4[i] as f64;
            i += 1;
        }
        let level_offset = (target_sum - ref_sum) / 16.0;

        let mut out = [0.0; 20];
        let mut idx = 0;
        while idx < 20 {
            let mut db = ((target[idx] as f64 - IEQ_PINK_REF_Q4[idx] as f64) - level_offset) / 16.0;
            if matches!(self, Self::Warm) {
                // Tame sub-bass bloat (47-141 Hz), preserve smooth upper-bass/lower-mid warmth
                // (+1.0..+2.0 dB across 125-315 Hz), and apply gentle HF softening (-1.0..-2.5 dB
                // across 5k-12.5k Hz) so Warm sounds balanced rather than boomy in-cabin.
                db = match idx {
                    0 => (db * 0.15).clamp(-0.5, 0.25),
                    1 => (db * 0.55).clamp(0.8, 1.4),
                    2 => (db * 0.72).clamp(1.2, 1.9),
                    3 => db.clamp(1.0, 1.6),
                    4 => (db * 0.55).clamp(0.6, 1.2),
                    5..=12 => (db * 0.45).clamp(-1.5, 0.2),
                    13 => -1.0,
                    14 => -1.4,
                    15 => -1.8,
                    16 => -2.1,
                    17 => -2.4,
                    _ => -2.5,
                };
            }
            out[idx] = db.clamp(-4.5, 4.5);
            idx += 1;
        }
        out
    }
}

/// Complete Evolution X Dolby Atmos / DAX3 configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DolbyConfig {
    pub enabled: bool,
    pub profile: DolbyProfile,
    pub ieq: DolbyIeq,
    /// Dialogue Enhancer strength: `0` (Off) through `3` (+6 dB at 2.2 kHz).
    pub dialogue: u8,
    /// Bass Enhancer + Virtual Bass harmonic synthesizer toggle.
    pub bass_enhancer: bool,
    /// Volume Leveler (RMS target AGC) toggle.
    pub volume_leveler: bool,
    /// Surround Virtualizer strength: `0` (Off), `1` (Standard), `2` (Wide).
    pub virtualizer: u8,
}

impl Default for DolbyConfig {
    fn default() -> Self {
        Self::OFF
    }
}

impl DolbyConfig {
    pub const OFF: Self = Self {
        enabled: false,
        profile: DolbyProfile::Off,
        ieq: DolbyIeq::Off,
        dialogue: 0,
        bass_enhancer: false,
        volume_leveler: false,
        virtualizer: 0,
    };

    /// Evolution X default tuning preset for each Dolby Atmos profile.
    /// Bass Enhancer always defaults to `false` so enabling Dolby or switching profiles
    /// never force-enables hardware bass boost.
    pub const fn for_profile(profile: DolbyProfile) -> Self {
        match profile {
            DolbyProfile::Off => Self::OFF,
            DolbyProfile::Dynamic => Self {
                enabled: true,
                profile,
                ieq: DolbyIeq::Balanced,
                dialogue: 1,
                bass_enhancer: false,
                volume_leveler: true,
                virtualizer: 1,
            },
            DolbyProfile::Movie => Self {
                enabled: true,
                profile,
                ieq: DolbyIeq::Balanced,
                dialogue: 2,
                bass_enhancer: false,
                volume_leveler: true,
                virtualizer: 2,
            },
            DolbyProfile::Music => Self {
                enabled: true,
                profile,
                ieq: DolbyIeq::Balanced,
                dialogue: 0,
                bass_enhancer: false,
                volume_leveler: false,
                virtualizer: 1,
            },
            DolbyProfile::Voice => Self {
                enabled: true,
                profile,
                ieq: DolbyIeq::Detailed,
                dialogue: 3,
                bass_enhancer: false,
                volume_leveler: true,
                virtualizer: 0,
            },
            DolbyProfile::Custom => Self {
                enabled: true,
                profile,
                ieq: DolbyIeq::Off,
                dialogue: 0,
                bass_enhancer: false,
                volume_leveler: false,
                virtualizer: 0,
            },
        }
    }

    pub const fn valid(&self) -> bool {
        self.dialogue <= 3 && self.virtualizer <= 2
    }

    pub const fn is_active(&self) -> bool {
        self.enabled && !matches!(self.profile, DolbyProfile::Off)
    }

    /// Dialogue Enhancer peaking gain at 2.2 kHz in dB (`0.0..=6.0`).
    pub const fn dialogue_boost_db(&self) -> f64 {
        if !self.is_active() {
            return 0.0;
        }
        let d = if self.dialogue > 3 { 3 } else { self.dialogue };
        (d as f64) * 2.0
    }

    /// Broadband Center (`FC`) clarity lift in linear gain for multichannel Atmos renders.
    pub fn center_dialogue_gain(&self) -> f32 {
        if !self.is_active() {
            return 1.0;
        }
        let d = self.dialogue.min(3) as f64;
        let profile_lift = match self.profile {
            DolbyProfile::Voice => 1.5,
            DolbyProfile::Movie => 1.0,
            DolbyProfile::Dynamic => 0.5,
            _ => 0.0,
        };
        let db = (d * 0.75 + profile_lift).min(3.5);
        pow(10.0, db / 20.0) as f32
    }

    /// Surround Boost in dB applied to discrete `Ls`/`Rs` channels in multichannel renders.
    pub const fn surround_boost_db(&self) -> f64 {
        if !self.is_active() {
            return 0.0;
        }
        let v = if self.virtualizer > 2 {
            2
        } else {
            self.virtualizer
        } as f64;
        let base = match self.profile {
            DolbyProfile::Off | DolbyProfile::Voice => 0.0,
            DolbyProfile::Dynamic => 1.5,
            DolbyProfile::Movie => 2.5,
            DolbyProfile::Music => 1.0,
            DolbyProfile::Custom => 0.0,
        };
        let extra = match self.profile {
            DolbyProfile::Voice => 0.0,
            DolbyProfile::Custom => v * 1.5,
            _ => v * 0.75,
        };
        let total = base + extra;
        if total > 4.0 {
            4.0
        } else {
            total
        }
    }

    /// Linear Surround Boost gain for discrete `Ls`/`Rs` channels.
    pub fn surround_boost_gain(&self) -> f32 {
        pow(10.0, self.surround_boost_db() / 20.0) as f32
    }

    /// Linear Height Boost gain for discrete `TFL`/`TFR`/`TBL`/`TBR` channels in 5.1.4 renders.
    pub fn height_boost_gain(&self) -> f32 {
        let db = (self.surround_boost_db() * 1.15).min(4.5);
        pow(10.0, db / 20.0) as f32
    }
}

/// Target hardware DSP register state for the Pioneer AVH-Z5190BT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HardwareDspTarget {
    /// 13-band GEQ gains at Pioneer `HZ` centers; every band is an even integer in `-12..=+12` dB.
    pub bands: [i8; 13],
    /// Whether Dolby Atmos is actively driving the 13-band GEQ.
    pub apply_bands: bool,
    /// Reserved for API compatibility. Zero means no preset gain. Preserve manual Bass Boost.
    pub bass_boost: u8,
    /// Reserved for API compatibility. Zero means no preset gain. Preserve manual Loudness.
    pub loudness: u8,
    /// Pioneer Automatic Level Control (ALC) register (`0..=2`).
    pub leveler: u8,
    /// Pioneer Advanced Sound Retriever register (`0..=2`).
    pub retriever: u8,
}

fn clamp_even_db(db: f64) -> i8 {
    let stepped = (round(db / 2.0) as i32) * 2;
    stepped.clamp(-12, 12) as i8
}

/// Log-frequency linear interpolation of a 20-band curve defined on `IEQ_FREQS_HZ`.
fn sample_20band_log(curve: &[f64; 20], hz: f64) -> f64 {
    if hz <= IEQ_FREQS_HZ[0] as f64 {
        return curve[0];
    }
    if hz >= IEQ_FREQS_HZ[19] as f64 {
        return curve[19];
    }
    let log_f = log(hz);
    let mut i = 0;
    while i < 19 {
        let f0 = IEQ_FREQS_HZ[i] as f64;
        let f1 = IEQ_FREQS_HZ[i + 1] as f64;
        if hz <= f1 {
            let t = (log_f - log(f0)) / (log(f1) - log(f0));
            return curve[i] + (curve[i + 1] - curve[i]) * t;
        }
        i += 1;
    }
    curve[19]
}

/// Map Evolution X Dolby Atmos settings onto Pioneer AVH-Z5190BT hardware DSP registers.
///
/// On `DolbyProfile::Custom`, bounded IEQ, dialogue and virtualizer offsets are added to
/// `base_bands` before rounding to even dB steps. The PCM bass toggle never changes the
/// hardware EQ, Bass Boost or Loudness.
pub fn compose_hardware_dsp(cfg: DolbyConfig, base_bands: [i8; 13]) -> HardwareDspTarget {
    let clamped_base = core::array::from_fn(|i| clamp_even_db(base_bands[i] as f64));
    if !cfg.is_active() {
        return HardwareDspTarget {
            bands: clamped_base,
            apply_bands: false,
            bass_boost: 0,
            loudness: 0,
            leveler: 0,
            retriever: 0,
        };
    }

    let ieq_diff = cfg.ieq.differential_db();
    let ieq_weight = cfg.profile.ieq_amount();
    let dialogue_db = cfg.dialogue_boost_db();
    let profile_base = cfg.profile.base_13band_db();

    let mut bands = [0i8; 13];
    for (i, &freq) in HZ.iter().enumerate() {
        let f = freq as f64;
        let start = if matches!(cfg.profile, DolbyProfile::Custom) {
            clamped_base[i] as f64
        } else {
            profile_base[i]
        };

        // Resampled Evolution X IEQ differential offset (bounded on Custom so user GEQ stays intact).
        let mut ieq_off = sample_20band_log(&ieq_diff, f) * ieq_weight;
        if matches!(cfg.profile, DolbyProfile::Custom) {
            ieq_off = ieq_off.clamp(-4.0, 4.0);
        }

        // Dialogue Enhancer bell centered at 2.2 kHz (Q = 0.85) in log-frequency space.
        let oct_dist = log(f / DIALOGUE_CENTER_HZ) / log(2.0);
        let dialog_off = if dialogue_db > 0.0 {
            dialogue_db * exp(-0.5 * (oct_dist / 0.72) * (oct_dist / 0.72))
        } else {
            0.0
        };

        // Surround Virtualizer upper-mid/air soundstage contour (1.25k-12.5k Hz).
        let virt_scale = if matches!(cfg.ieq, DolbyIeq::Warm) {
            0.35
        } else {
            1.0
        };
        let virt_off = match cfg.virtualizer {
            1 => match freq {
                2000 | 3150 => 0.6 * virt_scale,
                5000 => 1.0 * virt_scale,
                8000 | 12500 => 1.2 * virt_scale,
                _ => 0.0,
            },
            2 => match freq {
                1250 => 0.8 * virt_scale,
                2000 | 3150 => 1.2 * virt_scale,
                5000 => 1.5 * virt_scale,
                8000 | 12500 => 1.8 * virt_scale,
                _ => 0.0,
            },
            _ => 0.0,
        };

        let total = if matches!(cfg.profile, DolbyProfile::Custom) {
            let combined_offset = (ieq_off + dialog_off + virt_off).clamp(-6.0, 6.0);
            start + combined_offset
        } else {
            start + ieq_off + dialog_off + virt_off
        };
        bands[i] = clamp_even_db(total);
    }

    let leveler = if !cfg.volume_leveler {
        0
    } else {
        match cfg.profile {
            DolbyProfile::Off => 0,
            DolbyProfile::Movie | DolbyProfile::Voice => 2,
            DolbyProfile::Dynamic | DolbyProfile::Music | DolbyProfile::Custom => 1,
        }
    };

    let mut retriever: u8 = match cfg.profile {
        DolbyProfile::Off | DolbyProfile::Voice => 0,
        DolbyProfile::Dynamic | DolbyProfile::Movie => 1,
        DolbyProfile::Music => 2,
        DolbyProfile::Custom => cfg.virtualizer.min(2),
    };
    if matches!(cfg.ieq, DolbyIeq::Detailed) {
        retriever = retriever.max(2);
    }
    if cfg.virtualizer >= 2 && !matches!(cfg.profile, DolbyProfile::Voice) {
        retriever = retriever.max(2);
    }
    retriever = retriever.min(2);

    HardwareDspTarget {
        bands,
        apply_bands: true,
        bass_boost: 0,
        loudness: 0,
        leveler,
        retriever,
    }
}

/// Second-order IIR biquad section (Transposed Direct Form II, `f64` precision).
#[derive(Clone, Copy, Debug)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    const UNITY: Self = Self {
        b: [1.0, 0.0, 0.0],
        a: [0.0, 0.0],
        z: [0.0, 0.0],
    };

    fn from_raw(b: [f64; 3], a: [f64; 3]) -> Self {
        let inv = 1.0 / a[0];
        Self {
            b: [b[0] * inv, b[1] * inv, b[2] * inv],
            a: [a[1] * inv, a[2] * inv],
            z: [0.0, 0.0],
        }
    }

    fn clamp_fc(rate: f64, fc: f64) -> f64 {
        fc.clamp(10.0, rate * 0.45)
    }

    fn peaking(rate: f64, fc: f64, q: f64, db: f64) -> Self {
        if db.abs() < 1e-4 {
            return Self::UNITY;
        }
        let w = 2.0 * PI * Self::clamp_fc(rate, fc) / rate;
        let alpha = sin(w) / (2.0 * q);
        let a = pow(10.0, db / 40.0);
        let k = -2.0 * cos(w);
        Self::from_raw(
            [1.0 + alpha * a, k, 1.0 - alpha * a],
            [1.0 + alpha / a, k, 1.0 - alpha / a],
        )
    }

    fn low_shelf(rate: f64, fc: f64, db: f64) -> Self {
        if db.abs() < 1e-4 {
            return Self::UNITY;
        }
        let w = 2.0 * PI * Self::clamp_fc(rate, fc) / rate;
        let c = cos(w);
        let s = sin(w);
        let a = pow(10.0, db / 40.0);
        // Butterworth shelf slope (Q = 1/sqrt(2)): 2*sqrt(a)*alpha = sqrt(2*a)*sin(w).
        let two_sqrt_a_alpha = sqrt(2.0 * a) * s;
        Self::from_raw(
            [
                a * ((a + 1.0) - (a - 1.0) * c + two_sqrt_a_alpha),
                2.0 * a * ((a - 1.0) - (a + 1.0) * c),
                a * ((a + 1.0) - (a - 1.0) * c - two_sqrt_a_alpha),
            ],
            [
                (a + 1.0) + (a - 1.0) * c + two_sqrt_a_alpha,
                -2.0 * ((a - 1.0) + (a + 1.0) * c),
                (a + 1.0) + (a - 1.0) * c - two_sqrt_a_alpha,
            ],
        )
    }

    fn butterworth(rate: f64, fc: f64, high: bool) -> Self {
        Self::pass(rate, fc, high, FRAC_1_SQRT_2)
    }

    fn pass(rate: f64, fc: f64, high: bool, half_damping: f64) -> Self {
        let w = 2.0 * PI * Self::clamp_fc(rate, fc) / rate;
        let c = cos(w);
        let alpha = sin(w) * half_damping;
        let sign = if high { -1.0 } else { 1.0 };
        let b = (1.0 - sign * c) * 0.5;
        Self::from_raw([b, sign * 2.0 * b, b], [1.0 + alpha, -2.0 * c, 1.0 - alpha])
    }

    /// 2nd-order Linkwitz-Riley (Q = 0.5). Pair `hp(x) - lp(x)` sums to an all-pass (unity magnitude).
    fn lr2(rate: f64, fc: f64, high: bool) -> Self {
        let w = 2.0 * PI * Self::clamp_fc(rate, fc) / rate;
        let c = cos(w);
        let alpha = sin(w);
        let sign = if high { -1.0 } else { 1.0 };
        let b = (1.0 - sign * c) * 0.5;
        Self::from_raw([b, sign * 2.0 * b, b], [1.0 + alpha, -2.0 * c, 1.0 - alpha])
    }

    fn allpass(rate: f64, fc: f64, q: f64) -> Self {
        let w = 2.0 * PI * Self::clamp_fc(rate, fc) / rate;
        let c = cos(w);
        let alpha = sin(w) / (2.0 * q);
        Self::from_raw(
            [1.0 - alpha, -2.0 * c, 1.0 + alpha],
            [1.0 + alpha, -2.0 * c, 1.0 - alpha],
        )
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

/// Reusable single-channel Dialogue Enhancer peaking filter (2.2 kHz, Q = 0.85, +0..+6 dB).
/// Used both on the stereo Mid bus and on discrete Center (`FC`) channels in multichannel Atmos.
#[derive(Clone, Copy, Debug)]
pub struct DialogueFilter {
    eq: Biquad,
}

impl DialogueFilter {
    pub fn new(rate: u32, boost_db: f64) -> Option<Self> {
        if !(MIN_RATE..=MAX_RATE).contains(&rate) {
            return None;
        }
        Some(Self {
            eq: Biquad::peaking(
                rate as f64,
                DIALOGUE_CENTER_HZ,
                DIALOGUE_Q,
                boost_db.clamp(0.0, 6.0),
            ),
        })
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let clean = if x.is_finite() { x as f64 } else { 0.0 };
        self.eq.tick(clean) as f32
    }
}

/// Smooth Regulator soft-knee limiter (-12 dBFS knee, -0.3 dBFS hard ceiling).
#[inline]
pub fn regulator_soft_limit(x: f64) -> f64 {
    if !x.is_finite() {
        return 0.0;
    }
    let abs_x = x.abs();
    let knee_lin = pow(10.0, REGULATOR_KNEE_DBFS / 20.0);
    let ceiling_lin = pow(10.0, REGULATOR_CEILING_DBFS / 20.0);
    if abs_x <= knee_lin {
        return x;
    }
    let x_db = 20.0 * log10(abs_x);
    let headroom = REGULATOR_CEILING_DBFS - REGULATOR_KNEE_DBFS;
    let excess = x_db - REGULATOR_KNEE_DBFS;
    let y_db = REGULATOR_KNEE_DBFS + headroom * tanh(excess / headroom);
    let gain = pow(10.0, (y_db - x_db) / 20.0);
    (x * gain).clamp(-ceiling_lin, ceiling_lin)
}

/// Allocation-free real-time stereo Dolby Atmos / DAX3 Digital Audio Processor.
#[derive(Clone)]
pub struct DapProcessor {
    config: DolbyConfig,
    active: bool,
    // (a) IEQ Differential Spectral Shaping (8-band octave bank per channel)
    ieq_active: bool,
    ieq: [[Biquad; 8]; 2],
    // (b) Dialogue Enhancer (Mid 2.2 kHz peaking + gentle Side ducking)
    dialogue_active: bool,
    dialogue_eq: Biquad,
    side_duck: f64,
    // (c) Bass Enhancer + Virtual Bass Harmonic Synthesizer
    bass_active: bool,
    hp_active: bool,
    bass_shelf: [Biquad; 2],
    bass_hp: [[Biquad; 2]; 2],
    vb_src_lp: Biquad,
    vb_mix_hp: Biquad,
    vb_mix_lp: Biquad,
    vb_h2_gain: f64,
    vb_h3_gain: f64,
    vb_blend: f64,
    // (d) Frequency-Selective Surround Virtualizer (<200 Hz bass-mono, >200 Hz M/S + all-pass)
    virt_active: bool,
    virt_mid_lp: Biquad,
    virt_mid_hp: Biquad,
    virt_side_lp: Biquad,
    virt_side_hp: Biquad,
    virt_ap1: Biquad,
    virt_ap2: Biquad,
    virt_bass_side: f64,
    virt_width: f64,
    virt_decorr_mix: f64,
    // (e) Volume Leveler (RMS Target AGC targeting -16 dBFS, +1..+4 dB volmax-boost cap)
    leveler_active: bool,
    target_rms: f64,
    noise_floor: f64,
    max_agc_gain: f64,
    min_agc_gain: f64,
    rms_coeff: f64,
    agc_attack: f64,
    agc_release: f64,
    rms_sq: f64,
    agc_gain: f64,
    // (f) Regulator Soft-Knee Limiter (-12 dBFS soft knee, -0.3 dBFS hard ceiling)
    reg_knee_lin: f64,
    reg_ceiling_lin: f64,
    reg_attack: f64,
    reg_release: f64,
    reg_env: f64,
}

impl DapProcessor {
    pub fn new(rate: u32, config: DolbyConfig) -> Option<Self> {
        Self::with_music_hp(rate, config, None)
    }

    pub(super) fn with_music_hp(
        rate: u32,
        config: DolbyConfig,
        music_hp: Option<(u8, bool, bool)>,
    ) -> Option<Self> {
        if !(MIN_RATE..=MAX_RATE).contains(&rate) || !config.valid() {
            return None;
        }
        let fs = rate as f64;
        let active = config.is_active();

        // (a) IEQ Differential Spectral Shaping derived from the 20-band Evolution X Q4 tables.
        let ieq_diff = config.ieq.differential_db();
        let ieq_weight = config.profile.ieq_amount();
        let ieq_active = active && !matches!(config.ieq, DolbyIeq::Off);
        let ieq_bank = core::array::from_fn(|i| {
            let db = if ieq_active {
                sample_20band_log(&ieq_diff, IEQ_BANK_HZ[i]) * ieq_weight
            } else {
                0.0
            };
            Biquad::peaking(fs, IEQ_BANK_HZ[i], IEQ_BANK_Q, db)
        });

        // (b) Dialogue Enhancer (Mid 2.2 kHz, Q = 0.85, +0..+6 dB + gentle Side ducking).
        let dialogue_db = config.dialogue_boost_db();
        let dialogue_active = active && dialogue_db > 0.0;
        let dialogue_eq = Biquad::peaking(fs, DIALOGUE_CENTER_HZ, DIALOGUE_Q, dialogue_db);
        let side_duck = if dialogue_active {
            pow(10.0, -0.5 * (config.dialogue.min(3) as f64) / 20.0)
        } else {
            1.0
        };

        // (c) Fourth-order Butterworth high-pass on both channels before the
        // shelf and harmonic generator. Use the most damped pole pair first.
        let bass_active = active && config.bass_enhancer;
        let (hz, butter, fourth) = music_hp.unwrap_or((VIRTUAL_BASS_SRC_LOW_HZ as u8, true, true));
        let damping = match (butter, fourth) {
            (true, true) => [cos(PI / 8.), cos(3. * PI / 8.)],
            (false, true) => [FRAC_1_SQRT_2; 2],
            (true, false) => [FRAC_1_SQRT_2, 0.],
            (false, false) => [1., 0.],
        };
        let shelf_db = match config.profile {
            DolbyProfile::Movie | DolbyProfile::Dynamic => 4.5,
            _ => 4.0,
        };
        let shelf = if bass_active {
            Biquad::low_shelf(fs, 100.0, shelf_db)
        } else {
            Biquad::UNITY
        };

        // (d) Frequency-Selective Surround Virtualizer (<200 Hz bass-mono, >200 Hz M/S + all-pass).
        let virt_active = active && config.virtualizer > 0;
        let (virt_bass_side, virt_width, virt_decorr_mix) = match config.virtualizer {
            1 => (0.25, 1.25, 0.25),
            2 => (0.0, 1.50, 0.45),
            _ => (1.0, 1.0, 0.0),
        };

        // (e) Volume Leveler (-16 dBFS RMS target, +1..+4 dB volmax-boost cap).
        let leveler_active = active && config.volume_leveler;
        let volmax_db = config.profile.volmax_boost_db().clamp(1.0, 4.0);

        Some(Self {
            config,
            active,
            ieq_active,
            ieq: [ieq_bank; 2],
            dialogue_active,
            dialogue_eq,
            side_duck,
            bass_active,
            hp_active: bass_active || music_hp.is_some(),
            bass_shelf: [shelf; 2],
            bass_hp: damping.map(|d| {
                [if d == 0. {
                    Biquad::UNITY
                } else {
                    Biquad::pass(fs, hz.into(), true, d)
                }; 2]
            }),
            vb_src_lp: Biquad::butterworth(fs, VIRTUAL_BASS_SRC_HIGH_HZ, false),
            vb_mix_hp: Biquad::butterworth(fs, VIRTUAL_BASS_MIX_LOW_HZ, true),
            vb_mix_lp: Biquad::butterworth(fs, VIRTUAL_BASS_MIX_HIGH_HZ, false),
            vb_h2_gain: pow(10.0, (VIRTUAL_BASS_H2_Q4 as f64 / 16.0) / 20.0),
            vb_h3_gain: pow(10.0, (VIRTUAL_BASS_H3_Q4 as f64 / 16.0) / 20.0),
            vb_blend: 0.18,
            virt_active,
            virt_mid_lp: Biquad::lr2(fs, VIRTUALIZER_SPLIT_HZ, false),
            virt_mid_hp: Biquad::lr2(fs, VIRTUALIZER_SPLIT_HZ, true),
            virt_side_lp: Biquad::lr2(fs, VIRTUALIZER_SPLIT_HZ, false),
            virt_side_hp: Biquad::lr2(fs, VIRTUALIZER_SPLIT_HZ, true),
            virt_ap1: Biquad::allpass(fs, 700.0, 0.7),
            virt_ap2: Biquad::allpass(fs, 2400.0, 0.7),
            virt_bass_side,
            virt_width,
            virt_decorr_mix,
            leveler_active,
            target_rms: pow(10.0, LEVELER_TARGET_DBFS / 20.0),
            noise_floor: pow(10.0, -54.0 / 20.0),
            max_agc_gain: pow(10.0, volmax_db / 20.0),
            min_agc_gain: pow(10.0, -6.0 / 20.0),
            rms_coeff: exp(-1.0 / (fs * 0.050)),
            agc_attack: exp(-1.0 / (fs * 0.015)),
            agc_release: exp(-1.0 / (fs * 0.250)),
            rms_sq: 0.0,
            agc_gain: 1.0,
            reg_knee_lin: pow(10.0, REGULATOR_KNEE_DBFS / 20.0),
            reg_ceiling_lin: pow(10.0, REGULATOR_CEILING_DBFS / 20.0),
            reg_attack: exp(-1.0 / (fs * 0.0005)),
            reg_release: exp(-1.0 / (fs * 0.060)),
            reg_env: 0.0,
        })
    }

    pub const fn config(&self) -> DolbyConfig {
        self.config
    }

    pub const fn is_active(&self) -> bool {
        self.active
    }

    #[inline]
    pub fn tick(&mut self, left: f32, right: f32) -> [f32; 2] {
        let mut l = if left.is_finite() { left as f64 } else { 0.0 };
        let mut r = if right.is_finite() { right as f64 } else { 0.0 };

        if !self.active && !self.hp_active {
            return [l as f32, r as f32];
        }

        // (a) IEQ Differential Spectral Shaping.
        if self.ieq_active {
            for section in &mut self.ieq[0] {
                l = section.tick(l);
            }
            for section in &mut self.ieq[1] {
                r = section.tick(r);
            }
        }

        // (b) Dialogue Enhancer: Mid-channel 2.2 kHz peaking + gentle Side ducking.
        if self.dialogue_active {
            let mid = self.dialogue_eq.tick((l + r) * 0.5);
            let side = (l - r) * 0.5 * self.side_duck;
            l = mid + side;
            r = mid - side;
        }

        // (c) Bass Enhancer + Virtual Bass Harmonic Synthesizer.
        if self.hp_active {
            for [left, right] in &mut self.bass_hp {
                l = left.tick(l);
                r = right.tick(r);
            }
            if !self.active {
                return [l as f32, r as f32];
            }
        }
        if self.bass_active {
            let mono = (l + r) * 0.5;
            l = self.bass_shelf[0].tick(l);
            r = self.bass_shelf[1].tick(r);

            // The stereo path has already removed rumble from the mono feed.
            let sub_in = self.vb_src_lp.tick(mono);
            let u = tanh(sub_in * 2.0);
            let h2 = u * u;
            let h3 = u * u * u - 0.75 * u;
            let harmonics = self.vb_h2_gain * h2 + self.vb_h3_gain * h3;
            // 94-469 Hz mix bandpass removes DC from h2 and upper aliasing products.
            let vb = self.vb_mix_lp.tick(self.vb_mix_hp.tick(harmonics)) * self.vb_blend;
            l += vb;
            r += vb;
        }

        // (d) Frequency-Selective Surround Virtualizer (<200 Hz bass-mono, >200 Hz M/S + all-pass).
        if self.virt_active {
            let mid = (l + r) * 0.5;
            let side = (l - r) * 0.5;

            // LR2 polarity-aligned split: hp(x) - lp(x) has exact unity magnitude across all freqs.
            let mid_lo = -self.virt_mid_lp.tick(mid);
            let mid_hi = self.virt_mid_hp.tick(mid);
            let side_lo = -self.virt_side_lp.tick(side);
            let side_hi = self.virt_side_hp.tick(side);

            let decorr = self.virt_ap2.tick(self.virt_ap1.tick(side_hi));
            let side_hi_out = (side_hi * (1.0 - self.virt_decorr_mix)
                + decorr * self.virt_decorr_mix)
                * self.virt_width;

            let mid_out = mid_lo + mid_hi;
            let side_out = side_lo * self.virt_bass_side + side_hi_out;
            l = mid_out + side_out;
            r = mid_out - side_out;
        }

        // (e) Volume Leveler (RMS Target AGC targeting -16 dBFS with +1..+4 dB volmax-boost cap).
        if self.leveler_active {
            let power = 0.5 * (l * l + r * r);
            self.rms_sq = self.rms_coeff * self.rms_sq + (1.0 - self.rms_coeff) * power;
            let rms = sqrt(self.rms_sq);
            let desired = if rms < self.noise_floor {
                1.0
            } else {
                (self.target_rms / rms).clamp(self.min_agc_gain, self.max_agc_gain)
            };
            let coeff = if desired < self.agc_gain {
                self.agc_attack
            } else {
                self.agc_release
            };
            self.agc_gain = coeff * self.agc_gain + (1.0 - coeff) * desired;
            l *= self.agc_gain;
            r *= self.agc_gain;
        }

        // (f) Regulator Soft-Knee Limiter (-12 dBFS soft knee, -0.3 dBFS hard ceiling).
        let peak = l.abs().max(r.abs());
        let env_coeff = if peak > self.reg_env {
            self.reg_attack
        } else {
            self.reg_release
        };
        self.reg_env = env_coeff * self.reg_env + (1.0 - env_coeff) * peak;
        let ctrl = peak.max(self.reg_env);
        if ctrl > self.reg_knee_lin {
            let ctrl_db = 20.0 * log10(ctrl);
            let headroom = REGULATOR_CEILING_DBFS - REGULATOR_KNEE_DBFS;
            let excess = ctrl_db - REGULATOR_KNEE_DBFS;
            let out_db = REGULATOR_KNEE_DBFS + headroom * tanh(excess / headroom);
            let gain = pow(10.0, (out_db - ctrl_db) / 20.0);
            l *= gain;
            r *= gain;
        }
        l = l.clamp(-self.reg_ceiling_lin, self.reg_ceiling_lin);
        r = r.clamp(-self.reg_ceiling_lin, self.reg_ceiling_lin);

        [l as f32, r as f32]
    }

    /// Process stereo buffers in-place without allocation.
    pub fn process_buffer(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let [ol, or] = self.tick(*l, *r);
            *l = ol;
            *r = or;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine_gain(rate: u32, freq: f64, amp: f32, side_only: bool, cfg: DolbyConfig) -> f64 {
        let mut dap = DapProcessor::new(rate, cfg).unwrap();
        let total = (rate as usize) * 2;
        let skip = rate as usize;
        let mut in_e = 0.0;
        let mut out_e = 0.0;
        for i in 0..total {
            let x = (sin(2.0 * PI * freq * (i as f64) / (rate as f64)) as f32) * amp;
            let (l, r) = if side_only { (x, -x) } else { (x, x) };
            let [ol, or] = dap.tick(l, r);
            assert!(ol.is_finite() && or.is_finite());
            if i >= skip {
                in_e += (l as f64) * (l as f64) + (r as f64) * (r as f64);
                out_e += (ol as f64) * (ol as f64) + (or as f64) * (or as f64);
            }
        }
        sqrt(out_e / in_e)
    }

    /// Measure DFT energy at a specific harmonic frequency in steady state.
    fn harmonic_amplitude(
        rate: u32,
        src_hz: f64,
        probe_hz: f64,
        amp: f32,
        cfg: DolbyConfig,
    ) -> f64 {
        let mut dap = DapProcessor::new(rate, cfg).unwrap();
        let skip = (rate as usize) / 2;
        let n = rate as usize;
        let mut re = 0.0;
        let mut im = 0.0;
        for i in 0..(skip + n) {
            let x = (sin(2.0 * PI * src_hz * (i as f64) / (rate as f64)) as f32) * amp;
            let [ol, _] = dap.tick(x, x);
            assert!(ol.is_finite());
            if i >= skip {
                let k = (i - skip) as f64;
                let phase = 2.0 * PI * probe_hz * k / (rate as f64);
                re += (ol as f64) * cos(phase);
                im += (ol as f64) * sin(phase);
            }
        }
        2.0 * sqrt(re * re + im * im) / (n as f64)
    }

    #[test]
    fn evolution_x_ieq_tables_and_profiles_verified() {
        assert_eq!(IEQ_FREQS_HZ[0], 47);
        assert_eq!(IEQ_FREQS_HZ[10], 2250);
        assert_eq!(IEQ_FREQS_HZ[19], 19688);
        assert_eq!(IEQ_BALANCED_Q4.len(), 20);
        assert_eq!(IEQ_DETAILED_Q4.len(), 20);
        assert_eq!(IEQ_WARM_Q4.len(), 20);
        assert_eq!(DolbyIeq::Balanced.targets_q4().unwrap(), &IEQ_BALANCED_Q4);
        assert_eq!(DolbyIeq::Detailed.targets_q4().unwrap(), &IEQ_DETAILED_Q4);
        assert_eq!(DolbyIeq::Warm.targets_q4().unwrap(), &IEQ_WARM_Q4);
        assert!(DolbyIeq::Off.targets_q4().is_none());

        // Detailed has more upper-mid/treble energy (4.688-7.125 kHz) than Warm;
        // Warm has more low/warmth energy (141-469 Hz) than Detailed.
        let det = DolbyIeq::Detailed.differential_db();
        let warm = DolbyIeq::Warm.differential_db();
        assert!(
            det[13] > warm[13] + 2.0,
            "Detailed 4.7k {} vs Warm {}",
            det[13],
            warm[13]
        );
        assert!(
            warm[1] > det[1] + 2.0,
            "Warm 141Hz {} vs Detailed {}",
            warm[1],
            det[1]
        );

        // Profile index roundtrips and defaults: Bass Enhancer is ALWAYS off by default.
        for idx in 0..=5 {
            let p = DolbyProfile::from_index(idx);
            assert_eq!(p.as_index(), idx as u8);
            let cfg = DolbyConfig::for_profile(p);
            assert!(cfg.valid());
            assert_eq!(cfg.is_active(), p != DolbyProfile::Off);
            assert!(
                !cfg.bass_enhancer,
                "profile {p:?} must not force-enable bass_enhancer"
            );
            let hw = compose_hardware_dsp(cfg, [0; 13]);
            assert_eq!(
                hw.bass_boost, 0,
                "profile {p:?} with bass_enhancer=false must produce bass_boost=0"
            );
            assert_eq!(hw.loudness, 0, "profile {p:?} must leave Loudness alone");
        }
        for idx in 0..=3 {
            assert_eq!(DolbyIeq::from_index(idx).as_index(), idx as u8);
        }
    }

    #[test]
    fn warm_ieq_is_balanced_bounded_and_never_forces_bass_boost() {
        let warm = DolbyIeq::Warm.differential_db();
        // Sub-bass (47 Hz) stays tame; upper-bass/warmth (141-328 Hz) sits in +1.0..+2.0 dB.
        assert!(
            warm[0] <= 0.5,
            "47 Hz sub-bass should stay tame, got {}",
            warm[0]
        );
        assert!(
            (1.0..=2.0).contains(&warm[1])
                && (1.0..=2.0).contains(&warm[2])
                && (1.0..=2.0).contains(&warm[3]),
            "Warm 141-328 Hz should sit in +1.0..+2.0 dB, got {:?}",
            &warm[1..=3]
        );
        // Gentle HF rolloff across 4.7k-13.9k Hz (-1.0..-2.5 dB).
        for (i, &v) in warm[13..=18].iter().enumerate() {
            assert!(
                (-2.5..=-1.0).contains(&v),
                "Warm HF band {} expected in -2.5..-1.0 dB, got {v}",
                13 + i
            );
        }

        // Across every active profile with Warm IEQ and Bass Enhancer OFF:
        // bass_boost == 0, 50/80 Hz <= +2 dB, and HF rolls off compared to Detailed.
        for p_idx in 1..=5 {
            let profile = DolbyProfile::from_index(p_idx);
            let cfg_warm = DolbyConfig {
                ieq: DolbyIeq::Warm,
                bass_enhancer: false,
                ..DolbyConfig::for_profile(profile)
            };
            let hw_warm = compose_hardware_dsp(cfg_warm, [0; 13]);
            assert_eq!(
                hw_warm.bass_boost, 0,
                "{profile:?} + Warm must keep bass_boost=0"
            );
            assert!(
                hw_warm.bands[0] <= 2 && hw_warm.bands[1] <= 2,
                "{profile:?} + Warm 50/80 Hz must stay <= +2 dB, got {:?}",
                &hw_warm.bands[0..2]
            );
            let cfg_det = DolbyConfig {
                ieq: DolbyIeq::Detailed,
                ..cfg_warm
            };
            let hw_det = compose_hardware_dsp(cfg_det, [0; 13]);
            assert!(
                hw_warm.bands[11] < hw_det.bands[11] || hw_warm.bands[12] < hw_det.bands[12],
                "{profile:?} + Warm should have gentler HF than Detailed"
            );

            // The PCM-only enhancer never adds another EQ contour or tone gain.
            let cfg_bass = DolbyConfig {
                bass_enhancer: true,
                ..cfg_warm
            };
            let hw_bass = compose_hardware_dsp(cfg_bass, [0; 13]);
            assert_eq!(hw_bass, hw_warm, "{profile:?} + Bass Enhancer");
        }
    }

    #[test]
    fn hardware_dsp_clamping_even_db_and_custom_preservation() {
        let off = compose_hardware_dsp(DolbyConfig::OFF, [2, -4, 6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert!(!off.apply_bands);
        assert_eq!(off.bands[0..3], [2, -4, 6]);
        assert_eq!(
            (off.bass_boost, off.loudness, off.leveler, off.retriever),
            (0, 0, 0, 0)
        );

        // Exhaustive check across all profiles, IEQ modes, dialogue, bass, leveler, virtualizer.
        let extreme_bases: [[i8; 13]; 3] = [[0; 13], [12; 13], [-12; 13]];
        for p_idx in 0..=5 {
            let profile = DolbyProfile::from_index(p_idx);
            for ieq_idx in 0..=3 {
                let ieq = DolbyIeq::from_index(ieq_idx);
                for dialogue in 0..=3 {
                    for bass_enhancer in [false, true] {
                        for volume_leveler in [false, true] {
                            for virtualizer in 0..=2 {
                                let cfg = DolbyConfig {
                                    enabled: profile != DolbyProfile::Off,
                                    profile,
                                    ieq,
                                    dialogue,
                                    bass_enhancer,
                                    volume_leveler,
                                    virtualizer,
                                };
                                for base in extreme_bases {
                                    let target = compose_hardware_dsp(cfg, base);
                                    for &b in &target.bands {
                                        assert!((-12..=12).contains(&b), "band {b} out of range");
                                        assert_eq!(b % 2, 0, "band {b} is not even");
                                    }
                                    assert_eq!((target.bass_boost, target.loudness), (0, 0));
                                    if bass_enhancer {
                                        let no_bass = DolbyConfig {
                                            bass_enhancer: false,
                                            ..cfg
                                        };
                                        assert_eq!(target, compose_hardware_dsp(no_bass, base));
                                    }
                                    assert!(target.leveler <= 2);
                                    assert!(target.retriever <= 2);
                                }
                            }
                        }
                    }
                }
            }
        }

        // Custom preserves user gains when no hardware contour is active.
        let user_base = [4, 2, 0, -2, -4, 0, 2, 4, 2, 0, -2, 2, 4];
        let custom_flat =
            compose_hardware_dsp(DolbyConfig::for_profile(DolbyProfile::Custom), user_base);
        assert!(custom_flat.apply_bands);
        assert_eq!(custom_flat.bands, user_base);
        let bass_only = DolbyConfig {
            bass_enhancer: true,
            ..DolbyConfig::for_profile(DolbyProfile::Custom)
        };
        assert_eq!(compose_hardware_dsp(bass_only, user_base), custom_flat);

        let custom_dialog = compose_hardware_dsp(
            DolbyConfig {
                enabled: true,
                profile: DolbyProfile::Custom,
                ieq: DolbyIeq::Off,
                dialogue: 3,
                bass_enhancer: false,
                volume_leveler: false,
                virtualizer: 0,
            },
            user_base,
        );
        // 2000 Hz is index 8; dialogue=3 adds +6 dB to user_base[8] (+2 -> +8).
        assert!(custom_dialog.bands[8] > user_base[8]);
        assert_eq!(custom_dialog.bands[0], user_base[0]);
    }

    #[test]
    fn dap_dialogue_bass_virtualizer_ieq_leveler_at_44k1_and_48k() {
        for rate in [44100u32, 48000u32] {
            // Invalid sample rate / config rejected.
            assert!(DapProcessor::new(22050, DolbyConfig::OFF).is_none());
            assert!(DapProcessor::new(
                rate,
                DolbyConfig {
                    dialogue: 4,
                    ..DolbyConfig::OFF
                }
            )
            .is_none());

            // Disabled is exact passthrough + NaN sanitization.
            let mut off = DapProcessor::new(rate, DolbyConfig::OFF).unwrap();
            assert_eq!(off.tick(0.25, -0.5), [0.25, -0.5]);
            assert_eq!(off.tick(f32::NAN, f32::INFINITY), [0.0, 0.0]);

            // (a) IEQ: Detailed boosts 5.5 kHz compared to Warm; Warm boosts 200 Hz vs Detailed.
            let det_cfg = DolbyConfig {
                enabled: true,
                profile: DolbyProfile::Custom,
                ieq: DolbyIeq::Detailed,
                ..DolbyConfig::OFF
            };
            let warm_cfg = DolbyConfig {
                enabled: true,
                profile: DolbyProfile::Custom,
                ieq: DolbyIeq::Warm,
                ..DolbyConfig::OFF
            };
            let det_hi = sine_gain(rate, 5500.0, 0.08, false, det_cfg);
            let warm_hi = sine_gain(rate, 5500.0, 0.08, false, warm_cfg);
            assert!(
                det_hi > warm_hi * 1.15,
                "rate {rate}: det_hi={det_hi} warm_hi={warm_hi}"
            );

            let det_lo = sine_gain(rate, 200.0, 0.08, false, det_cfg);
            let warm_lo = sine_gain(rate, 200.0, 0.08, false, warm_cfg);
            assert!(
                warm_lo > det_lo * 1.15,
                "rate {rate}: warm_lo={warm_lo} det_lo={det_lo}"
            );

            // (b) Dialogue Enhancer: +6 dB on 2.2 kHz Mid, gentle duck on Side.
            let dlg_cfg = DolbyConfig {
                enabled: true,
                profile: DolbyProfile::Custom,
                dialogue: 3,
                ..DolbyConfig::OFF
            };
            let mid_gain = sine_gain(rate, 2200.0, 0.05, false, dlg_cfg);
            let side_gain = sine_gain(rate, 2200.0, 0.05, true, dlg_cfg);
            assert!(
                (mid_gain - 1.995).abs() < 0.05,
                "rate {rate}: 2.2kHz mid gain {mid_gain}"
            );
            assert!(
                side_gain < 0.90 && side_gain > 0.78,
                "rate {rate}: side duck {side_gain}"
            );

            // Match the receiver's Custom profile response. Its 100 Hz shelf
            // tapers to +1.55 dB there, with the stronger lift at 65 Hz.
            let bass_cfg = DolbyConfig {
                enabled: true,
                profile: DolbyProfile::Custom,
                bass_enhancer: true,
                ..DolbyConfig::OFF
            };
            let bass_gain = sine_gain(rate, 100.0, 0.06, false, bass_cfg);
            assert!(
                (1.18..1.21).contains(&bass_gain),
                "rate {rate}: 100 Hz gain {bass_gain}"
            );
            for side in [false, true] {
                let rumble = sine_gain(rate, 20.0, 0.06, side, bass_cfg);
                let kick = sine_gain(rate, 65.0, 0.06, side, bass_cfg);
                assert!(
                    (0.09..0.11).contains(&rumble),
                    "rate {rate}: 20 Hz gain {rumble}"
                );
                assert!((1.4..1.5).contains(&kick), "rate {rate}: 65 Hz gain {kick}");
            }
            let h2_amp = harmonic_amplitude(rate, 60.0, 120.0, 0.08, bass_cfg);
            let h2_off = harmonic_amplitude(rate, 60.0, 120.0, 0.08, DolbyConfig::OFF);
            assert!(
                h2_amp > h2_off + 0.001,
                "rate {rate}: expected Virtual Bass H2 at 120Hz (on={h2_amp}, off={h2_off})"
            );

            // (d) Surround Virtualizer: <200 Hz side attenuated, >200 Hz side widened, mono intact.
            let virt_cfg = DolbyConfig {
                enabled: true,
                profile: DolbyProfile::Custom,
                virtualizer: 2,
                ..DolbyConfig::OFF
            };
            let lo_side = sine_gain(rate, 80.0, 0.08, true, virt_cfg);
            let hi_side = sine_gain(rate, 1200.0, 0.08, true, virt_cfg);
            let hi_mono = sine_gain(rate, 1200.0, 0.08, false, virt_cfg);
            assert!(
                lo_side < 0.35,
                "rate {rate}: expected <200Hz bass-mono, got {lo_side}"
            );
            assert!(
                hi_side > 1.25,
                "rate {rate}: expected >200Hz widening, got {hi_side}"
            );
            assert!(
                (hi_mono - 1.0).abs() < 0.05,
                "rate {rate}: mono should stay unity, got {hi_mono}"
            );

            // (e) Volume Leveler: boosts quiet -28 dBFS signal within +1..+4 dB volmax-boost cap.
            let lvl_cfg = DolbyConfig {
                enabled: true,
                profile: DolbyProfile::Movie,
                ieq: DolbyIeq::Off,
                dialogue: 0,
                bass_enhancer: false,
                volume_leveler: true,
                virtualizer: 0,
            };
            let quiet_gain = sine_gain(rate, 1000.0, 0.04, false, lvl_cfg);
            assert!(
                quiet_gain > 1.20 && quiet_gain <= 1.60,
                "rate {rate}: expected AGC boost capped at +3.5dB (~1.50x), got {quiet_gain}"
            );
        }
    }

    #[test]
    fn regulator_never_clips_full_scale_boosted_sweeps() {
        let ceiling_lin = pow(10.0, REGULATOR_CEILING_DBFS / 20.0) as f32 + 1e-4;

        for (volume_leveler, min_expected_peak) in [(true, 0.55f32), (false, 0.85f32)] {
            let max_boost = DolbyConfig {
                enabled: true,
                profile: DolbyProfile::Movie,
                ieq: DolbyIeq::Detailed,
                dialogue: 3,
                bass_enhancer: true,
                volume_leveler,
                virtualizer: 2,
            };

            for rate in [44100u32, 48000u32] {
                let mut dap = DapProcessor::new(rate, max_boost).unwrap();
                let total = (rate as usize) * 2;
                let mut phase = 0.0f64;
                let mut max_out = 0.0f32;
                for i in 0..total {
                    // Full-scale 0 dBFS logarithmic sweep 30 Hz -> 16 kHz plus harsh stereo difference.
                    let t = (i as f64) / (total as f64);
                    let freq = 30.0 * pow(16000.0 / 30.0, t);
                    phase += 2.0 * PI * freq / (rate as f64);
                    let l = sin(phase) as f32;
                    let r = cos(phase * 0.97) as f32;
                    let [ol, or] = dap.tick(l, r);
                    assert!(ol.is_finite() && or.is_finite(), "NaN/Inf at sample {i}");
                    assert!(
                        ol.abs() <= 1.0 && or.abs() <= 1.0,
                        "rate {rate} sample {i}: clipped above 1.0 ({ol}, {or})"
                    );
                    assert!(
                        ol.abs() <= ceiling_lin && or.abs() <= ceiling_lin,
                        "rate {rate} sample {i}: exceeded -0.3 dBFS ceiling ({ol}, {or})"
                    );
                    max_out = max_out.max(ol.abs()).max(or.abs());
                }
                assert!(
                    max_out > min_expected_peak,
                    "rate {rate} leveler={volume_leveler}: sweep should drive limiter cleanly, peak={max_out}"
                );

                // NaN / Inf injection mid-stream must not poison filter state.
                let [nl, nr] = dap.tick(f32::NAN, f32::NEG_INFINITY);
                assert!(nl.is_finite() && nr.is_finite());
                let [fl, fr] = dap.tick(0.5, -0.5);
                assert!(fl.is_finite() && fr.is_finite() && fl.abs() <= 1.0 && fr.abs() <= 1.0);
            }
        }
    }
}
