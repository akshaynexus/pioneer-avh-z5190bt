//! Interleaved stereo S16LE input, S16LE or stereo S24_LE output.
//! Reload complete panel snapshots in a worker. Keep the output layout fixed.
use super::{dolby_config, Result, Tuning, HEADROOM};
use avh_controls::dsp::{
    cabin::{Mixer, Scene, Speakers},
    dolby::DolbyConfig,
};
use avh_state::Settings;
use std::{
    fs,
    io::{self, Read, Write},
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};

#[derive(Clone, Copy)]
pub(crate) enum Routing {
    Stereo,
    Stereo24,
    Split,
    Sub,
    Cabin,
}
impl Routing {
    fn parse(mode: &str) -> Result<Self> {
        match mode {
            "stereo" => Ok(Self::Stereo),
            "stereo24" => Ok(Self::Stereo24),
            "2.1" => Ok(Self::Split),
            "4.1" => Ok(Self::Cabin),
            "sub" => Ok(Self::Sub),
            _ => Err("Select stereo, stereo24, 2.1, 4.1 or sub".into()),
        }
    }
    pub(crate) fn write(self, s: Speakers, out: &mut [u8]) -> usize {
        fn pack(n: f32) -> [u8; 2] {
            ((n * 32768.).round().clamp(-32768., 32767.) as i16).to_le_bytes()
        }
        let f = s.stereo_pair();
        let values = match self {
            Self::Stereo | Self::Stereo24 => [f.left + f.sub, f.right + f.sub, 0., 0., 0.],
            Self::Split => [f.left, f.right, f.sub, 0., 0.],
            Self::Sub => [f.sub, 0., 0., 0., 0.],
            Self::Cabin => s.0,
        };
        let channels = match self {
            Self::Stereo => 2,
            Self::Stereo24 => {
                // Gerda ALSA S24_LE stores each signed sample in the low
                // 24 bits of a four-byte slot. Quantize only after mixing.
                for (dst, sample) in out[..8].as_chunks_mut::<4>().0.iter_mut().zip(values) {
                    let n = (sample * 8_388_608.).round().clamp(-8_388_608., 8_388_607.);
                    *dst = (n as i32).to_le_bytes();
                }
                return 8;
            }
            Self::Split => 3,
            Self::Sub => 1,
            Self::Cabin => 5,
        };
        for (dest, value) in out
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .take(channels)
            .zip(values)
        {
            dest.copy_from_slice(&pack(value))
        }
        channels * 2
    }
}
struct Live {
    current: Box<Mixer>,
    incoming: Option<Box<Mixer>>,
    at: u32,
    duration: u32,
}
impl Live {
    fn new(t: Tuning, rate: u32, scene: Scene, dolby: DolbyConfig) -> Result<Self> {
        Ok(Self {
            current: Box::new(
                Mixer::new_with_dolby(rate, t, scene, dolby)
                    .ok_or("Unsupported sample rate or speaker configuration")?,
            ),
            incoming: None,
            at: 0,
            duration: rate / 25,
        })
    }
    fn start(&mut self, new: Box<Mixer>) {
        self.incoming = Some(new);
        self.at = 0;
    }
    fn tick(&mut self, l: f32, r: f32) -> Speakers {
        let a = self.current.tick(l, r);
        let Some(fresh) = &mut self.incoming else {
            return a;
        };
        let b = fresh.tick(l, r);
        self.at += 1;
        let delta = self.at as f32 / self.duration as f32;
        // Interpolate entire signal paths, never the recursive coefficients.
        let w = delta * delta * (3. - 2. * delta);
        if self.at >= self.duration {
            self.current = self.incoming.take().unwrap()
        }
        a.blend(b, w)
    }
}
fn pump(
    mut input: impl Read,
    mut output: impl Write,
    mut dsp: Live,
    mode: Routing,
    changes: &Receiver<Box<Mixer>>,
) -> Result<()> {
    let mut buf = [0u8; 1024];
    let mut pcm = [0u8; 256 * 10];
    let mut pending = 0;
    loop {
        let n = match input.read(&mut buf[pending..]) {
            Ok(v) => v,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        };
        if n == 0 {
            if pending != 0 {
                return Err("Incomplete stereo frame".into());
            }
            output.flush()?;
            return Ok(());
        }
        if dsp.incoming.is_none() {
            if let Ok(new) = changes.try_recv() {
                dsp.start(new)
            }
        }
        let len = n + pending;
        let mut offset = 0;
        for frame in buf[..len].as_chunks::<4>().0 {
            let to_float = |x, y| f32::from(i16::from_le_bytes([x, y])) * (HEADROOM / 32768.);
            let value = dsp.tick(to_float(frame[0], frame[1]), to_float(frame[2], frame[3]));
            offset += mode.write(value, &mut pcm[offset..]);
        }
        if offset > 0 {
            output.write_all(&pcm[..offset])?;
            output.flush()?
        }
        pending = len % 4;
        buf.copy_within(len - pending..len, 0);
    }
}

