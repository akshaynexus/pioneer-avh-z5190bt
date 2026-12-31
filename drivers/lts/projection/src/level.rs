// SPDX-License-Identifier: GPL-3.0-or-later

/// Digital trim for one 48 kHz output. There is never any positive gain
/// here, and none of these messages can change the amplifier setting.
pub(crate) struct Level {
    current: f32,
    goal: f32,
    left: u32,
}
impl Default for Level {
    fn default() -> Self {
        Self {
            current: 1.,
            goal: 1.,
            left: 0,
        }
    }
}
impl Level {
    pub fn set(&mut self, goal: f64, ramp_ms: u32) {
        if !goal.is_finite() {
            return;
        }
        self.goal = goal.clamp(0., 1.) as f32;
        self.left = ramp_ms.min(2000) * 48;
        if self.left == 0 {
            // The next packet might take the unity bypass and never call gain().
            self.current = self.goal;
        }
    }

    pub fn unity(&self) -> bool {
        self.goal == 1. && self.left == 0
    }

    /// Advance once per stereo frame, including for resampled mono prompts.
    pub fn gain(&mut self) -> f32 {
        if self.left > 0 {
            self.current += (self.goal - self.current) / self.left as f32;
            self.left -= 1;
            if self.left == 0 {
                self.current = self.goal;
            }
        }
        self.current
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unity_bypass_does_not_leave_a_stale_ramp_start() {
        let mut gain = Level::default();
        gain.set(0., 0);
        assert_eq!(gain.gain(), 0.);
        gain.set(1., 0);
        assert!(gain.unity());
        gain.set(0., 1);
        assert!(!gain.unity());
        for i in 1..=48 {
            assert!((gain.gain() - (48 - i) as f32 / 48.).abs() < 1e-5);
        }
        assert_eq!(gain.gain(), 0.);
    }

    #[test]
    fn malformed_messages_cannot_increase_gain_or_extend_the_limit() {
        let mut gain = Level::default();
        gain.set(-1., 0);
        gain.set(f64::NAN, 1);
        gain.set(f64::INFINITY, 0);
        assert_eq!(gain.gain(), 0.);
        gain.set(10., u32::MAX);
        assert_eq!(gain.left, 96_000);
        for _ in 0..96_000 {
            assert!((0.0..=1.0).contains(&gain.gain()));
        }
        assert!(gain.unity());
        assert_eq!(gain.gain(), 1.);
    }
}
