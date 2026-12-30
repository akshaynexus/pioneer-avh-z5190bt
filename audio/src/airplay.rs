//! Buffered stereo at LIVI's AirplayMedia::push_buffered boundary. The sender
//! session supplies one scheduled access unit at a time, via a local pipe.
//! Neither network packets nor MP4/ADTS containers belong on this interface.
use super::{run_with, Result, HEADROOM};
use std::io::{self, Read, Write};
use symphonia_codec_aac::AacDecoder;
use symphonia_codec_alac::AlacDecoder;
use symphonia_core::{
    audio::SampleBuffer,
    codecs::{CodecParameters, Decoder, DecoderOptions, CODEC_TYPE_AAC, CODEC_TYPE_ALAC},
    formats::Packet,
};

const ALAC_FRAMES: usize = 352;
const AAC_FRAMES: usize = 1024;
const MAX_BYTES: usize = 64 * 1024;

struct Stream {
    decoder: Box<dyn Decoder>,
    rate: u32,
    max_frames: usize,
    samples: Option<SampleBuffer<f32>>,
}

impl Stream {
    fn open(format: &str, rate: u32) -> Result<Self> {
        let index: u16 = match rate {
            44100 => 4,
            48000 => 3,
            _ => return Err("Expected 44100 or 48000 Hz".into()),
        };
        let mut params = CodecParameters::new();
        params.with_sample_rate(rate);
        let options = DecoderOptions::default();
        let (decoder, max_frames): (Box<dyn Decoder>, usize) = match format {
            "alac16" | "alac24" => {
                // Raw 24-byte ALACSpecificConfig, without the MP4 atom header.
                let bits = if format == "alac24" { 24 } else { 16 };
                let mut config = [0u8; 24];
                config[..4].copy_from_slice(&(ALAC_FRAMES as u32).to_be_bytes());
                config[4..12].copy_from_slice(&[0, bits, 40, 10, 14, 2, 0, 255]);
                config[20..].copy_from_slice(&rate.to_be_bytes());
                params
                    .for_codec(CODEC_TYPE_ALAC)
                    .with_extra_data(Box::new(config));
                (
                    Box::new(AlacDecoder::try_new(&params, &options)?),
                    ALAC_FRAMES,
                )
            }
            "aac-lc" => {
                // AudioSpecificConfig for AAC LC and a stereo pair.
                let config = (2u16 << 11) | (index << 7) | (2 << 3);
                params
                    .for_codec(CODEC_TYPE_AAC)
                    .with_extra_data(Box::new(config.to_be_bytes()));
                (
                    Box::new(AacDecoder::try_new(&params, &options)?),
                    AAC_FRAMES,
                )
            }
            _ => return Err("Expected alac16, alac24 or aac-lc".into()),
        };
        Ok(Self {
            decoder,
            rate,
            max_frames,
            samples: None,
        })
    }

    fn decode(&mut self, packet: &Packet) -> Result<&[f32]> {
        if self.max_frames == ALAC_FRAMES {
            check_alac(packet.buf())?;
        }
        let audio = self.decoder.decode(packet)?;
        let spec = *audio.spec();
        if spec.channels.count() != 2
            || spec.rate != self.rate
            || audio.frames() == 0
            || audio.frames() > self.max_frames
        {
            return Err("Unexpected decoded stereo format or length".into());
        }
        let samples = self
            .samples
            .get_or_insert_with(|| SampleBuffer::new(self.max_frames as u64, spec));
        samples.copy_interleaved_ref(audio);
        Ok(samples.samples())
    }
}

fn check_alac(buf: &[u8]) -> Result<()> {
    // Stereo pair element, then instance tag, 12 reserved bits, partial flag.
    // Reject oversized partial frames before entering the fixed-size decoder.
    if buf.len() < 3 || buf[0] >> 5 != 1 {
        return Err("Expected a stereo ALAC pair".into());
    }
    if buf[2] & 0x10 != 0 {
        let word: [u8; 5] = buf.get(2..7).ok_or("Short ALAC header")?.try_into()?;
        let frames = (u32::from_be_bytes(word[..4].try_into()?) << 7) | u32::from(word[4] >> 1);
        if !(1..=ALAC_FRAMES as u32).contains(&frames) {
            return Err("Invalid ALAC frame length".into());
        }
    }
    Ok(())
}

// u32 network byte order followed by exactly one raw codec frame. A clean
// close between units is distinct from a disconnect in a header or payload.
fn next_packet(input: &mut impl Read, pts: u64) -> Result<Option<Packet>> {
    let mut header = [0u8; 4];
    loop {
        match input.read(&mut header[..1]) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Ok(0) => return Ok(None),
            Ok(_) => break,
            Err(e) => return Err(e.into()),
        }
    }
    input.read_exact(&mut header[1..])?;
    let len = u32::from_be_bytes(header) as usize;
    if !(1..=MAX_BYTES).contains(&len) {
        return Err("Invalid buffered audio packet size".into());
    }
    let mut bytes = vec![0; len].into_boxed_slice();
    input.read_exact(&mut bytes)?;
    Ok(Some(Packet::new_from_boxed_slice(0, pts, 0, bytes)))
}

pub fn run(path: &str, format: &str, rate: u32, mode: &str) -> Result<()> {
    let mut stream = Stream::open(format, rate)?;
    run_with(path, rate, mode, |mut dsp, route, changes| {
        let mut input = io::stdin().lock();
        let mut output = io::stdout().lock();
        let mut pcm = vec![0u8; stream.max_frames * 10];
        let mut pts = 0;
        while let Some(packet) = next_packet(&mut input, pts)? {
            let block = stream.decode(&packet)?;
            if dsp.incoming.is_none() {
                if let Ok(next) = changes.try_recv() {
                    dsp.start(next);
                }
            }
            let mut used = 0;
            for &[l, r] in block.as_chunks::<2>().0 {
                let frame = dsp.tick(l * HEADROOM, r * HEADROOM);
                used += route.write(frame, &mut pcm[used..]);
            }
            output.write_all(&pcm[..used])?;
            output.flush()?;
            pts += (block.len() / 2) as u64;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_stereo_formats_only() {
        for rate in [44100, 48000] {
            for codec in ["alac16", "alac24", "aac-lc"] {
                Stream::open(codec, rate).unwrap();
            }
        }
        assert!(Stream::open("aac-eld", 48000).is_err());
        assert!(Stream::open("alac24", 96000).is_err());
    }

    #[test]
    fn packet_boundaries() {
        let mut input = &[0, 0, 0, 2, 6, 7, 0, 0, 0, 1, 8][..];
        assert_eq!(next_packet(&mut input, 0).unwrap().unwrap().buf(), [6, 7]);
        assert_eq!(next_packet(&mut input, 352).unwrap().unwrap().buf(), [8]);
        assert!(next_packet(&mut input, 704).unwrap().is_none());
        for data in [&[0, 0, 0][..], &[0, 0, 0, 0], &[0, 0, 0, 1], &[0, 1, 0, 1]] {
            assert!(next_packet(&mut &data[..], 0).is_err());
        }
    }

    #[test]
    fn alac_bounds() {
        assert!(check_alac(&[0x20, 0, 0x10, 0, 0, 2, 0xc0]).is_ok());
        for data in [
            &[0x20, 0, 0x10, 0, 0, 2, 0xc2][..],
            &[0x20, 0, 0x10],
            &[0x20, 0, 0x10, 0, 0, 0, 0],
            &[0, 0, 0],
        ] {
            assert!(check_alac(data).is_err());
        }
    }
}
