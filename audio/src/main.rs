//! Streaming PCM and optional E-AC-3 JOC rendering. No sound device or network access.
mod live;
#[cfg(feature = "joc")]
mod spatial;
mod wave;
use avh_controls::{
    dsp::{
        cabin::{Mixer, Scene},
        dolby::{DolbyConfig, DolbyIeq, DolbyProfile},
    },
    Tuning,
};
#[cfg(test)]
use serde_json::Value;
use std::env;
use wave::Wave;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const USAGE: &str = "avh-audio tune INPUT.wav SETTINGS.json A|B stereo|2.1|4.1|sub OUTPUT.wav
avh-audio stream SETTINGS.json RATE stereo|stereo24|2.1|4.1|sub < stereo-s16le.pcm > output.pcm
avh-audio airplay SETTINGS.json alac16|alac24|aac-lc RATE stereo|stereo24|2.1|4.1|sub < framed-audio > output.pcm
avh-audio joc INPUT.ec3 2.0|5.1|5.1.2|5.1.4|7.1.4 OUTPUT.wav
avh-audio joc-usb INPUT.ec3 OUTPUT.wav
avh-audio cabin INPUT.ec3 SETTINGS.json A|B OUTPUT.wav
avh-audio monitor INPUT.ec3 SETTINGS.json > stereo-s16le-48k.pcm
stereo24 writes signed 24-bit stereo in four-byte little-endian slots. Other pipe outputs use S16LE.
Use --features airplay for framed audio and --features joc for the last four. Output must be a new file.";
use avh_state::spatial::HEADROOM;
pub(crate) fn dolby_config(s: &avh_state::Settings) -> DolbyConfig {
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

fn preset_with_dolby(path: &str, slot: &str) -> Result<(Tuning, Scene, DolbyConfig)> {
    let s = avh_state::Settings::load(path)?;
    let dolby = dolby_config(&s);
    let (t, scene) = select(s, slot)?;
    Ok((t, scene, dolby))
}

fn select(mut settings: avh_state::Settings, slot: &str) -> Result<(Tuning, Scene)> {
    settings.mixer.select_slot(match slot {
        "A" => 0,
        "B" => 1,
        _ => return Err("Choose A or B".into()),
    });
    Ok((settings.mixer.tuning(), settings.scene()))
}
#[cfg(test)]
fn parse_settings(value: &Value, slot: &str) -> Result<(Tuning, Scene)> {
    select(
        avh_state::Settings::parse(&serde_json::to_vec(value)?)?,
        slot,
    )
}

fn tune(
    input: &str,
    (t, scene, dolby): (Tuning, Scene, DolbyConfig),
    mode: &str,
    output: &str,
) -> Result<()> {
    let labels: &[&str] = match mode {
        "stereo" => &["FL", "FR"],
        "2.1" => &["FL", "FR", "LFE"],
        "4.1" => &["FL", "FR", "LFE", "Ls", "Rs"],
        "sub" => &["FC"],
        _ => return Err(USAGE.into()),
    };
    if matches!(mode, "2.1" | "sub") && !t.sub_enabled {
        return Err("This preset has its subwoofer off".into());
    }
    let mut reader = hound::WavReader::open(input)?;
    let fmt = reader.spec();
    if fmt.channels != 2 {
        return Err("Choose a stereo input WAV".into());
    }
    let rate = fmt.sample_rate;
    let mut dsp = Mixer::new_with_dolby(rate, t, scene, dolby).ok_or("Unsupported sample rate")?;
    let mut out = Wave::new(output, rate, labels)?;
    let mut feed = |left: f32, right: f32| -> Result<()> {
        if !left.is_finite() || !right.is_finite() {
            return Err("Non-finite input".into());
        }
        let all = dsp.tick(left * HEADROOM, right * HEADROOM);
        let frame = all.stereo_pair();
        match mode {
            "4.1" => out.push(&all.0),
            "2.1" => out.push(&[frame.left, frame.right, frame.sub]),
            "sub" => out.push(&[frame.sub]),
            _ => out.push(&frame.monitor(false)),
        }
    };
    fn pairs(
        mut iter: impl Iterator<Item = hound::Result<f32>>,
        mut send: impl FnMut(f32, f32) -> Result<()>,
    ) -> Result<()> {
        while let Some(l) = iter.next() {
            send(l?, iter.next().ok_or("Unpaired channel")??)?
        }
        Ok(())
    }
    match (fmt.sample_format, fmt.bits_per_sample) {
        (hound::SampleFormat::Float, 32) => pairs(reader.samples::<f32>(), &mut feed)?,
        (hound::SampleFormat::Int, bits @ (8 | 16 | 24 | 32)) => {
            let factor = (1u32 << (bits - 1)) as f32;
            pairs(
                reader
                    .samples::<i32>()
                    .map(|r| r.map(|x| x as f32 / factor)),
                &mut feed,
            )?;
        }
        _ => return Err("Expected 8/16/24/32-bit PCM or float32 WAV".into()),
    }
    println!("Tuned at input gain {HEADROOM} without the browser compressor.");
    out.finish()
}
fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    match *args.as_slice() {
        #[cfg(feature = "airplay")]
        ["airplay", settings, format, rate, mode] => {
            live::airplay::run(settings, format, rate.parse()?, mode)
        }
        ["stream", settings, rate, mode] => live::run(settings, rate.parse()?, mode),
        ["tune", input, settings, slot, mode, output] => {
            tune(input, preset_with_dolby(settings, slot)?, mode, output)
        }
        #[cfg(feature = "joc")]
        ["joc", input, layout, output] => spatial::decode(input, layout, None, output),
        #[cfg(feature = "joc")]
        ["joc-usb", input, output] => spatial::usb(input, output),
        #[cfg(feature = "joc")]
        ["cabin", input, settings, slot, output] => {
            let s = avh_state::Settings::load(settings)?;
            let layout = spatial::layout(&s)?;
            let dolby = spatial::dolby_config(&s);
            let profile = spatial::Profile::new(&s, select(s.clone(), slot)?);
            spatial::decode_with_dolby(input, layout, Some(profile), dolby, output)
        }
        #[cfg(feature = "joc")]
        ["monitor", input, settings] => spatial::monitor(input, settings, live::pcm_output()?),
        [] | ["-h"] | ["--help"] => {
            println!("{USAGE}");
            Ok(())
        }
        _ => Err(USAGE.into()),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presets() {
        let mut data: Value =
            serde_json::from_slice(include_bytes!("../../fixtures/avh-settings.json")).unwrap();
        let a = parse_settings(&data, "A").unwrap().0;
        let b = parse_settings(&data, "B").unwrap().0;
        assert_eq!((a.sub_enabled, a.cutoff, a.gains[0]), (true, 5, 4));
        assert_eq!(b, Tuning::FLAT);
        data["bass"][0]["hz"] = Value::from(250);
        assert!(parse_settings(&data, "A").is_err());
        data["bass"][0]["index"] = Value::from(255);
        assert!(parse_settings(&data, "A").is_err());
        data["curves"][1][1] = Value::from(3);
        assert!(parse_settings(&data, "B").is_err());
    }
}
