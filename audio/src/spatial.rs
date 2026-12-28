//! Experimental local file renderer built on the public OpenJOC packet API.
//! No phone projection, subscription service, authentication or device I/O.
use crate::{Mixer, Result, Scene, Tuning, Wave, HEADROOM};
use avh_controls::dsp::cabin::{gain, Speakers};
use avh_state::Settings;
use openjoc_api::{
    OpenJocConfig, OpenJocPacket, OpenJocPcmFrame, OpenJocSession, OpenJocStatus, RenderMode,
    ValidationProfile,
};
use std::{
    f32::consts::FRAC_1_SQRT_2,
    fs,
    io::{Read, Write},
    time::{Duration, Instant},
};

const BED: [&str; 6] = ["FL", "FR", "FC", "LFE", "Ls", "Rs"];
const HEIGHT: [&str; 10] = [
    "FL", "FR", "FC", "LFE", "Ls", "Rs", "TFL", "TFR", "TBL", "TBR",
];

pub fn layout(s: &Settings) -> Result<&'static str> {
    if s.value("atmos_mode") != 0 {
        return Err(
            "Local JOC is off. Enable Auto in Spatial audio or use the stereo player.".into(),
        );
    }
    Ok(if s.value("joc_layout") == 0 {
        "5.1.4"
    } else {
        "5.1"
    })
}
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
    fn current(s: &Settings) -> Self {
        Self::new(s, (s.mixer.tuning(), s.scene()))
    }
}

fn input_clip(input: &str) -> Result<Vec<u8>> {
    const MAX_BYTES: u64 = 32 * 1024 * 1024;
    let mut data = Vec::new();
    fs::File::open(input)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut data)?;
    if data.len() as u64 > MAX_BYTES {
        return Err("Use a raw JOC test clip up to 32 MiB".into());
    }
    Ok(data)
}
fn check_frame(frame: &OpenJocPcmFrame, layout: &str) -> Result<()> {
    let expected = if layout == "5.1.4" {
        &HEIGHT[..]
    } else {
        &BED[..]
    };
    if frame.channel_count != expected.len()
        || frame.channel_labels != expected
        || frame.sample_count.checked_mul(expected.len()) != Some(frame.interleaved_f32.len())
        || !frame.interleaved_f32.iter().all(|s| s.is_finite())
    {
        return Err("Unexpected speaker layout or invalid PCM".into());
    }
    Ok(())
}

