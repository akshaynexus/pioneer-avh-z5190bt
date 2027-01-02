//! Experimental local file renderer built on the public OpenJOC packet API.
//! No phone projection, subscription service, authentication or device I/O.
use crate::{Result, Wave};
#[cfg(test)]
use crate::{Scene, Tuning, HEADROOM};
#[cfg(test)]
use avh_controls::dsp::dolby::{DolbyIeq, DolbyProfile};
use avh_controls::dsp::{
    cabin::Speakers,
    dolby::{regulator_soft_limit, DapProcessor, DialogueFilter, DolbyConfig},
};
use avh_state::spatial::Cabin;
pub use avh_state::spatial::Profile;
use avh_state::Settings;
use openjoc_api::{
    OpenJocConfig, OpenJocPacket, OpenJocPcmFrame, OpenJocSession, OpenJocStatus, RenderMode,
    ValidationProfile,
};
use std::{
    fs,
    io::{BufWriter, Read, Seek, Write},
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

struct RenderReport {
    units: usize,
    input_samples: u64,
    used_objects: bool,
}

fn render(
    data: &[u8],
    layout: &str,
    mut on_frame: impl FnMut(OpenJocPcmFrame) -> Result<()>,
) -> Result<RenderReport> {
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
    let mut used_objects = false;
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
        used_objects |= decoder.renders_decoded_objects();
        while let Some(pcm) = decoder.receive_frame() {
            on_frame(pcm)?
        }
    }
    decoder.drain()?;
    used_objects |= decoder.renders_decoded_objects();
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
    Ok(RenderReport {
        units: units.len(),
        input_samples: units.iter().map(|unit| u64::from(unit.samples)).sum(),
        used_objects,
    })
}

/// Offline export for the stock USB WAV parser. Use OpenJOC's stereo
/// speaker renderer directly so the receiver applies its own EQ only once.
fn usb_wave(data: &[u8], writer: impl Write + Seek) -> Result<RenderReport> {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: 48000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut wav = hound::WavWriter::new(writer, spec)?;
    let mut samples = 0u64;
    let report = render(data, "2.0", |frame| {
        if frame.sample_rate != spec.sample_rate
            || frame.channel_count != 2
            || frame.channel_labels != ["FL", "FR"]
            || frame.sample_count.checked_mul(2) != Some(frame.interleaved_f32.len())
        {
            return Err("Expected a 48 kHz stereo JOC render".into());
        }
        samples += frame.sample_count as u64;
        for x in frame.interleaved_f32 {
            // The renderer already applies linked gain. Retain 1 dB of
            // headroom for roundoff without independently clipping L/R.
            if !x.is_finite() || x.abs() > 1.001 {
                return Err("Invalid or over-range JOC sample".into());
            }
            wav.write_sample((x * 29204.0).round() as i16)?;
        }
        Ok(())
    })?;
    // Some repeated synthetic splice markers discard pending render blocks.
    // Do not publish a truncated song as a successful conversion.
    if samples < report.input_samples {
        return Err("JOC render shorter than the input timeline".into());
    }
    wav.finalize()?;
    Ok(report)
}

pub fn usb(input: &str, output: &str) -> Result<()> {
    let data = input_clip(input)?;
    let file = fs::File::create_new(output)?;
    let report = match usb_wave(&data, BufWriter::new(file)) {
        Ok(report) => report,
        Err(error) => {
            fs::remove_file(output)?;
            return Err(error);
        }
    };
    eprintln!(
        "{} access units, bound object panning observed: {}. USB output is stereo PCM.",
        report.units, report.used_objects
    );
    Ok(())
}
/// Read Dolby Atmos settings from `Settings` (defaults to `DolbyConfig::OFF` when unset).
pub fn dolby_config(s: &Settings) -> DolbyConfig {
    crate::dolby_config(s)
}

/// Multichannel Dolby Atmos DSP stage applied to discrete 5.1 / 5.1.4 PCM frames
/// prior to cabin speaker folding.
///
/// - Applies Dialogue Enhancer (2.2 kHz peaking + speech presence lift) directly on discrete `FC`.
/// - Applies Surround Boost directly on discrete `Ls`/`Rs` and `TFL`/`TFR`/`TBL`/`TBR` Heights.
/// - Runs `DapProcessor` (IEQ + Bass Enhancer + Leveler + Regulator) on `FL`/`FR` and `Ls`/`Rs`
///   without double-applying stereo virtualizer or M/S dialogue on discrete multichannel stems.
pub struct SpatialDolby {
    config: DolbyConfig,
    center_eq: DialogueFilter,
    center_gain: f32,
    surround_gain: f32,
    height_gain: f32,
    lfe_gain: f32,
    front_dap: DapProcessor,
    rear_dap: DapProcessor,
}

