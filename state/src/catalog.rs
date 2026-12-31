//! The receiver, Linux app and desktop preview consume one immutable menu.
use crate::Result;
use alloc::{
    collections::BTreeMap,
    format,
    string::{String, ToString},
};
use avh_controls::dsp::cabin::{Scene, FIELDS};
#[path = "catalog_fields.rs"]
mod fields;
#[cfg(test)]
use alloc::vec::Vec;
pub use fields::Kind;

pub const JSON: &str = include_str!("../pages.json");
pub const MAX_PINS: usize = 12;
pub type Values = BTreeMap<String, i16>;
pub type Category = fields::Category<&'static str, &'static [Page]>;
pub type Page = fields::Page<&'static str, &'static [Row]>;
pub type Row = fields::Row<&'static str, &'static [&'static str]>;
include!(concat!(env!("OUT_DIR"), "/pages.rs"));
impl Row {
    pub fn valid(&self, v: i16) -> bool {
        match self.kind {
            Kind::Range => {
                (self.min..=self.max).contains(&v)
                    && self.step > 0
                    && (i32::from(v) - i32::from(self.min)) % i32::from(self.step) == 0
            }
            Kind::Choice => self.options.get(v as usize).is_some(),
            Kind::Toggle => matches!(v, 0 | 1),
            _ => false,
        }
    }
    pub fn formatted(&self, v: i16) -> String {
        match self.kind {
            Kind::Choice => self.options[v as usize].into(),
            Kind::Toggle => {
                if v == 0 {
                    "Off".into()
                } else {
                    "On".into()
                }
            }
            Kind::Range => match self.unit {
                "code" => format!("{v:04}"),
                "clock" => format!("{:02}:{:02}", v / 60, v % 60),
                "0.1ms" => format!("{}.{} ms", v / 10, v % 10),
                "dB" if v > 0 => format!("+{v} dB"),
                "%" => format!("{v}%"),
                "" => v.to_string(),
                unit => format!("{v} {unit}"),
            },
            _ => self.caption.into(),
        }
    }
}
pub fn groups() -> &'static [Category] {
    GROUPS
}
pub fn pages() -> impl Iterator<Item = &'static Page> {
    groups().iter().flat_map(|g| g.sections.iter())
}
/// Native detail codes follow the original catalog order. A section inserted
/// into an existing group must not renumber downstream receiver pages.
pub fn detail_code(id: &str) -> u32 {
    if id == "music_filters" {
        return 65;
    }
    pages()
        .filter(|p| p.id != "music_filters")
        .position(|p| p.id == id)
        .map_or(0, |i| 1 + i as u32)
}
pub fn page(id: &str) -> Option<&'static Page> {
    pages().find(|p| p.id == id)
}
pub fn item(id: &str) -> Option<&'static Row> {
    INDEX
        .binary_search_by_key(&id, |r| r.id)
        .ok()
        .map(|i| INDEX[i])
}
pub fn validate(values: &Values, pins: &[String], offsets: &[i16; 4]) -> Result<()> {
    if values.iter().any(|(id, v)| {
        id == "stereo_width"
            || super::clock::is_field(id)
            || id == "picture_step"
            || item(id).is_none_or(|r| !r.valid(*v))
    }) {
        return Err("Unknown detail setting or value outside the allowed range".into());
    }
    if pins.len() > MAX_PINS
        || pins
            .iter()
            .enumerate()
            .any(|(i, id)| page(id).is_none() || pins[..i].contains(id))
    {
        return Err("Invalid favorite pages".into());
    }
    if offsets.iter().any(|&v| !(-48..=48).contains(&v)) {
        return Err("Invalid touchscreen correction".into());
    }
    Ok(())
}
impl crate::Settings {
    pub fn value(&self, id: &str) -> i16 {
        if id == "stereo_width" {
            return i16::from(self.mixer.width());
        }
        if let Some(v) = self.time_value(id) {
            return v;
        }
        if super::picture::is_control(id) {
            if let Some(v) = self.picture_value(id) {
                return v;
            }
        }
        self.details
            .get(id)
            .copied()
            .unwrap_or_else(|| item(id).map_or(0, |r| r.initial))
    }
    pub fn set(&mut self, id: &str, v: i16) -> bool {
        let Some(r) = item(id) else { return false };
        if !r.valid(v) {
            return false;
        }
        if id == "seat" && v == 4 && self.value("speaker_mode") == 1 {
            return false;
        }
        if id == "speaker_mode" && v == 1 && self.value("seat") == 4 {
            self.details.remove("seat");
        }
        if matches!(id, "key_r" | "key_g" | "key_b") {
            self.set("illumination", 7);
        }
        if id == "stereo_width" {
            self.mixer.set_width(v.into());
            return true;
        }
        if super::clock::is_field(id) {
            return self.adjust_clock(id, v);
        }
        if super::picture::is_control(id) {
            self.write_picture(id, v);
            return true;
        }
        if r.initial == v {
            self.details.remove(id);
        } else {
            self.details.insert(id.to_string(), v);
        }
        true
    }
    pub fn pin(&mut self, id: &str) -> bool {
        if let Some(i) = self.favorites.iter().position(|p| p == id) {
            self.favorites.remove(i);
        } else if page(id).is_some() && self.favorites.len() < MAX_PINS {
            self.favorites.push(id.into());
        } else {
            return false;
        }
        true
    }
    pub fn restore_page(&mut self, p: &Page) {
        for row in p.rows {
            self.details.remove(row.id);
        }
        if p.id == "touch" {
            self.calibration = [0; 4];
            self.touch_grid = None;
        }
    }
    pub fn schedule(&mut self, minutes: i16) -> bool {
        if self.value("trigger") != 1 {
            return false;
        }
        let minutes = (i64::from(minutes) + self.clock_offset).rem_euclid(1440) as i16;
        let (start, end) = (self.value("sunset"), self.value("sunrise"));
        if start == end {
            return false;
        }
        let night = if start < end {
            (start..end).contains(&minutes)
        } else {
            minutes >= start || minutes < end
        };
        let changed = self.mixer.night() != night;
        self.mixer.set_night(night);
        changed
    }
    /// The LCD dimmer sets the requested backlight, independently of the palette.
    pub fn dark(&self) -> bool {
        match self.value("theme_mode") {
            1 => false,
            2 => self.mixer.night(),
            _ => true,
        }
    }
    pub fn manual_light(&mut self, night: bool) {
        self.set("trigger", 0);
        self.mixer.set_night(night);
    }
    pub fn scene(&self) -> Scene {
        Scene(FIELDS.map(|k| {
            if k == "source_trim" {
                self.value(&format!("src{}", self.mixer.active_source()))
            } else {
                self.value(k)
            }
        }))
    }
    pub fn delay_ms(&self, i: usize) -> f32 {
        let pcm = if i < 4 && self.value("time_align") == 0 && self.value("speaker_mode") == 0 {
            f32::from(self.value(["pcm_left", "pcm_right"][i % 2])) / 10.
        } else {
            0.
        };
        pcm + f32::from(self.speaker_delay(i)) * 10. / 343.
            + if matches!(i, 2 | 3) {
                f32::from(self.value("rear_lag"))
            } else {
                0.
            }
    }
    pub fn speaker_delay(&self, i: usize) -> i16 {
        self.scene()
            .delays_cm(self.mixer.sub())
            .get(i)
            .copied()
            .unwrap_or(0) as i16
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compiled_menu_preserves_text_order_and_lookup() {
        type RawRow = fields::Row<String, Vec<String>>;
        type RawPage = fields::Page<String, Vec<RawRow>>;
        type RawGroup = fields::Category<String, Vec<RawPage>>;
        let original: Vec<RawGroup> = serde_json::from_str(JSON).unwrap();
        let mut last = BTreeMap::new();
        assert_eq!(groups().len(), original.len());
        for (group, input) in groups().iter().zip(original) {
            assert_eq!(group.id, input.id);
            assert_eq!(group.title, input.title);
            assert_eq!(group.icon, input.icon);
            assert_eq!(group.summary, input.summary);
            assert_eq!(group.sections.len(), input.sections.len());
            for (page, input) in group.sections.iter().zip(input.sections) {
                assert_eq!(page.id, input.id);
                assert_eq!(page.title, input.title);
                assert_eq!(page.icon, input.icon);
                assert_eq!(page.note, input.note);
                assert_eq!(page.rows.len(), input.rows.len());
                for (r, input) in page.rows.iter().zip(input.rows) {
                    assert_eq!(r.id, input.id);
                    assert_eq!(r.label, input.label);
                    assert_eq!(r.kind, input.kind);
                    assert_eq!(r.unit, input.unit);
                    assert_eq!(r.caption, input.caption);
                    assert_eq!(r.options, input.options);
                    assert_eq!(
                        (r.initial, r.min, r.max, r.step),
                        (input.initial, input.min, input.max, input.step)
                    );
                    last.insert(r.id, r);
                }
            }
        }
        assert_eq!(INDEX.len(), last.len());
        for (id, row) in last {
            assert!(core::ptr::eq(item(id).unwrap(), row), "{id}");
        }
        assert!(item("no_such_setting").is_none());
    }

    #[test]
    fn all_pages_consistent() {
        let mut ids = std::collections::BTreeSet::new();
        for g in groups() {
            assert!((1..=12).contains(&g.sections.len()));
            for p in g.sections {
                assert!(ids.insert(p.id));
                assert!((1..=6).contains(&p.rows.len()), "{}", p.id);
                for r in p.rows {
                    if matches!(r.kind, Kind::Choice | Kind::Range | Kind::Toggle) {
                        assert!(r.valid(r.initial), "{}", r.id);
                        assert!(r.options.len() <= 12);
                        let other = item(r.id).unwrap();
                        assert_eq!(
                            (other.kind, other.initial, &other.options),
                            (r.kind, r.initial, &r.options)
                        );
                    }
                }
            }
        }
        assert_eq!(ids.len(), 65);
    }
    #[test]
    fn manual_coverage_and_navigation_guide_match_the_menu() {
        let map: Vec<(String, Vec<String>, String)> =
            serde_json::from_str(include_str!("../coverage.json")).unwrap();
        let mut seen = std::collections::BTreeSet::new();
        for (reference, ids, scope) in map {
            assert!(!ids.is_empty() && !reference.is_empty() && !scope.is_empty());
            let group = groups()
                .iter()
                .find(|g| g.sections.iter().any(|p| p.id == ids[0]))
                .expect("unknown menu group");
            for id in ids {
                assert!(seen.insert(id.clone()), "Duplicate entry for {id}");
                let _p = group
                    .sections
                    .iter()
                    .find(|p| p.id == id)
                    .unwrap_or_else(|| panic!("Missing or misplaced page {id}"));
            }
        }
        assert_eq!(seen, pages().map(|p| p.id.to_string()).collect());
        let rows: Vec<_> = pages().flat_map(|p| p.rows).collect();
        let lists = rows
            .iter()
            .filter(|r| r.kind == Kind::Choice || matches!(r.id, "recipe" | "slot"))
            .count();
        assert_eq!((seen.len(), lists), (65, 79));
    }
    #[test]
    fn dark_palette_does_not_reduce_daylight_brightness() {
        let mut s = crate::Settings::default();
        assert!(s.dark());
        assert_eq!(
            (s.mixer.night(), s.mixer.step(), s.mixer.request()),
            (false, 48, 100)
        );
        s.set("theme_mode", 1);
        s.manual_light(true);
        assert!(!s.dark());
        s.set("theme_mode", 2);
        assert!(s.dark());
        s.manual_light(false);
        assert!(!s.dark());
        assert_eq!(crate::Settings::parse(&s.encode().unwrap()).unwrap(), s);
        s.restore_page(page("theme").unwrap());
        assert!(s.dark());
        assert!(
            crate::Settings::parse(include_bytes!("../../fixtures/avh-settings.json"))
                .unwrap()
                .dark()
        );
    }
    #[test]
    fn daylight_and_timing() {
        let mut s = crate::Settings::default();
        assert_eq!(s.scene(), Scene::FLAT);
        assert!(s.set("trigger", 1));
        assert!(s.schedule(1080));
        assert!(s.mixer.night());
        assert!(!s.schedule(6));
        assert!(s.schedule(420));
        assert!(!s.mixer.night());
        assert!(!s.set("sunset", 1201));
        assert!(s.set("dist0", 52));
        assert!(s.set("dist2", 188));
        assert!(s.set("time_align", 1));
        assert_eq!(s.speaker_delay(0), 136);
        assert_eq!(s.speaker_delay(2), 0);
        s.pin("timing");
        let b = s.encode().unwrap();
        assert_eq!(crate::Settings::parse(&b).unwrap(), s);
        s.details.insert("unrecognized".into(), 0);
        assert!(s.encode().is_err());
    }
}
