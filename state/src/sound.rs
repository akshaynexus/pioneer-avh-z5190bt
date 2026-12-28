//! User sound memory is independent of the two working presets. It stores
//! no screen options, pairing identifiers, clock offsets or source selection.
use super::{catalog, Bass, Curve, Result, Settings, Tuning, CROSSOVERS};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Sound {
    curves: [Curve; 2],
    bass: [Bass; 2],
    now: usize,
    details: catalog::Values,
}
fn member(key: &str) -> bool {
    !matches!(key, "beep" | "monitor_db" | "monitor_mute")
        && catalog::groups()
            .iter()
            .filter(|g| matches!(g.id.as_str(), "sound" | "spatial" | "tuning"))
            .flat_map(|g| &g.sections)
            .flat_map(|p| &p.rows)
            .any(|r| r.id == key)
}
impl Sound {
    fn from_settings(s: &Settings) -> Self {
        let mut c = s.mixer.clone();
        let presets = [0, 1].map(|i| {
            c.select_slot(i);
            c.tuning()
        });
        Self {
            curves: presets.map(|t| t.gains),
            bass: presets.map(Into::into),
            now: s.mixer.slot(),
            details: s
                .details
                .iter()
                .filter(|(k, _)| member(k))
                .map(|(k, &v)| (k.clone(), v))
                .collect(),
        }
    }
    fn tuning(&self, i: usize) -> Tuning {
        let b = &self.bass[i];
        Tuning {
            gains: self.curves[i],
            sub_enabled: b.enabled,
            cutoff: b.index,
            sub_db: b.level,
            reversed: b.reversed,
            delay: b.delay,
            width: b.width,
        }
    }
    pub(super) fn validate(&self) -> Result<()> {
        catalog::validate(&self.details, &[], &[0; 4])?;
        if self.now >= 2
            || self.details.keys().any(|k| !member(k))
            || (0..2).any(|i| {
                let t = self.tuning(i);
                !t.valid() || self.bass[i].hz != f64::from(CROSSOVERS[t.cutoff as usize]) / 10.
            })
        {
            return Err("Invalid saved sound profile".into());
        }
        Ok(())
    }
}
impl Settings {
    pub fn save_sound(&mut self) {
        self.saved_sound = Some(Sound::from_settings(self))
    }
    pub fn has_sound(&self) -> bool {
        self.saved_sound.is_some()
    }
    pub fn sound_status(&self) -> &'static str {
        match &self.saved_sound {
            None => "Empty",
            Some(v) if *v == Sound::from_settings(self) => "Saved",
            _ => "Changes since save",
        }
    }
    pub fn load_sound(&mut self) -> bool {
        let Some(saved) = &self.saved_sound else {
            return false;
        };
        self.details.retain(|k, _| !member(k));
        self.details.extend(saved.details.clone());
        for i in 0..2 {
            self.mixer.select_slot(i);
            self.mixer.apply(saved.tuning(i));
            self.mixer.clear_undo();
        }
        self.mixer.select_slot(saved.now);
        true
    }
    pub fn reset_sound(&mut self) {
        self.details.retain(|k, _| !member(k));
        let slot = self.mixer.slot();
        for i in 0..2 {
            self.mixer.select_slot(i);
            self.mixer.apply(Tuning::FLAT);
            self.mixer.clear_undo();
        }
        self.mixer.select_slot(slot);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sound_memory_is_scoped_and_survives_restart() {
        let mut s = Settings::default();
        assert!(!s.load_sound());
        s.mixer.set_width(125);
        s.mixer.select_slot(1);
        s.mixer.set_sub(1);
        s.set("gain2", 3);
        s.set("height_db", -4);
        s.set("stereo_width", 90);
        s.set("rear_lag", 6);
        s.save_sound();
        s.set("theme_mode", 1);
        s.set("beep", 0);
        s.pin("atmos");
        s.mixer.choose_source(4);
        assert_eq!(s.sound_status(), "Saved");
        s.reset_sound();
        assert_eq!(s.sound_status(), "Changes since save");
        assert_eq!(s.value("rear_lag"), 0);
        let mut n = Settings::parse(&s.encode().unwrap()).unwrap();
        assert!(n.load_sound());
        assert_eq!(n.mixer.slot(), 1);
        assert_eq!(n.mixer.width(), 90);
        assert!(n.mixer.sub());
        assert_eq!(n.value("gain2"), 3);
        assert_eq!(n.value("height_db"), -4);
        assert_eq!(n.value("rear_lag"), 6);
        assert_eq!(n.mixer.active_source(), 4);
        assert_eq!(n.favorites, ["atmos"]);
        assert!(!n.dark());
        assert_eq!(n.value("beep"), 0);
        assert_eq!(n.sound_status(), "Saved");
        n.mixer.select_slot(0);
        assert_eq!(n.mixer.width(), 125);
        let mut bad: serde_json::Value = serde_json::from_slice(&s.encode().unwrap()).unwrap();
        bad["saved_sound"]["bass"][0]["index"] = 255.into();
        assert!(Settings::parse(&serde_json::to_vec(&bad).unwrap()).is_err());
        let mut bad: serde_json::Value = serde_json::from_slice(&s.encode().unwrap()).unwrap();
        bad["saved_sound"]["details"]["theme_mode"] = 1.into();
        assert!(Settings::parse(&serde_json::to_vec(&bad).unwrap()).is_err());
    }
}