impl SpatialDolby {
    pub fn new(rate: u32, config: DolbyConfig) -> Result<Self> {
        if !config.valid() {
            return Err("Invalid Dolby configuration".into());
        }
        let center_eq = DialogueFilter::new(rate, config.dialogue_boost_db())
            .ok_or("Unsupported sample rate for Dolby spatial processor")?;
        let front_cfg = DolbyConfig {
            dialogue: 0,
            virtualizer: 0,
            ..config
        };
        let rear_cfg = DolbyConfig {
            dialogue: 0,
            bass_enhancer: false,
            virtualizer: 0,
            ..config
        };
        let front_dap = DapProcessor::new(rate, front_cfg)
            .ok_or("Unsupported sample rate for Dolby front DAP")?;
        let rear_dap = DapProcessor::new(rate, rear_cfg)
            .ok_or("Unsupported sample rate for Dolby rear DAP")?;
        Ok(Self {
            config,
            center_eq,
            center_gain: config.center_dialogue_gain(),
            surround_gain: config.surround_boost_gain(),
            height_gain: config.height_boost_gain(),
            lfe_gain: if config.is_active() && config.bass_enhancer {
                1.1885022 // +1.5 dB discrete LFE lift when Bass Enhancer is enabled
            } else {
                1.0
            },
            front_dap,
            rear_dap,
        })
    }

    pub fn config(&self) -> DolbyConfig {
        self.config
    }

    /// Process a single 5.1 (6-channel) or 5.1.4 (10-channel) frame into `out[..n]`.
    pub fn process<'a>(&mut self, channels: &[f32], out: &'a mut [f32; 10]) -> &'a [f32] {
        let n = channels.len().min(10);
        if !self.config.is_active() || !matches!(n, 6 | 10) {
            out[..n].copy_from_slice(&channels[..n]);
            return &out[..n];
        }

        // Front L/R through full front DAP (IEQ + Bass + Leveler + Regulator).
        let [fl, fr] = self.front_dap.tick(channels[0], channels[1]);
        out[0] = fl;
        out[1] = fr;

        // Discrete Center (FC): 2.2 kHz Dialogue Enhancer + speech presence boost + Regulator.
        let fc = self.center_eq.tick(channels[2]) * self.center_gain;
        out[2] = regulator_soft_limit(fc as f64) as f32;

        // Discrete LFE: optional Bass Enhancer lift + Regulator ceiling.
        out[3] = regulator_soft_limit((channels[3] * self.lfe_gain) as f64) as f32;

        // Discrete Surrounds (Ls, Rs): Surround Boost + IEQ/Regulator timbre match.
        let [ls, rs] = self.rear_dap.tick(
            channels[4] * self.surround_gain,
            channels[5] * self.surround_gain,
        );
        out[4] = ls;
        out[5] = rs;

        // Discrete Heights (TFL, TFR, TBL, TBR) for 5.1.4: Surround/Height Boost + Regulator.
        if n == 10 {
            for i in 6..10 {
                out[i] = regulator_soft_limit((channels[i] * self.height_gain) as f64) as f32;
            }
        }
        &out[..n]
    }
}

