//! The Material-only preferences that may survive a restart, as one fixed
//! record. The native controller hands it to the optional Linux store
//! (`linux-dap/avh_prefsd.c`).
//!
//! This is an allowlist. Nothing here reaches the audio path or the backlight:
//! no sound, crossover, processor, dimmer level, trigger or picture setting.
//!
//! | Offset | Content |
//! | --- | --- |
//! | 0 | `AVHP`, version, length |
//! | 6 | flags: bit 0 high contrast, bit 1 fine touch grid |
//! | 7 | favorite count |
//! | 8 | Home source order |
//! | 14 | Day palette midtones, contrast, warmth |
//! | 17 | the `CHOICES` values |
//! | 28 | 12 favorite page hashes |
//! | 52 | local clock offset in minutes |
//! | 56 | touch calibration, then the 4 x 4 fine grid |
//! | 92 | CRC-32 of bytes 0..92 |
use crate::{catalog, DayColors, Settings};

pub const LEN: usize = 96;
const VERSION: u8 = 1;
const MAGIC: &[u8; 4] = b"AVHP";
const BODY: usize = LEN - 4;
const CHOICES: [&str; 10] = [
    "theme_mode",
    "accent",
    "clock",
    "date_order",
    "clock_style",
    "home_background",
    "av_background",
    "tolerance",
    "debounce",
    "keyboard",
];
const _: () = assert!(17 + CHOICES.len() <= 28 && 28 + 2 * catalog::MAX_PINS == 52);

/// CRC-32 (IEEE), as in `linux-dap/avh_prefs_protocol.h`.
fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |mut crc: u32, &byte| {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
        }
        crc
    })
}
/// Favorites are stored by page name, so adding a settings page does not move
/// an existing favorite to a different one.
fn page_hash(id: &str) -> u16 {
    let h = id.bytes().fold(0x811c_9dc5u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    });
    (h ^ (h >> 16)) as u16
}

struct Record {
    contrast: bool,
    day_colors: DayColors,
    order: [u8; 6],
    choices: [i16; CHOICES.len()],
    favorites: [u16; catalog::MAX_PINS],
    pins: usize,
    clock_offset: i64,
    calibration: [i16; 4],
    grid: Option<[[i16; 2]; 16]>,
}

fn decode(b: &[u8]) -> Option<Record> {
    if b.len() != LEN
        || &b[..4] != MAGIC
        || b[4] != VERSION
        || usize::from(b[5]) != LEN
        || b[BODY..] != crc32(&b[..BODY]).to_le_bytes()
        || b[6] > 3
        || usize::from(b[7]) > catalog::MAX_PINS
    {
        return None;
    }
    let order: [u8; 6] = b[8..14].try_into().ok()?;
    let mut sorted = order;
    sorted.sort_unstable();
    let signed = |at: usize| i16::from(b[at] as i8);
    let day_colors = DayColors {
        midtones: b[14] as i8,
        contrast: b[15] as i8,
        warmth: b[16] as i8,
    };
    let choices: [i16; CHOICES.len()] = core::array::from_fn(|i| i16::from(b[17 + i]));
    let clock_offset = i64::from(i32::from_le_bytes(b[52..56].try_into().ok()?));
    let calibration = core::array::from_fn(|i| signed(56 + i));
    let grid =
        (b[6] & 2 != 0).then(|| core::array::from_fn(|i| [signed(60 + 2 * i), signed(61 + 2 * i)]));
    if sorted != [0, 1, 2, 3, 4, 5]
        || day_colors.validate().is_err()
        || CHOICES
            .iter()
            .zip(choices)
            .any(|(id, v)| catalog::item(id).is_none_or(|r| !r.valid(v)))
        || !(-70_000_000..=70_000_000).contains(&clock_offset)
        || calibration.iter().any(|v| !(-48..=48).contains(v))
        || Settings::check_touch(&grid, calibration).is_err()
    {
        return None;
    }
    Some(Record {
        contrast: b[6] & 1 != 0,
        day_colors,
        order,
        choices,
        favorites: core::array::from_fn(|i| u16::from_le_bytes([b[28 + 2 * i], b[29 + 2 * i]])),
        pins: b[7].into(),
        clock_offset,
        calibration,
        grid,
    })
}

