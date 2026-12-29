//! PCM worker for the receiver. No filesystem, device nodes, or OS audio API.
//! Allocate filters on the control task. Never allocate, free or wait for the UI
//! while processing a block. Format changes start a new stream.
use super::{Reply, INVALID, SPACE, STATE};
use alloc::boxed::Box;
use avh_controls::{
    dsp::cabin::{Mixer, Speakers},
    DolbyConfig, DolbyIeq, DolbyProfile,
};
use avh_state::{
    spatial::{Cabin, Profile, HEADROOM},
    Settings,
};

pub(super) fn dolby_config(s: &Settings) -> DolbyConfig {
    let enabled = s.value("dolby_enable") != 0;
    let profile = DolbyProfile::from_index(s.value("dolby_profile"));
    if !enabled || profile == DolbyProfile::Off {
        return DolbyConfig::OFF;
    }
    DolbyConfig {
        enabled,
        profile,
        ieq: DolbyIeq::from_index(s.value("dolby_ieq")),
        dialogue: s.value("dolby_dialogue").clamp(0, 3) as u8,
        bass_enhancer: s.value("dolby_bass") != 0,
        volume_leveler: s.value("dolby_leveler") != 0,
        virtualizer: s.value("dolby_virtualizer").clamp(0, 2) as u8,
    }
}

pub(super) fn changed(s: &Settings, old: &Settings) -> bool {
    Profile::current(s) != Profile::current(old)
        || dolby_config(s) != dolby_config(old)
        || [
            "atmos_mode",
            "joc_layout",
            "dolby_enable",
            "dolby_profile",
            "dolby_ieq",
            "dolby_dialogue",
            "dolby_bass",
            "dolby_leveler",
            "dolby_virtualizer",
        ]
        .iter()
        .any(|id| s.value(id) != old.value(id))
}