#[cfg(feature = "airplay")]
#[path = "airplay.rs"]
pub mod airplay;

/// PCM is binary. Stdout's line writer scans for 0x0a and may split a
/// single access unit into two writes. A duplicate of the same descriptor
/// sends each block immediately without holding any data for the next one.
pub(crate) fn pcm_output() -> io::Result<fs::File> {
    use std::os::fd::AsFd;
    Ok(fs::File::from(io::stdout().as_fd().try_clone_to_owned()?))
}

pub fn run(path: &str, rate: u32, mode: &str) -> Result<()> {
    run_with(path, rate, mode, |dsp, mode, rx| {
        pump(io::stdin().lock(), pcm_output()?, dsp, mode, rx)
    })
}

fn run_with(
    path: &str,
    rate: u32,
    mode: &str,
    process: impl FnOnce(Live, Routing, &Receiver<Box<Mixer>>) -> Result<()>,
) -> Result<()> {
    let mode = Routing::parse(mode)?;
    let settings = Settings::load(path)?;
    let mut tuning = (
        settings.mixer.tuning(),
        settings.scene(),
        dolby_config(&settings),
    );
    let dsp = Live::new(tuning.0, rate, tuning.1, tuning.2)?;
    let (tx, rx) = mpsc::sync_channel(1);
    let (stop, wait) = mpsc::channel::<()>();
    thread::scope(|scope| -> Result<()> {
        let worker = scope.spawn(move || {
            use std::os::unix::fs::MetadataExt;
            let mut last = None;
            while let Err(mpsc::RecvTimeoutError::Timeout) =
                wait.recv_timeout(Duration::from_millis(80))
            {
                let Ok(meta) = fs::metadata(path) else {
                    continue;
                };
                let version = (meta.ino(), meta.mtime(), meta.mtime_nsec(), meta.len());
                if Some(version) == last {
                    continue;
                }
                let Ok(settings) = Settings::load(path) else {
                    continue;
                };
                let next = (
                    settings.mixer.tuning(),
                    settings.scene(),
                    dolby_config(&settings),
                );
                if next != tuning {
                    let Some(fresh) = Mixer::new_with_dolby(rate, next.0, next.1, next.2) else {
                        continue;
                    };
                    if tx.try_send(Box::new(fresh)).is_err() {
                        continue;
                    }
                    tuning = next;
                }
                last = Some(version);
            }
        });
        let result = process(dsp, mode, &rx);
        let _ = stop.send(());
        worker.join().map_err(|_| "Preset worker stopped")?;
        result
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    struct ByteReader<'a>(&'a [u8]);
    impl Read for ByteReader<'_> {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            self.0.read(&mut b[..1])
        }
    }
    #[test]
    fn stereo24_saturates_and_sign_extends_each_four_byte_slot() {
        let route = Routing::parse("stereo24").unwrap();
        for (l, r, sub, expected) in [
            (1., -1., 0., [8_388_607, -8_388_608]),
            (2., -2., 0., [8_388_607, -8_388_608]),
            (0.25, -0.5, 0.125, [3_145_728, -3_145_728]),
            (0.5 / 8_388_608., -0.5 / 8_388_608., 0., [1, -1]),
        ] {
            let mut out = [0xa5; 10];
            assert_eq!(route.write(Speakers([l, r, sub, l, r]), &mut out), 8);
            assert_eq!(&out[..4], &i32::to_le_bytes(expected[0]));
            assert_eq!(&out[4..8], &i32::to_le_bytes(expected[1]));
            assert_eq!(out[8..], [0xa5; 2]);
        }
    }
    #[test]
    fn chunks_preserve_channels_and_refuse_truncation() {
        let (_tx, rx) = mpsc::channel();
        let bytes = [0, 64, 0, 192].repeat(50);
        for (routing, channels) in [
            (Routing::Stereo, 2),
            (Routing::Split, 3),
            (Routing::Sub, 1),
            (Routing::Cabin, 5),
        ] {
            let mut output = vec![];
            pump(
                ByteReader(&bytes),
                &mut output,
                Live::new(Tuning::FLAT, 48000, Scene::FLAT, DolbyConfig::OFF).unwrap(),
                routing,
                &rx,
            )
            .unwrap();
            assert_eq!(output.len(), 50 * 2 * channels);
            if channels >= 2 {
                assert_eq!(i16::from_le_bytes(output[..2].try_into().unwrap()), 3113);
                assert_eq!(i16::from_le_bytes(output[2..4].try_into().unwrap()), -3113);
            } else {
                assert_eq!(output, vec![0; 100])
            }
        }
        assert!(pump(
            ByteReader(&bytes[1..]),
            Vec::new(),
            Live::new(Tuning::FLAT, 48000, Scene::FLAT, DolbyConfig::OFF).unwrap(),
            Routing::Stereo,
            &rx
        )
        .is_err());
    }
    #[test]
    fn saved_crossover_and_taps_reach_the_live_split_outputs() {
        let mut s = Settings::default();
        s.mixer.set_sub(1);
        s.set("pcm_shape", 1);
        s.set("pcm_slope", 1);
        s.set("pcm_left", 15);
        s.set("pcm_right", 30);
        s.save_sound();
        s.reset_sound();
        assert_eq!(s.delay_ms(0), 0.);
        assert!(s.load_sound());
        let s = Settings::parse(&s.encode().unwrap()).unwrap();
        assert_eq!([s.delay_ms(0), s.delay_ms(1)], [1.5, 3.]);
        let (_tx, rx) = mpsc::channel();
        let mut samples = [0u8; 3000 * 4];
        for frame in samples.as_chunks_mut::<4>().0.iter_mut().take(10) {
            frame.copy_from_slice(&[0, 64, 0, 64]);
        }
        let mut split = Vec::new();
        for (routing, channels) in [(Routing::Split, 3), (Routing::Cabin, 5)] {
            let mut output = Vec::new();
            let dsp = Live::new(s.mixer.tuning(), 48000, s.scene(), dolby_config(&s)).unwrap();
            pump(&samples[..], &mut output, dsp, routing, &rx).unwrap();
            let frames: Vec<_> = output.chunks_exact(channels * 2).collect();
            for (ch, tap) in [(0, 72), (1, 144)] {
                let first = frames.iter().position(|f| f[ch * 2..ch * 2 + 2] != [0, 0]);
                assert_eq!(first, Some(tap));
            }
            assert!(frames[..72].iter().any(|f| f[4..6] != [0, 0]));
            if channels == 3 {
                split = output;
            } else {
                for (a, b) in split.as_chunks::<6>().0.iter().zip(frames) {
                    assert_eq!(a, &b[..6]);
                    assert_eq!(&b[..4], &b[6..]);
                }
            }
        }
    }

    #[test]
    fn transition_is_continuous_and_finishes() {
        let mut dsp = Live::new(Tuning::FLAT, 48000, Scene::FLAT, DolbyConfig::OFF).unwrap();
        dsp.start(Box::new(
            Mixer::new(
                48000,
                Tuning {
                    width: 0,
                    ..Tuning::FLAT
                },
                Scene::FLAT,
            )
            .unwrap(),
        ));
        let mut last = 1.;
        for _ in 0..1920 {
            let f = dsp.tick(1., -1.).stereo_pair();
            assert!(last >= f.left && last - f.left < 0.001);
            last = f.left;
        }
        assert!(dsp.incoming.is_none());
        assert_eq!(last, 0.);
    }
}
