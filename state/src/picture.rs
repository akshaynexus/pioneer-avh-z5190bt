//! The two lighting banks share hue, saturation and temperature. The normal
//! display control remains a fallback when a source has no dimmer override.
use super::{
    catalog::{item, Values},
    Result, Settings,
};
use alloc::{format, string::String};
use avh_controls::DUTY;

pub fn is_control(id: &str) -> bool {
    matches!(
        id,
        "black" | "picture_contrast" | "picture_step" | "hue" | "chroma" | "temp"
    )
}
fn key(source: u8, night: bool, id: &str) -> String {
    let bank = if matches!(id, "black" | "picture_contrast" | "picture_step") {
        if night {
            "night"
        } else {
            "day"
        }
    } else {
        "both"
    };
    format!("{source}.{bank}.{id}")
}
pub fn validate(data: &Values) -> Result<()> {
    for (k, v) in data {
        let mut parts = k.split('.');
        let src = parts
            .next()
            .and_then(|x| x.parse::<u8>().ok())
            .ok_or("Expected picture source")?;
        let mode = parts.next().ok_or("Expected lighting bank")?;
        let id = parts.next().ok_or("Expected picture option")?;
        if src > 9
            || !is_control(id)
            || key(src, mode == "night", id) != *k
            || item(id).is_none_or(|r| !r.valid(*v))
        {
            return Err("Invalid source picture settings".into());
        }
    }
    Ok(())
}
impl Settings {
    pub fn picture_source(&self) -> u8 {
        match self.value("picture_source") {
            0 => self.mixer.active_source(),
            v => (v - 1) as u8,
        }
    }
    pub fn picture_label(&self) -> &'static str {
        &item("picture_source").unwrap().options[self.picture_source() as usize + 1]
    }
    pub(super) fn picture_value(&self, id: &str) -> Option<i16> {
        let k = key(self.picture_source(), self.mixer.night(), id);
        self.pictures
            .get(&k)
            .copied()
            .or_else(|| (id == "picture_step").then_some(i16::from(self.mixer.step())))
    }
    pub(super) fn write_picture(&mut self, id: &str, v: i16) {
        self.pictures
            .insert(key(self.picture_source(), self.mixer.night(), id), v);
    }
    pub fn clear_picture(&mut self) {
        let prefix = format!("{}.", self.picture_source());
        self.pictures.retain(|k, _| !k.starts_with(&prefix));
    }
    pub fn clear_display(&mut self) {
        self.pictures.clear();
        for p in &super::catalog::groups()
            .iter()
            .find(|g| g.id == "visual")
            .unwrap()
            .sections
        {
            self.restore_page(p);
        }
        self.contrast = false;
        self.day_colors = Default::default();
        self.mixer.set_night(true);
        self.mixer.set_step(14);
        self.manual_light(false);
        self.mixer.set_step(48);
    }
    fn dimmer_key(&self) -> String {
        key(
            self.mixer.active_source(),
            self.mixer.night(),
            "picture_step",
        )
    }
    pub fn step(&self) -> u8 {
        self.pictures
            .get(&self.dimmer_key())
            .map_or(self.mixer.step(), |&v| v as u8)
    }
    pub fn set_step(&mut self, step: i32) {
        if let Some(v) = self.pictures.get_mut(&self.dimmer_key()) {
            *v = step.clamp(1, 48) as i16;
        } else {
            self.mixer.set_step(step);
        }
    }
    pub fn request(&self) -> u8 {
        DUTY[(self.step() - 1) as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separate_source_and_lighting_memory() {
        let mut s = Settings::default();
        s.set("black", 12);
        s.set("hue", -4);
        s.set("picture_step", 27);
        assert_eq!(s.step(), 27);
        s.manual_light(true);
        assert_eq!((s.step(), s.value("black"), s.value("hue")), (14, 0, -4));
        s.set("black", -8);
        s.manual_light(false);
        s.mixer.choose_source(4);
        assert_eq!((s.request(), s.value("black"), s.value("hue")), (100, 0, 0));
        s.set("picture_source", 1);
        assert_eq!(
            (s.value("picture_step"), s.value("black"), s.value("hue")),
            (27, 12, -4)
        );
        let mut s = Settings::parse(&s.encode().unwrap()).unwrap();
        s.mixer.choose_source(0);
        s.set_step(48);
        assert_eq!((s.step(), s.request()), (48, 100));
        s.manual_light(true);
        assert_eq!(s.value("black"), -8);
        s.clear_picture();
        assert_eq!(s.value("black"), 0);
        for bad in [
            "10.day.picture_step",
            "0.both.black",
            "00.day.black",
            "0.day.unknown",
            "0.day.black.more",
        ] {
            assert!(validate(&Values::from([(bad.into(), 1)])).is_err());
        }
    }
}