enum Engine {
    Stereo(Box<Mixer>),
    Spatial(Cabin),
}
impl Engine {
    fn tick(&mut self, input: &[i16]) -> Speakers {
        let norm = |n: i16| f32::from(n) / 32768.;
        match self {
            Engine::Stereo(st) => st.tick(norm(input[0]) * HEADROOM, norm(input[1]) * HEADROOM),
            Engine::Spatial(mix) => {
                let mut v = [0.; 10];
                for (a, &s) in v.iter_mut().zip(input) {
                    *a = norm(s);
                }
                Speakers(mix.tick(&v[..input.len()]))
            }
        }
    }
}
pub(super) struct MixerState {
    input: usize,
    output: usize,
    rate: u32,
    revision: u32,
    current: Engine,
    next: Option<Engine>,
    // Keep one latest edit while a fade is in flight. Two engines can
    // finish before the control task returns to reclaim their buffers.
    queued: Option<Engine>,
    retired: [Option<Engine>; 2],
    at: u32,
}
impl MixerState {
    pub fn prepare(
        s: &Settings,
        revision: u32,
        rate: u32,
        input: usize,
        output: usize,
    ) -> Reply<Self> {
        if !matches!(rate, 44100 | 48000) || !matches!(output, 2 | 5) {
            return Err(INVALID);
        }
        let current = match input {
            2 => Engine::Stereo(Box::new(
                Mixer::new_with_dolby(rate, s.mixer.tuning(), s.scene(), dolby_config(s))
                    .ok_or(INVALID)?,
            )),
            6 | 10
                if s.value("atmos_mode") == 0 && (input == 10) == (s.value("joc_layout") == 0) =>
            {
                Engine::Spatial(Cabin::new(rate, Profile::current(s)).map_err(|_| INVALID)?)
            }
            _ => return Err(INVALID),
        };
        Ok(Self {
            input,
            output,
            rate,
            revision,
            current,
            next: None,
            queued: None,
            retired: [None, None],
            at: 0,
        })
    }
    pub fn replace(&mut self, other: Self) {
        if (self.input, self.output, self.rate) != (other.input, other.output, other.rate) {
            *self = other;
        } else if other.revision != self.revision {
            self.retired = [None, None];
            self.revision = other.revision;
            if self.at == 0 {
                self.next = Some(other.current);
            } else {
                // Do not jump back to the old curve in the middle of a fade.
                self.queued = Some(other.current);
            }
        }
    }
    pub fn process(&mut self, samples: &[i16], out: &mut [i16]) -> Reply<usize> {
        if samples.is_empty() || !samples.len().is_multiple_of(self.input) {
            return Err(INVALID);
        }
        let frames = samples.len() / self.input;
        if frames > 2048 {
            return Err(INVALID);
        }
        if out.len() < frames * self.output {
            return Err(SPACE);
        }
        let duration = self.rate / 25;
        for (input, dest) in samples
            .chunks_exact(self.input)
            .zip(out.chunks_exact_mut(self.output))
        {
            let mut pcm = self.current.tick(input);
            if let Some(next) = self.next.as_mut() {
                self.at += 1;
                let t = self.at as f32 / duration as f32;
                pcm = pcm.blend(next.tick(input), t * t * (3. - 2. * t));
                if self.at == duration {
                    let slot = self.retired.iter_mut().find(|s| s.is_none()).ok_or(STATE)?;
                    *slot = Some(core::mem::replace(
                        &mut self.current,
                        self.next.take().ok_or(STATE)?,
                    ));
                    self.next = self.queued.take();
                    self.at = 0;
                }
            }
            let mut v = pcm.0;
            if self.output == 2 {
                v[..2].copy_from_slice(&pcm.monitor(false));
            }
            for (a, b) in dest.iter_mut().zip(v) {
                *a = libm::roundf(b * 32768.).clamp(-32768., 32767.) as i16;
            }
        }
        Ok(frames * self.output)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rapid_changes_finish_the_inflight_fade_and_keep_the_latest_edit() {
        for hz in [44100, 48000] {
            let mut s = Settings::default();
            let make = |s: &Settings, r| MixerState::prepare(s, r, hz, 2, 2).unwrap();
            let mut m = make(&s, 1);
            let block = vec![18000; 2048 * 2];
            let mut out = vec![0; 2048 * 2];
            m.process(&block, &mut out).unwrap();
            let volume = out[4095];
            assert!(volume > 0);
            s.set("monitor_mute", 1);
            m.replace(make(&s, 2));
            let half = (hz / 25) as usize;
            m.process(&block[..half], &mut out).unwrap();
            let middle = out[half - 1];
            assert!((i32::from(volume) - 2 * i32::from(middle)).abs() <= 2);
            s.set("monitor_mute", 0);
            s.set("monitor_db", -24);
            m.replace(make(&s, 3));
            s.set("monitor_db", -6);
            m.replace(make(&s, 4));
            m.process(&block, &mut out).unwrap();
            assert!((out[0] - middle).abs() < 8);
            assert_eq!(out[half - 1], 0);
            m.process(&block, &mut out).unwrap();
            assert!((f32::from(out[4095]) / f32::from(volume) - 0.5012).abs() < 0.002);
            assert!(m.retired.iter().all(Option::is_some));
            assert!(m.next.is_none() && m.queued.is_none());
            m.replace(make(&s, 5));
            assert!(m.retired.iter().all(Option::is_none));
        }
    }
    #[test]
    fn decoded_height_trim_and_muting() {
        let mut s = Settings::default();
        let check = |s: &Settings| {
            let mut a = MixerState::prepare(s, 1, 48000, 10, 5).unwrap();
            let mut out = [0; 5];
            a.process(&[0, 0, 0, 0, 0, 0, 0, 0, 20000, 0], &mut out)
                .unwrap();
            out
        };
        let peak = check(&s);
        assert!(peak[3] > 0);
        assert!(peak[..3] == [0; 3] && peak[4] == 0);
        assert!(s.set("height_db", -6));
        assert!((f32::from(check(&s)[3]) / f32::from(peak[3]) - 0.5012).abs() < 0.002);
        s.set("atmos_mode", 1);
        assert!(MixerState::prepare(&s, 2, 48000, 10, 5).is_err());
        let mut m = MixerState::prepare(&s, 1, 48000, 2, 2).unwrap();
        let mut data = vec![0; 4096];
        let input = vec![9000; 4096];
        assert!(s.set("monitor_mute", 1));
        m.replace(MixerState::prepare(&s, 2, 48000, 2, 2).unwrap());
        assert_eq!(m.process(&input, &mut data).unwrap(), 4096);
        assert!(data[0] > 0 && data[3840..].iter().all(|&x| x == 0));
        assert_eq!(m.process(&input, &mut data[..4095]), Err(SPACE));
        assert_eq!(m.process(&input[1..], &mut data), Err(INVALID));
    }
}