/// One FL/FR pair, two surround feeds and a dedicated sub bus. Center folds
/// to the front pair. The decoder already gives an LFE track, so it is only
/// routed once. The two independent splits run with the same tuning but independent state.
struct Cabin {
    front: Box<Mixer>,
    rear: Box<Mixer>,
    profile: Profile,
}
impl Cabin {
    fn new(rate: u32, profile: Profile) -> Result<Self> {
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
    fn tick(&mut self, channels: &[f32]) -> [f32; 5] {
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
fn render(
    data: &[u8],
    layout: &str,
    mut on_frame: impl FnMut(OpenJocPcmFrame) -> Result<()>,
) -> Result<usize> {
    if !matches!(layout, "2.0" | "5.1" | "5.1.2" | "5.1.4" | "7.1.4") {
        return Err("Unsupported lab layout".into());
    }
    let config = OpenJocConfig {
        render_mode: RenderMode::Speaker,
        speaker_layout: layout.to_owned(),
        validation_profile: ValidationProfile::Auto,
        ..Default::default()
    };
    let mut decoder = OpenJocSession::new(config)?;
    let frames = openjoc_eac3::index_syncframes(data)?;
    let units = openjoc_eac3::group_access_units(&frames)?;
    if units.is_empty() {
        return Err("Expected a raw E-AC-3 JOC file".into());
    }
    for unit in &units {
        let first = &frames[unit.first_frame];
        let last = &frames[unit.first_frame + unit.frame_count - 1];
        let packet = &data[first.offset..last.offset + last.header.frame_size];
        let status = decoder.push_packet(OpenJocPacket {
            data: packet,
            pts_samples: None,
            discontinuity: false,
            preroll: false,
        })?;
        if status == OpenJocStatus::OutputPending {
            return Err("Unexpected pending output".into());
        }
        while let Some(pcm) = decoder.receive_frame() {
            on_frame(pcm)?
        }
    }
    decoder.drain()?;
    while let Some(pcm) = decoder.receive_frame() {
        on_frame(pcm)?
    }
    if !decoder.is_drained() {
        return Err("Incomplete decoder drain".into());
    }
    let diagnostics = decoder.diagnostics();
    let objects = diagnostics
        .oamd_total_object_count()
        .ok_or("No JOC object metadata was decoded")?;
    eprintln!(
        "OpenJOC experimental speaker render. {} access units, {} OAMD entries, layout {layout}.",
        units.len(),
        objects
    );
    Ok(units.len())
}
pub fn decode(input: &str, layout: &str, tuning: Option<Profile>, output: &str) -> Result<()> {
    let data = input_clip(input)?;
    let mut output_file = None;
    let mut mix = None;
    let mut format = None;
    if tuning.is_some() && !matches!(layout, "5.1" | "5.1.4") {
        return Err("Cabin input must be a 5.1 or 5.1.4 render".into());
    }
    render(&data, layout, |frame| {
        if tuning.is_some() {
            check_frame(&frame, layout)?;
        }
        let n = frame.channel_count;
        if n == 0
            || frame.channel_labels.len() != n
            || frame.interleaved_f32.len() != frame.sample_count * n
        {
            return Err("Unexpected PCM dimensions".into());
        }
        if let Some((rate, ref channels)) = format {
            if rate != frame.sample_rate || channels != &frame.channel_labels {
                return Err("Midstream layout change".into());
            }
        } else {
            let labels: Vec<&str> = frame.channel_labels.iter().map(String::as_str).collect();
            let speakers = if let Some(t) = tuning {
                mix = Some(Cabin::new(frame.sample_rate, t)?);
                &["FL", "FR", "LFE", "Ls", "Rs"][..]
            } else {
                labels.as_slice()
            };
            output_file = Some(Wave::new(output, frame.sample_rate, speakers)?);
            format = Some((frame.sample_rate, frame.channel_labels.clone()));
        }
        let file = output_file.as_mut().ok_or("Missing output writer")?;
        for channels in frame.interleaved_f32.chunks_exact(n) {
            if !channels.iter().all(|x| x.is_finite()) {
                return Err("Non-finite decoder output".into());
            }
            if let Some(cabin) = &mut mix {
                file.push(&cabin.tick(channels))?
            } else {
                file.push(channels)?
            }
        }
        Ok(())
    })?;
    output_file.ok_or("No output produced")?.finish()
}
/// Use the same cabin mix as the multichannel WAV exporter, with a bounded
/// stereo PCM monitor. No diagnostic text is ever written to the PCM pipe.
pub fn monitor(input: &str, settings: &str, mut output: impl Write) -> Result<()> {
    let s = Settings::load(settings)?;
    let layout = layout(&s)?;
    let mut mixer = Cabin::new(48000, Profile::current(&s))?;
    let mut change: Option<(Cabin, u32)> = None;
    let mut check = Instant::now();
    let data = input_clip(input)?;
    let mut bytes = Vec::with_capacity(4 * 1536);
    render(&data, layout, |frame| {
        check_frame(&frame, layout)?;
        if frame.sample_rate != 48000 {
            return Err("The local JOC monitor expects 48 kHz".into());
        }
        if change.is_none() && check.elapsed() >= Duration::from_millis(50) {
            check = Instant::now();
            if let Ok(s) = Settings::load(settings) {
                let next = Profile::current(&s);
                if next != mixer.profile {
                    change = Some((Cabin::new(48000, next)?, 0));
                }
            }
        }
        bytes.clear();
        for input in frame.interleaved_f32.chunks_exact(frame.channel_count) {
            let mut speakers = Speakers(mixer.tick(input));
            if let Some((next, step)) = &mut change {
                *step += 1;
                let u = *step as f32 / 1920.;
                speakers = speakers.blend(Speakers(next.tick(input)), u * u * (3. - 2. * u));
                if *step == 1920 {
                    mixer = change.take().unwrap().0;
                }
            }
            let mut pcm = [0; 4];
            crate::live::Routing::Stereo.write(speakers, &mut pcm);
            bytes.extend(pcm);
        }
        output.write_all(&bytes)?;
        output.flush()?;
        Ok(())
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const CLIP: &[u8] = include_bytes!("../../fixtures/openjoc/timestamps.ec3");
    #[test]
    fn known_joc() {
        for (layout, channels) in [
            ("2.0", 2),
            ("5.1", 6),
            ("5.1.2", 8),
            ("5.1.4", 10),
            ("7.1.4", 12),
        ] {
            let mut received = 0;
            let mut peak = 0f32;
            let n = render(CLIP, layout, |frame| {
                assert_eq!(frame.channel_count, channels);
                assert_eq!(frame.sample_rate, 48000);
                assert_eq!(frame.interleaved_f32.len(), channels * frame.sample_count);
                for x in frame.interleaved_f32 {
                    assert!(x.is_finite());
                    peak = peak.max(x.abs());
                }
                received += frame.sample_count;
                Ok(())
            })
            .unwrap();
            assert_eq!(n, 6);
            assert!(received >= 6 * 1536);
            assert!(peak > 0.);
        }
        assert!(render(&CLIP[..23], "5.1", |_| Ok(())).is_err());
        assert!(render(CLIP, "5.1.9", |_| Ok(())).is_err());
    }
    #[test]
    fn controls_match_their_channels() {
        let mut s = Settings::default();
        assert_eq!(layout(&s).unwrap(), "5.1.4");
        let check = |s: &Settings, lane: usize| {
            let mut sample = [0.; 10];
            sample[lane] = 1.;
            let mut c = Cabin::new(48000, Profile::current(s)).unwrap();
            c.tick(&sample)
        };
        for (k, lane, bus) in [
            ("height_db", 6, 0),
            ("height_db", 7, 1),
            ("height_db", 8, 3),
            ("height_db", 9, 4),
            ("center_db", 2, 0),
            ("surround_db", 4, 3),
            ("surround_db", 5, 4),
        ] {
            let flat = check(&s, lane);
            assert!(flat[bus] > 0.);
            if lane != 2 {
                assert!(flat.iter().enumerate().all(|(i, x)| i == bus || *x == 0.));
            }
            assert!(s.set(k, -6));
            let quiet = check(&s, lane);
            assert!((quiet[bus] / flat[bus] - 0.5011872).abs() < 0.0001);
            assert_eq!(check(&s, 0), [HEADROOM, 0., 0., 0., 0.]);
            s.set(k, 0);
        }
        s.set("joc_layout", 1);
        assert_eq!(layout(&s).unwrap(), "5.1");
        s.set("atmos_mode", 1);
        assert!(layout(&s).is_err());
    }
    #[test]
    fn discrete_buses() {
        let mut t = Tuning {
            sub_enabled: true,
            ..Tuning::FLAT
        };
        let cabin =
            || Cabin::new(48000, Profile::new(&Settings::default(), (t, Scene::FLAT))).unwrap();
        let sub = cabin().tick(&[0., 0., 0., 1., 0., 0.]);
        assert_eq!(sub, [0., 0., HEADROOM, 0., 0.]);
        let center = cabin().tick(&[0., 0., 1., 0., 0., 0.]);
        assert_eq!(center[0], center[1]);
        assert!(center[0] > 0.);
        assert_eq!(center[3..], [0., 0.]);
        let left = cabin().tick(&[0., 0., 0., 0., 1., 0.]);
        assert_eq!(left[0..2], [0., 0.]);
        assert!(left[3] > 0.);
        assert_eq!(left[4], 0.);
        t.reversed = true;
        t.delay = 14;
        let mut c =
            Cabin::new(48000, Profile::new(&Settings::default(), (t, Scene::FLAT))).unwrap();
        assert_eq!(c.tick(&[0., 0., 0., 1., 0., 0.]), [0.; 5]);
        for _ in 1..c.front.delay_samples() {
            assert_eq!(c.tick(&[0.; 6]), [0.; 5])
        }
        assert_eq!(c.tick(&[0.; 6])[2], -HEADROOM);
    }
}