impl Settings {
    fn source_order(&self) -> [u8; 6] {
        core::array::from_fn(|i| self.mixer.source_at(i) as u8)
    }

    pub fn preferences(&self) -> [u8; LEN] {
        let mut b = [0; LEN];
        b[..4].copy_from_slice(MAGIC);
        b[4] = VERSION;
        b[5] = LEN as u8;
        b[6] = u8::from(self.contrast) | (u8::from(self.touch_grid.is_some()) << 1);
        b[8..14].copy_from_slice(&self.source_order());
        let day = self.day_colors;
        b[14..17].copy_from_slice(&[day.midtones as u8, day.contrast as u8, day.warmth as u8]);
        for (i, id) in CHOICES.iter().enumerate() {
            b[17 + i] = self.value(id) as u8;
        }
        let pins = self.favorites.len().min(catalog::MAX_PINS);
        b[7] = pins as u8;
        for (i, id) in self.favorites.iter().take(pins).enumerate() {
            b[28 + 2 * i..30 + 2 * i].copy_from_slice(&page_hash(id).to_le_bytes());
        }
        b[52..56].copy_from_slice(&(self.clock_offset as i32).to_le_bytes());
        for (i, v) in self.calibration.iter().enumerate() {
            b[56 + i] = *v as u8;
        }
        for (i, v) in self.touch_grid.iter().flatten().flatten().enumerate() {
            b[60 + i] = *v as u8;
        }
        let crc = crc32(&b[..BODY]);
        b[BODY..].copy_from_slice(&crc.to_le_bytes());
        b
    }

