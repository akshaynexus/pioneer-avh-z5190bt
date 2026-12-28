//! Receiver and OpenJOC player share the same decoded PCM speaker routing.
//! Decoding a compressed stream and negotiating phone formats are external.
use crate::{Result, Settings};
use alloc::boxed::Box;
use avh_controls::{
    dsp::cabin::{gain, Mixer, Scene},
    Tuning,
};
use core::f32::consts::FRAC_1_SQRT_2;

pub const HEADROOM: f32 = 0.19;

#[derive(Clone, Copy, PartialEq)]
pub struct Profile {
    tuning: Tuning,
    scene: Scene,
    center: f32,
    surround: f32,
    height: f32,
}
impl Profile {
    pub fn new(s: &Settings, (tuning, scene): (Tuning, Scene)) -> Self {
        Self {
            tuning,
            scene,
            center: FRAC_1_SQRT_2 * gain(s.value("center_db")),
            surround: gain(s.value("surround_db")),
            height: FRAC_1_SQRT_2 * gain(s.value("height_db")),
        }
    }
    pub fn current(s: &Settings) -> Self {
        Self::new(s, (s.mixer.tuning(), s.scene()))
    }
}

/// One FL/FR pair, two surround feeds and a dedicated sub bus. Center folds
/// to the front pair. The decoder already gives an LFE track, so it is only
/// routed once. The two independent splits run with the same tuning but independent state.
pub struct Cabin {
    front: Box<Mixer>,
    rear: Box<Mixer>,
    profile: Profile,
}
impl Cabin {
    pub fn delay_samples(&self) -> usize {
        self.front.delay_samples()
    }
    pub fn profile(&self) -> Profile {
        self.profile
    }
    pub fn new(rate: u32, profile: Profile) -> Result<Self> {
        let Profile {
            tuning: t, scene, ..
        } = profile;
        let pair = || {
            Mixer::new(rate, t, scene)
                .map(Box::new)
                .ok_or("Unsupported rate or tuning")
        };
        Ok(Self {
            profile,
            rear: pair()?,
            front: pair()?,
        })
    }
    /// A decoded speaker frame. Unsupported layouts produce silence.
    pub fn tick(&mut self, channels: &[f32]) -> [f32; 5] {
        if !matches!(channels.len(), 6 | 10) || !channels.iter().all(|x| x.is_finite()) {
            return [0.; 5];
        }
        let center = channels[2] * self.profile.center;
        // Fold each height feed into its corresponding speaker exactly once.
        // A 5.1 render has no separate height feeds.
        let top = |i: usize| channels.get(6 + i).copied().unwrap_or(0.) * self.profile.height;
        let front = self.front.tick_with_lfe(
            (channels[0] + center + top(0)) * HEADROOM,
            (channels[1] + center + top(1)) * HEADROOM,
            channels[3] * HEADROOM,
        );
        let rear = self.rear.tick(
            (channels[4] * self.profile.surround + top(2)) * HEADROOM,
            (channels[5] * self.profile.surround + top(3)) * HEADROOM,
        );
        [
            front.0[0],
            front.0[1],
            front.0[2] + rear.0[2],
            rear.0[3],
            rear.0[4],
        ]
    }
}
