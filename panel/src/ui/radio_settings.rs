//! Receiver tuner controls. The inactive Local row must never borrow
//! the other band's readback. Both share the same Pioneer setting.
use super::{phone, Command, Panel, View};
use crate::{bridge::*, ui::Page};

struct OptionList {
    op: u32,
    family: u8,
    values: &'static [u8],
}

fn options(id: &str) -> Option<OptionList> {
    // Values are in Material catalog order. The FM list starts at 100 kHz.
    let (op, family, values): (_, _, &[u8]) = match id {
        "fm_step" => (AVH_ACT_RADIO_FM_STEP, 0, &[2, 1]),
        "am_step" => (AVH_ACT_RADIO_AM_STEP, 0, &[1, 2]),
        "local_fm" => (AVH_ACT_RADIO_LOCAL_FM, 1, &[1, 2, 3, 4, 5]),
        "local_am" => (AVH_ACT_RADIO_LOCAL_AM, 2, &[1, 2, 3]),
        "region" => (AVH_ACT_RADIO_REGIONAL, 1, &[1, 2]),
        "alternate" => (AVH_ACT_RADIO_ALTERNATE, 1, &[1, 2]),
        "pi" => (AVH_ACT_RADIO_AUTO_PI, 0, &[1, 2]),
        "alarm" => (AVH_ACT_RADIO_ALARM, 1, &[1, 2]),
        "traffic" => (AVH_ACT_RADIO_TRAFFIC, 1, &[1, 2]),
        "news" => (AVH_ACT_RADIO_NEWS, 1, &[1, 2]),
        _ => return None,
    };
    Some(OptionList { op, family, values })
}

pub(super) fn parked(t: &NativeTelemetry) -> Result<(), &'static str> {
    if t.parking_brake != 2 {
        return Err("Park to edit");
    }
    if t.top_window != 43
        || t.cam_mode != 0
        || t.ext_mode != 0
        || phone::busy(t)
        || !t.autoeq_idle()
        || !matches!(t.carplay_raw, 0 | 3)
        || t.aap_connected != 0
    {
        return Err("Locked by Pioneer");
    }
    Ok(())
}

impl OptionList {
    fn index(&self, t: &NativeTelemetry) -> Result<i16, &'static str> {
        match (self.family, t.front_source, t.radio_family, t.radio_subband) {
            (0, 1, 0, 0) | (1, 2, 1, 1..=3) | (2, 2, 2, 0..=2) => (),
            (0, _, _, _) => return Err("Source OFF required"),
            (1, _, _, _) => return Err("Tune to FM"),
            _ => return Err("Tune to AM"),
        }
        parked(t)?;
        let value = t.radio_settings[(self.op - AVH_ACT_RADIO_FM_STEP) as usize];
        self.values
            .iter()
            .position(|&v| v == value)
            .map(|index| index as i16)
            .ok_or("Unavailable")
    }
}

impl Panel {
    #[cfg(any(test, target_os = "none"))]
    pub(crate) fn tuner_interrupted(&self, next: &NativeTelemetry) -> bool {
        ((self.page == Page::Player && self.settings.mixer.active_source() == 3)
            || (self.page == Page::Settings
                && matches!(
                    self.menu.current(),
                    Some(View::Leaf(
                        "radio" | "rds" | "interrupt" | "stations" | "other_levels"
                    )) | Some(View::Choices(
                        "fm_step" | "am_step" | "local_fm" | "local_am"
                    ))
                )))
            && self.telemetry.as_ref().is_some_and(|old| {
                (
                    old.front_source,
                    old.radio_family,
                    old.radio_subband,
                    old.radio_settings,
                    old.radio_pty_mode,
                    old.radio_pty_group,
                    parked(old),
                ) != (
                    next.front_source,
                    next.radio_family,
                    next.radio_subband,
                    next.radio_settings,
                    next.radio_pty_mode,
                    next.radio_pty_group,
                    parked(next),
                )
            })
    }

    pub(super) fn tuner_control(&self, id: &str) -> Option<Result<i16, &'static str>> {
        if !self.factory_home {
            return None;
        }
        let list = options(id)?;
        Some(
            self.telemetry
                .as_ref()
                .ok_or("Waiting for Pioneer")
                .and_then(|t| list.index(t)),
        )
    }

    pub(crate) fn tuner_source_off(&self) -> Option<u8> {
        if !matches!(self.menu.current(), Some(View::Leaf("radio" | "rds"))) {
            return None;
        }
        let t = self.telemetry.as_ref()?;
        let local = if t.radio_family == 1 {
            "local_fm"
        } else {
            "local_am"
        };
        self.tuner_control(local)?.ok()?;
        Some(t.front_source)
    }

    pub(crate) fn tuner_request(&self, cmd: Command) -> Option<(u32, i32, i32)> {
        if !self.factory_home || self.page != Page::Settings {
            return None;
        }
        let (id, index) = match (self.menu.current()?, cmd) {
            (
                View::Choices(open),
                Command::Choose(id @ ("fm_step" | "am_step" | "local_fm" | "local_am"), i),
            ) if open == id => (id, Some(i)),
            (
                View::Leaf("rds"),
                Command::Tap(id @ ("region" | "alternate" | "pi" | "traffic" | "news")),
            )
            | (View::Leaf("interrupt"), Command::Tap(id @ ("alarm" | "traffic" | "news"))) => {
                (id, None)
            }
            _ => return None,
        };
        let list = options(id)?;
        let t = self.telemetry.as_ref()?;
        let current = list.index(t).ok()?;
        let expected = list.values[current as usize];
        let target = *list.values.get(index.unwrap_or(1 - current) as usize)?;
        let stamp = i32::from_le_bytes([expected, t.front_source, t.radio_family, t.radio_subband]);
        Some((list.op, target.into(), stamp))
    }
}