    /// Apply a stored record. A preference already changed in this session
    /// wins over the stored one. A damaged, foreign or newer record changes
    /// nothing and returns false.
    pub fn restore_preferences(&mut self, record: &[u8]) -> bool {
        let Some(r) = decode(record) else {
            return false;
        };
        let fresh = Settings::default();
        if self.contrast == fresh.contrast {
            self.contrast = r.contrast;
        }
        if self.day_colors == fresh.day_colors {
            self.day_colors = r.day_colors;
        }
        if self.source_order() == fresh.source_order() {
            for (i, wanted) in r.order.into_iter().enumerate() {
                if let Some(j) = (i..6).find(|&j| self.mixer.source_at(j) == i32::from(wanted)) {
                    self.mixer.swap_sources(i, j);
                }
            }
        }
        for (id, v) in CHOICES.into_iter().zip(r.choices) {
            if self.value(id) == fresh.value(id) {
                self.set(id, v);
            }
        }
        if self.favorites.is_empty() {
            for hash in &r.favorites[..r.pins] {
                // A page that no longer exists is dropped.
                if let Some(p) = catalog::pages().find(|p| page_hash(p.id) == *hash) {
                    if !self.favorites.iter().any(|id| id == p.id) {
                        self.favorites.push(p.id.into());
                    }
                }
            }
        }
        // A scheduled dimmer turns the clock into a brightness request.
        if self.clock_offset == 0 && self.value("trigger") != 1 {
            self.clock_offset = r.clock_offset;
        }
        if self.calibration == [0; 4] && self.touch_grid.is_none() {
            self.calibration = r.calibration;
            self.touch_grid = r.grid;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{collections::BTreeSet, vec};

    fn changed() -> Settings {
        let mut s = Settings::default();
        for id in ["stage", "eq", "touch"] {
            assert!(s.pin(id));
        }
        s.mixer.swap_sources(0, 5);
        s.mixer.swap_sources(1, 3);
        s.contrast = true;
        s.day_colors = DayColors {
            midtones: -4,
            contrast: 3,
            warmth: 2,
        };
        for (id, v) in CHOICES.iter().zip([2, 1, 1, 1, 1, 1, 1, 1, 1, 1]) {
            assert!(s.set(id, v), "{id}");
        }
        s.clock_offset = -90;
        s.calibration = [-48, 48, 5, -5];
        s
    }
    fn reseal(mut b: [u8; LEN]) -> [u8; LEN] {
        let crc = crc32(&b[..BODY]);
        b[BODY..].copy_from_slice(&crc.to_le_bytes());
        b
    }

    #[test]
    fn a_record_restores_every_preference() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        let old = changed();
        let mut new = Settings::default();
        assert!(new.restore_preferences(&old.preferences()));
        assert_eq!(new, old);
        let grid = Settings {
            touch_grid: Some(core::array::from_fn(|i| [i as i16 - 8, 24])),
            ..Settings::default()
        };
        let mut new = Settings::default();
        assert!(new.restore_preferences(&grid.preferences()));
        assert_eq!(new, grid);
    }

    #[test]
    fn choices_made_before_the_record_arrived_win() {
        let mut now = Settings::default();
        now.pin("calls");
        now.set("accent", 2);
        assert!(now.restore_preferences(&changed().preferences()));
        assert_eq!(now.favorites, vec!["calls"]);
        assert_eq!(now.value("accent"), 2);
        assert_eq!(now.value("theme_mode"), 2);
        assert!(now.contrast);
    }

    #[test]
    fn restoring_never_touches_sound_or_brightness() {
        let mut old = changed();
        old.mixer.set_step(3);
        old.mixer.set_night(true);
        old.mixer.select_slot(1);
        old.mixer.set_width(140);
        old.mixer.choose_source(4);
        old.set("trigger", 2);
        old.set("balance", 5);
        old.set("dolby_enable", 1);
        old.set("picture_step", 10);
        let mut new = Settings::default();
        assert!(new.restore_preferences(&old.preferences()));
        let fresh = Settings::default();
        assert_eq!(new.request(), fresh.request());
        assert_eq!(new.mixer.night(), fresh.mixer.night());
        assert_eq!(new.mixer.slot(), fresh.mixer.slot());
        assert_eq!(new.mixer.tuning(), fresh.mixer.tuning());
        assert_eq!(new.mixer.active_source(), fresh.mixer.active_source());
        for id in ["trigger", "balance", "dolby_enable", "picture_step"] {
            assert_eq!(new.value(id), fresh.value(id), "{id}");
        }
        // A running schedule keeps its clock.
        let mut scheduled = Settings::default();
        scheduled.set("trigger", 1);
        assert!(scheduled.restore_preferences(&old.preferences()));
        assert_eq!(scheduled.clock_offset, 0);
    }

    #[test]
    fn damaged_and_unknown_records_change_nothing() {
        let good = changed().preferences();
        let mut bad = vec![
            vec![],
            good[..LEN - 1].to_vec(),
            vec![0; LEN],
            vec![0xff; LEN],
        ];
        for i in 0..LEN {
            let mut b = good;
            b[i] ^= 0x10;
            bad.push(b.to_vec());
        }
        // Correct checksum, wrong content.
        for (at, value) in [
            (4, 2),
            (5, 95),
            (6, 4),
            (7, 13),
            (8, 9),
            (14, 5),
            (17, 200),
            (55, 0x7f),
            (56, 100),
        ] {
            let mut b = good;
            b[at] = value;
            bad.push(reseal(b).to_vec());
        }
        for record in bad {
            let mut s = Settings::default();
            assert!(!s.restore_preferences(&record), "{record:?}");
            assert_eq!(s, Settings::default());
        }
    }

    #[test]
    fn favorite_page_hashes_are_unique_and_retired_pages_are_skipped() {
        let hashes: BTreeSet<_> = catalog::pages().map(|p| page_hash(p.id)).collect();
        assert_eq!(hashes.len(), catalog::pages().count());
        let mut b = changed().preferences();
        let unused = (0..=u16::MAX).find(|h| !hashes.contains(h)).unwrap();
        b[28..30].copy_from_slice(&unused.to_le_bytes());
        let mut s = Settings::default();
        assert!(s.restore_preferences(&reseal(b)));
        assert_eq!(s.favorites, vec!["eq", "touch"]);
    }
}
