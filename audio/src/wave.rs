//! Output is a WAVEFORMATEXTENSIBLE float file with explicit speaker positions.
//! In particular, the third sample of a 2.1 frame is LFE, never front center.
use crate::Result;
use std::{
    fs::{self, File},
    io::{BufWriter, Seek, SeekFrom, Write},
    path::PathBuf,
};
const HEADER: u64 = 80;
fn mask(labels: &[&str]) -> Result<u32> {
    let mut channel_mask = 0u32;
    for label in labels {
        let bit = match *label {
            "FL" => 1,
            "FR" => 2,
            "FC" => 4,
            "LFE" => 8,
            "Lb" => 16,
            "Rb" => 32,
            "Ls" => 512,
            "Rs" => 1024,
            "TFL" => 0x1000,
            "TFR" => 0x4000,
            "TBL" => 0x8000,
            "TBR" => 0x20000,
            _ => return Err(format!("Unsupported speaker label {label}").into()),
        };
        if bit <= channel_mask {
            return Err("Speaker order does not match the WAVE mask".into());
        }
        channel_mask |= bit;
    }
    if labels.is_empty() {
        return Err("No output speakers".into());
    }
    Ok(channel_mask)
}
fn header(rate: u32, speakers: u32, bytes: u32) -> Vec<u8> {
    let lanes = speakers.count_ones() as u16;
    let block = lanes * 4;
    let mut h = b"RIFF".to_vec();
    h.extend((HEADER as u32 - 8 + bytes).to_le_bytes());
    h.extend(b"WAVEfmt ");
    h.extend(40u32.to_le_bytes());
    h.extend(0xfffeu16.to_le_bytes());
    h.extend(lanes.to_le_bytes());
    h.extend(rate.to_le_bytes());
    h.extend((u32::from(block) * rate).to_le_bytes());
    h.extend(block.to_le_bytes());
    for n in [32u16, 22, 32] {
        h.extend(n.to_le_bytes())
    }
    h.extend(speakers.to_le_bytes());
    h.extend([3, 0, 0, 0, 0, 0, 16, 0, 128, 0, 0, 170, 0, 56, 155, 113]); // KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
    h.extend(b"fact");
    h.extend(4u32.to_le_bytes());
    h.extend((bytes / u32::from(block)).to_le_bytes());
    h.extend(b"data");
    h.extend(bytes.to_le_bytes());
    debug_assert_eq!(h.len(), HEADER as usize);
    h
}
pub struct Wave {
    file: BufWriter<File>,
    partial: Option<PathBuf>,
    rate: u32,
    channels: usize,
    mask: u32,
    written: u32,
    peak: f32,
    peaks: [f32; 12],
}
impl Wave {
    pub fn new(dest: &str, rate: u32, speakers: &[&str]) -> Result<Self> {
        if !(32000..=192000).contains(&rate) {
            return Err("Expected 32 to 192 kHz audio".into());
        }
        let m = mask(speakers)?;
        let file = BufWriter::new(File::create_new(dest)?);
        let mut w = Self {
            file,
            partial: Some(dest.into()),
            rate,
            channels: speakers.len(),
            mask: m,
            written: 0,
            peak: 0.,
            peaks: [0.; 12],
        };
        w.file.write_all(&header(rate, m, 0))?;
        Ok(w)
    }
    pub fn push(&mut self, samples: &[f32]) -> Result<()> {
        if samples.len() != self.channels || samples.iter().any(|x| !x.is_finite()) {
            return Err("Invalid output frame".into());
        }
        let add = 4 * self.channels as u32;
        if self.written > u32::MAX - HEADER as u32 - add {
            return Err("Output exceeds the RIFF size limit".into());
        }
        for (i, &x) in samples.iter().enumerate() {
            self.peak = self.peak.max(x.abs());
            self.peaks[i] = self.peaks[i].max(x.abs());
            self.file.write_all(&x.to_le_bytes())?;
        }
        self.written += add;
        Ok(())
    }
    pub fn finish(mut self) -> Result<()> {
        if self.written == 0 {
            return Err("No PCM was produced".into());
        }
        self.file.seek(SeekFrom::Start(0))?;
        self.file
            .write_all(&header(self.rate, self.mask, self.written))?;
        self.file.flush()?;
        self.partial = None;
        println!(
            "{} frames, {} Hz, {} channels, WAVE mask {:#x}. Peaks {:?}.",
            self.written / (self.channels as u32 * 4),
            self.rate,
            self.channels,
            self.mask,
            &self.peaks[..self.channels]
        );
        if self.peak > 1. {
            eprintln!(
                "Float output exceeds full scale. Reduce playback gain by at least {:.1} dB.",
                20. * self.peak.log10() + 1.
            )
        }
        Ok(())
    }
}
impl Drop for Wave {
    fn drop(&mut self) {
        if let Some(path) = self.partial.take() {
            let _ = fs::remove_file(path);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn positions() {
        assert_eq!(mask(&["FL", "FR", "LFE"]).unwrap(), 0xb);
        assert_eq!(mask(&["FL", "FR", "LFE", "Ls", "Rs"]).unwrap(), 0x60b);
        assert!(mask(&["FL", "FL"]).is_err());
        assert!(mask(&["LFE", "FL"]).is_err());
        assert!(mask(&["bogus"]).is_err());
    }
    #[test]
    fn wave_headers() {
        for m in [3, 11, 0x60b, 0x60f, 0x560f, 0x2d63f] {
            let mut data = header(48000, m, 4 * m.count_ones());
            data.extend(vec![0; m.count_ones() as usize * 4]);
            assert_eq!(
                u32::from_le_bytes(data[4..8].try_into().unwrap()) as usize + 8,
                data.len()
            );
            assert_eq!(u32::from_le_bytes(data[40..44].try_into().unwrap()), m);
            let r = hound::WavReader::new(data.as_slice()).unwrap();
            assert_eq!(
                (r.spec().sample_rate, r.spec().channels, r.duration()),
                (48000, m.count_ones() as u16, 1)
            );
        }
    }
}
