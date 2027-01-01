//! Shared, versioned preferences. The receiver supplies storage and local time.
#![cfg_attr(target_os = "none", no_std)]
extern crate alloc;
use alloc::{
    string::{String, ToString},
    vec::Vec,
};
use avh_controls::{Controls, Curve, Tuning, CROSSOVERS, HZ};
use serde::{Deserialize, Serialize};
#[cfg(not(target_os = "none"))]
use std::{
    fs,
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

#[cfg(not(target_os = "none"))]
pub mod boot;
pub mod catalog;
pub mod clock;
pub mod connection;
#[cfg(not(target_os = "none"))]
pub mod panel_packet;
mod picture;
pub mod prefs;
#[cfg(not(target_os = "none"))]
pub mod projection_input;
mod sound;
pub mod spatial;
pub mod surface;
#[cfg(not(target_os = "none"))]
pub mod transfer;
pub mod uyvy;
pub mod wireless;

#[cfg(not(target_os = "none"))]
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[cfg(target_os = "none")]
pub type Result<T> = core::result::Result<T, String>;
const LIMIT: u64 = 65536;
const FORMAT: &str = "avh-lab-1";

/// Material palette correction for the Day bank, independent of picture and touch.
#[derive(Default, Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DayColors {
    pub midtones: i8,
    pub contrast: i8,
    pub warmth: i8,
}
impl DayColors {
    pub const LIMIT: i8 = 4;
    pub fn neutral(&self) -> bool {
        *self == Self::default()
    }
    fn validate(self) -> Result<()> {
        let bipolar = -Self::LIMIT..=Self::LIMIT;
        if !bipolar.contains(&self.midtones)
            || !bipolar.contains(&self.warmth)
            || !(0..=Self::LIMIT).contains(&self.contrast)
        {
            return Err("Invalid Day colors".into());
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
struct Bass {
    enabled: bool,
    index: u8,
    hz: f64,
    level: i8,
    reversed: bool,
    delay: u8,
    width: u8,
}
impl From<Tuning> for Bass {
    fn from(t: Tuning) -> Self {
        Self {
            enabled: t.sub_enabled,
            index: t.cutoff,
            hz: f64::from(CROSSOVERS[t.cutoff as usize]) / 10.,
            level: t.sub_db,
            reversed: t.reversed,
            delay: t.delay,
            width: t.width,
        }
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Serialized {
    format: String,
    frequencies: [u16; 13],
    curves: [Curve; 2],
    bass: [Bass; 2],
    now: usize,
    levels: [u8; 2],
    mode: u8,
    order: [u8; 6],
    source: u8,
    contrast: bool,
    #[serde(default, skip_serializing_if = "DayColors::neutral")]
    day_colors: DayColors,
    #[serde(default)]
    details: catalog::Values,
    #[serde(default)]
    favorites: Vec<String>,
    #[serde(default)]
    calibration: [i16; 4],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    touch_grid: Option<[[i16; 2]; 16]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    saved_sound: Option<sound::Sound>,
    #[serde(default)]
    pictures: catalog::Values,
    #[serde(default)]
    clock_offset: i64,
}

#[derive(Default, Debug, Clone, PartialEq)]
pub struct Settings {
    pub mixer: Controls,
    pub contrast: bool,
    pub day_colors: DayColors,
    pub details: catalog::Values,
    pub favorites: Vec<String>,
    pub calibration: [i16; 4],
    pub touch_grid: Option<[[i16; 2]; 16]>,
    saved_sound: Option<sound::Sound>,
    pictures: catalog::Values,
    clock_offset: i64,
}
impl Settings {
    fn check_touch(grid: &Option<[[i16; 2]; 16]>, cal: [i16; 4]) -> Result<()> {
        if grid
            .as_ref()
            .is_some_and(|g| cal != [0; 4] || g.iter().flatten().any(|v| !(-24..=24).contains(v)))
        {
            return Err("Invalid fine touch calibration".into());
        }
        Ok(())
    }
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() as u64 > LIMIT {
            return Err("Settings exceed 64 KiB".into());
        }
        let raw: Serialized = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        let mut ids = raw.order;
        ids.sort_unstable();
        if raw.format != FORMAT
            || raw.frequencies != HZ
            || raw.now > 1
            || raw.mode > 1
            || raw.source >= 6
            || !raw.levels.iter().all(|v| (1..=48).contains(v))
            || ids != [0, 1, 2, 3, 4, 5]
        {
            return Err("Incompatible AVH settings".into());
        }
        let mut mixer = Controls::new();
        for (i, b) in raw.bass.into_iter().enumerate() {
            let t = Tuning {
                gains: raw.curves[i],
                sub_enabled: b.enabled,
                cutoff: b.index,
                sub_db: b.level,
                reversed: b.reversed,
                delay: b.delay,
                width: b.width,
            };
            if !t.valid() || b.hz != f64::from(CROSSOVERS[t.cutoff as usize]) / 10. {
                return Err("Preset is outside supported ranges".into());
            }
            mixer.select_slot(i);
            mixer.apply(t);
            mixer.clear_undo();
            mixer.set_night(i != 0);
            mixer.set_step(raw.levels[i].into());
        }
        for (i, v) in raw.order.into_iter().enumerate() {
            let j = (i..6)
                .find(|&p| mixer.source_at(p) == i32::from(v))
                .ok_or("Missing source")?;
            mixer.swap_sources(i, j);
        }
        mixer.select_slot(raw.now);
        mixer.set_night(raw.mode == 1);
        mixer.choose_source(raw.source.into());
        Self::check_touch(&raw.touch_grid, raw.calibration)?;
        raw.day_colors.validate()?;
        catalog::validate(&raw.details, &raw.favorites, &raw.calibration)?;
        picture::validate(&raw.pictures)?;
        if !(-70_000_000..=70_000_000).contains(&raw.clock_offset) {
            return Err("Invalid clock offset".into());
        }
        if let Some(sound) = &raw.saved_sound {
            sound.validate()?;
        }
        Ok(Self {
            mixer,
            contrast: raw.contrast,
            day_colors: raw.day_colors,
            details: raw.details,
            favorites: raw.favorites,
            calibration: raw.calibration,
            touch_grid: raw.touch_grid,
            saved_sound: raw.saved_sound,
            pictures: raw.pictures,
            clock_offset: raw.clock_offset,
        })
    }
    pub fn encode(&self) -> Result<Vec<u8>> {
        Self::check_touch(&self.touch_grid, self.calibration)?;
        self.day_colors.validate()?;
        catalog::validate(&self.details, &self.favorites, &self.calibration)?;
        let mut c = self.mixer.clone();
        let now = c.slot();
        let mode = u8::from(c.night());
        let presets = [0, 1].map(|i| {
            c.select_slot(i);
            c.tuning()
        });
        let levels = [false, true].map(|night| {
            c.set_night(night);
            c.step()
        });
        let raw = Serialized {
            format: FORMAT.into(),
            frequencies: HZ,
            curves: presets.map(|t| t.gains),
            bass: presets.map(Into::into),
            now,
            levels,
            mode,
            order: core::array::from_fn(|i| c.source_at(i) as u8),
            source: c.active_source(),
            contrast: self.contrast,
            day_colors: self.day_colors,
            details: self.details.clone(),
            favorites: self.favorites.clone(),
            calibration: self.calibration,
            touch_grid: self.touch_grid,
            saved_sound: self.saved_sound.clone(),
            pictures: self.pictures.clone(),
            clock_offset: self.clock_offset,
        };
        #[cfg(target_os = "none")]
        return serde_json::to_vec(&raw).map_err(|e| e.to_string());
        #[cfg(not(target_os = "none"))]
        serde_json::to_vec(&raw).map_err(Into::into)
    }
    #[cfg(not(target_os = "none"))]
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let mut bytes = vec![];
        fs::File::open(path)?
            .take(LIMIT + 1)
            .read_to_end(&mut bytes)?;
        Self::parse(&bytes)
    }
    #[cfg(not(target_os = "none"))]
    pub fn save(&self, path: impl AsRef<Path>) -> Result<()> {
        // The audio worker can only observe a complete snapshot. Use a private
        // file in the same directory to keep rename atomic, including on tmpfs.
        let path = path.as_ref();
        let file = path
            .file_name()
            .ok_or("Missing file name")?
            .to_string_lossy();
        let name = path.with_file_name(format!(".{file}.{}.tmp", std::process::id()));
        let data = self.encode()?;
        let mut tmp = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&name)?;
        let result = (|| -> io::Result<()> {
            tmp.write_all(&data)?;
            tmp.sync_all()?;
            fs::rename(&name, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(name);
        }
        Ok(result?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn day_colors_are_optional_bounded_and_reset_with_display() {
        let mut s = Settings::parse(include_bytes!("../../fixtures/avh-settings.json")).unwrap();
        assert!(s.day_colors.neutral());
        let neutral: serde_json::Value = serde_json::from_slice(&s.encode().unwrap()).unwrap();
        assert!(neutral.get("day_colors").is_none());
        s.day_colors = DayColors {
            midtones: 4,
            contrast: 3,
            warmth: -4,
        };
        let profile = s.encode().unwrap();
        assert_eq!(Settings::parse(&profile).unwrap(), s);
        for (key, value) in [("midtones", -5), ("contrast", -1), ("warmth", 5)] {
            let mut bad: serde_json::Value = serde_json::from_slice(&profile).unwrap();
            bad["day_colors"][key] = value.into();
            assert!(Settings::parse(&serde_json::to_vec(&bad).unwrap()).is_err());
        }
        s.day_colors.contrast = 5;
        assert!(s.encode().is_err());
        s.clear_display();
        assert!(s.day_colors.neutral());
    }

    #[test]
    fn roundtrip_and_reject_malformed() {
        let bytes = include_bytes!("../../fixtures/avh-settings.json");
        let mut s = Settings::parse(bytes).unwrap();
        s.mixer.swap_sources(0, 4);
        s.mixer.swap_sources(0, 3);
        s.mixer.choose_source(5);
        s.mixer.set_night(true);
        s.mixer.set_step(16);
        s.mixer.select_slot(1);
        s.mixer.set_cutoff(1);
        s.mixer.set_reversed(1);
        s.mixer.clear_undo();
        s.contrast = true;
        let encoded = s.encode().unwrap();
        assert_eq!(s, Settings::parse(&encoded).unwrap());
        let mut v: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
        for (path, num) in [
            ("/curves/0/1", 7),
            ("/bass/1/hz", 31),
            ("/bass/1/index", 11),
            ("/order/0", 5),
            ("/levels/1", 0),
            ("/mode", 2),
            ("/source", 6),
            ("/now", 2),
        ] {
            let old = v.pointer_mut(path).unwrap().take();
            *v.pointer_mut(path).unwrap() = num.into();
            assert!(
                Settings::parse(&serde_json::to_vec(&v).unwrap()).is_err(),
                "{path}"
            );
            *v.pointer_mut(path).unwrap() = old;
        }
    }
}