pub fn decode(input: &str, layout: &str, tuning: Option<Profile>, output: &str) -> Result<()> {
    decode_with_dolby(input, layout, tuning, DolbyConfig::OFF, output)
}
pub fn decode_with_dolby(
    input: &str,
    layout: &str,
    tuning: Option<Profile>,
    dolby: DolbyConfig,
    output: &str,
) -> Result<()> {
    let data = input_clip(input)?;
    let mut output_file = None;
    let mut mix = None;
    let mut dolby_stage: Option<SpatialDolby> = None;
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
                dolby_stage = Some(SpatialDolby::new(frame.sample_rate, dolby)?);
                &["FL", "FR", "LFE", "Ls", "Rs"][..]
            } else {
                labels.as_slice()
            };
            output_file = Some(Wave::new(output, frame.sample_rate, speakers)?);
            format = Some((frame.sample_rate, frame.channel_labels.clone()));
        }
        let file = output_file.as_mut().ok_or("Missing output writer")?;
        let mut scratch = [0.0f32; 10];
        for channels in frame.interleaved_f32.chunks_exact(n) {
            if !channels.iter().all(|x| x.is_finite()) {
                return Err("Non-finite decoder output".into());
            }
            if let Some(cabin) = &mut mix {
                let processed = if let Some(stage) = &mut dolby_stage {
                    stage.process(channels, &mut scratch)
                } else {
                    channels
                };
                file.push(&cabin.tick(processed))?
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
    let mut dolby = SpatialDolby::new(48000, dolby_config(&s))?;
    let mut change: Option<(Cabin, SpatialDolby, u32)> = None;
    let mut check = Instant::now();
    let data = input_clip(input)?;
    let mut bytes = Vec::with_capacity(4 * 1536);
    let mut scratch_cur = [0.0f32; 10];
    let mut scratch_next = [0.0f32; 10];
    render(&data, layout, |frame| {
        check_frame(&frame, layout)?;
        if frame.sample_rate != 48000 {
            return Err("The local JOC monitor expects 48 kHz".into());
        }
        if change.is_none() && check.elapsed() >= Duration::from_millis(50) {
            check = Instant::now();
            if let Ok(s) = Settings::load(settings) {
                let next = Profile::current(&s);
                let next_dolby = dolby_config(&s);
                if next != mixer.profile() || next_dolby != dolby.config() {
                    change = Some((
                        Cabin::new(48000, next)?,
                        SpatialDolby::new(48000, next_dolby)?,
                        0,
                    ));
                }
            }
        }
        bytes.clear();
        for input in frame.interleaved_f32.chunks_exact(frame.channel_count) {
            let cur = dolby.process(input, &mut scratch_cur);
            let mut speakers = Speakers(mixer.tick(cur));
            if let Some((next, next_dolby, step)) = &mut change {
                *step += 1;
                let u = *step as f32 / 1920.;
                let nxt = next_dolby.process(input, &mut scratch_next);
                speakers = speakers.blend(Speakers(next.tick(nxt)), u * u * (3. - 2. * u));
                if *step == 1920 {
                    let (new_cabin, new_dolby, _) = change.take().unwrap();
                    mixer = new_cabin;
                    dolby = new_dolby;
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
            assert_eq!(n.units, 6);
            assert!(received >= 6 * 1536);
            assert!(peak > 0.);
        }
        assert!(render(&CLIP[..23], "5.1", |_| Ok(())).is_err());
        assert!(render(CLIP, "5.1.9", |_| Ok(())).is_err());
    }
    #[test]
    fn usb_stereo_wave() {
        let mut out = std::io::Cursor::new(Vec::new());
        let report = usb_wave(CLIP, &mut out).unwrap();
        assert_eq!(report.input_samples, 6 * 1536);
        out.set_position(0);
        let mut wav = hound::WavReader::new(out).unwrap();
        assert_eq!(wav.spec().channels, 2);
        assert_eq!(wav.spec().sample_rate, 48000);
        assert_eq!(wav.spec().bits_per_sample, 16);
        assert_eq!(wav.spec().sample_format, hound::SampleFormat::Int);
        assert_eq!(wav.duration(), 9248);
        let peak = wav
            .samples::<i16>()
            .map(|s| s.unwrap().unsigned_abs())
            .max()
            .unwrap();
        assert!((1..=29234).contains(&peak));
        assert!(usb_wave(&CLIP[..23], std::io::Cursor::new(Vec::new())).is_err());
    }

    #[test]
    fn usb_follows_object_positions_and_rejects_a_broken_timeline() {
        const LEFT: &[u8] = include_bytes!("../../fixtures/openjoc/left.ec3");
        const RIGHT: &[u8] = include_bytes!("../../fixtures/openjoc/right.ec3");
        // Identical carriers and reconstruction coefficients, different OAMD x.
        let mut previous = Vec::new();
        for (channel, data) in [LEFT, RIGHT].into_iter().enumerate() {
            let mut out = std::io::Cursor::new(Vec::new());
            let report = usb_wave(data, &mut out).unwrap();
            assert!(report.used_objects);
            out.set_position(0);
            let mut wav = hound::WavReader::new(out).unwrap();
            assert_eq!(wav.duration(), 1568);
            let pcm: Vec<_> = wav.samples::<i16>().map(|s| s.unwrap()).collect();
            let mut active = Vec::new();
            for pair in pcm.as_chunks::<2>().0 {
                assert_eq!(pair[1 - channel], 0);
                active.push(pair[channel]);
            }
            assert!(active.iter().any(|&s| s != 0));
            if channel == 1 {
                assert_eq!(active, previous);
            }
            previous = active;
        }
        let repeated = LEFT.repeat(4);
        assert!(usb_wave(&repeated, std::io::Cursor::new(Vec::new())).is_err());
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
        for _ in 1..c.delay_samples() {
            assert_eq!(c.tick(&[0.; 6]), [0.; 5])
        }
        assert_eq!(c.tick(&[0.; 6])[2], -HEADROOM);
    }
    #[test]
    fn dolby_spatial_dialogue_center_and_surround_heights_boost() {
        let off_cfg = DolbyConfig::OFF;
        let movie_cfg = DolbyConfig {
            enabled: true,
            profile: DolbyProfile::Movie,
            ieq: DolbyIeq::Balanced,
            dialogue: 3,
            bass_enhancer: true,
            volume_leveler: false,
            virtualizer: 2,
        };
        assert_eq!(dolby_config(&Settings::default()), DolbyConfig::OFF);

        // 1) Inactive Dolby is bit-exact passthrough on 5.1.4.
        let mut stage_off = SpatialDolby::new(48000, off_cfg).unwrap();
        let sample = [0.1, -0.2, 0.3, 0.4, -0.5, 0.6, 0.15, -0.15, 0.25, -0.25];
        let mut buf = [0.0f32; 10];
        assert_eq!(stage_off.process(&sample, &mut buf), &sample[..]);

        // 2) Active Dolby Movie + Dialogue=3 boosts 2.2 kHz discrete Center (FC, index 2)
        //    and routes cleanly into front L/R without leaking into Ls/Rs.
        let mut stage_on = SpatialDolby::new(48000, movie_cfg).unwrap();
        let mut cabin_off = Cabin::new(48000, Profile::current(&Settings::default())).unwrap();
        let mut cabin_on = Cabin::new(48000, Profile::current(&Settings::default())).unwrap();
        let mut fc_energy_off = 0.0f64;
        let mut fc_energy_on = 0.0f64;
        for i in 0..48000 {
            let x =
                (2.0 * std::f64::consts::PI * 2200.0 * (i as f64) / 48000.0).sin() as f32 * 0.05;
            let frame = [0.0, 0.0, x, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
            let out_off = cabin_off.tick(&frame);
            let processed = stage_on.process(&frame, &mut buf);
            let out_on = cabin_on.tick(processed);
            assert_eq!(out_on[3], 0.0);
            assert_eq!(out_on[4], 0.0);
            if i >= 24000 {
                fc_energy_off += (out_off[0] as f64).powi(2);
                fc_energy_on += (out_on[0] as f64).powi(2);
            }
        }
        let fc_ratio = (fc_energy_on / fc_energy_off).sqrt();
        assert!(
            fc_ratio > 2.2,
            "Expected strong Dialogue Enhancer boost on discrete FC, got ratio {fc_ratio}"
        );

        // 3) Active Dolby Movie boosts discrete Ls/Rs and Height channels (TFL..TBR).
        for (lane, bus) in [(4, 3), (5, 4), (6, 0), (7, 1), (8, 3), (9, 4)] {
            let mut s_on = SpatialDolby::new(48000, movie_cfg).unwrap();
            let mut c_off = Cabin::new(48000, Profile::current(&Settings::default())).unwrap();
            let mut c_on = Cabin::new(48000, Profile::current(&Settings::default())).unwrap();
            let mut e_off = 0.0f64;
            let mut e_on = 0.0f64;
            for i in 0..24000 {
                let x = (2.0 * std::f64::consts::PI * 1000.0 * (i as f64) / 48000.0).sin() as f32
                    * 0.05;
                let mut frame = [0.0f32; 10];
                frame[lane] = x;
                let out_off = c_off.tick(&frame);
                let processed = s_on.process(&frame, &mut buf);
                let out_on = c_on.tick(processed);
                if i >= 12000 {
                    e_off += (out_off[bus] as f64).powi(2);
                    e_on += (out_on[bus] as f64).powi(2);
                }
            }
            let ratio = (e_on / e_off).sqrt();
            assert!(
                ratio > 1.25,
                "Expected Surround/Height Boost on lane {lane} (bus {bus}), got ratio {ratio}"
            );
        }

        // 4) Full-scale 5.1.4 sweep with maximum boosts never clips above 1.0 or emits NaN/Inf.
        let mut stage_max = SpatialDolby::new(48000, movie_cfg).unwrap();
        for i in 0..24000 {
            let t = i as f64 / 48000.0;
            let s1 = (2.0 * std::f64::consts::PI * 2200.0 * t).sin() as f32;
            let s2 = (2.0 * std::f64::consts::PI * 120.0 * t).sin() as f32;
            let full = [s1, -s1, s1, s2, s1, -s1, s1, s1, -s1, -s1];
            let out = stage_max.process(&full, &mut buf);
            for (ch, &v) in out.iter().enumerate() {
                assert!(v.is_finite(), "Non-finite on ch {ch} sample {i}");
                assert!(v.abs() <= 1.0, "Clipped on ch {ch} sample {i}: {v}");
            }
        }
    }
}
