//! CarPlay prompts, Android Auto prompts and active AppRadio mixes can
//! use the secondary channel. Never fall through to master or call volume.
use super::{phone, Act, Area, Command, Frame, Icon, Page, Panel, View};
use crate::bridge::{
    NativeTelemetry, AVH_ACT_GUIDANCE_MUTE, AVH_ACT_GUIDANCE_STEP, AVH_MUTE_MUTED, AVH_PROJ_AA_NAV,
    AVH_PROJ_AA_VIDEO,
};
use alloc::format;

#[derive(Clone, Copy, Eq, PartialEq)]
enum Mixer {
    CarPlay,
    AndroidAuto,
    AppRadio,
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct Guidance {
    ticket: u32,
    level: u8,
    mute: u8,
    mixer: Mixer,
}

impl Guidance {
    fn read(t: &NativeTelemetry) -> Result<Self, &'static str> {
        let [level, mute, source, _] = t.guidance.to_le_bytes();
        let mixer = match (t.carplay_raw, t.aap_connected, source) {
            (1, 0, 3) => Mixer::CarPlay,
            (0 | 3, 1, 4) if t.aap_allowed == 1 => Mixer::AndroidAuto,
            (0, 0, 5 | 6) => Mixer::AppRadio,
            (0 | 3, 0, _) => {
                return Err("Connect CarPlay, Android Auto or an active AppRadio mix.")
            }
            (_, _, 0) => return Err("Waiting for the receiver to report phone volume."),
            _ => return Err("Wait for the phone connection to settle."),
        };
        if phone::busy(t) {
            return Err("Phone audio controls pause during calls and pairing.");
        }
        if t.top_window != 43
            || t.ext_mode != 0
            || t.cam_mode != 0
            || t.vol_osd_active != 0
            || t.proj_audio_focus & AVH_PROJ_AA_VIDEO != 0
        {
            return Err("Return to Material Home to adjust phone audio.");
        }
        if !matches!(t.front_source, 1 | 2 | 6 | 8..=29 | 31..=34)
            || !t.autoeq_idle()
            || level > 31
            || !matches!(mute, 1 | 2)
        {
            return Err("Waiting for the receiver to report phone volume.");
        }
        Ok(Self {
            ticket: t.guidance,
            level,
            mute,
            mixer,
        })
    }

    fn ready(self) -> bool {
        self.ticket >> 24 != 0
    }

    fn can_step(self, step: i8) -> bool {
        self.ready() && matches!((step, self.level), (-1, 1..=31) | (1, 0..=30))
    }
}

impl Panel {
    #[cfg(any(test, target_os = "none"))]
    pub(crate) fn guidance_interrupted(&self, next: &NativeTelemetry) -> bool {
        self.page == Page::Settings
            && self.menu.current() == Some(View::Leaf("guidance"))
            && self.telemetry.as_ref().is_some_and(|old| {
                old.front_source != next.front_source || Guidance::read(old) != Guidance::read(next)
            })
    }

    pub(crate) fn guidance_request(&self, act: Act) -> Option<(u32, i32, i32)> {
        if !self.factory_home
            || self.page != Page::Settings
            || self.menu.current() != Some(View::Leaf("guidance"))
            || self.vol_hud_active
        {
            return None;
        }
        let g = Guidance::read(self.telemetry.as_ref()?).ok()?;
        match act {
            Act::GuidanceStep(step, key) if key == g.ticket && g.can_step(step) => {
                Some((AVH_ACT_GUIDANCE_STEP, step.into(), key as i32))
            }
            Act::GuidanceMute(target, key)
                if g.ready() && key == g.ticket && target == 3 - g.mute =>
            {
                Some((AVH_ACT_GUIDANCE_MUTE, target.into(), key as i32))
            }
            _ => None,
        }
    }
}

impl Frame {
    pub(super) fn guidance(&mut self, m: &Panel, favorites_full: bool) {
        let t = self.p.t;
        let tel = m.telemetry.as_ref();
        self.p.block(Area(110, 82, 700, 240), 28, t.rail);
        match tel.ok_or("Waiting for Pioneer.").and_then(Guidance::read) {
            Err(reason) => {
                self.p.icon(Icon::Symbol('\u{e050}'), 156, 133, 32, t.key);
                self.p
                    .left(Area(188, 104, 570, 58), "Phone audio", 24, t.text);
                self.p.left(Area(137, 163, 640, 50), reason, 18, t.hint);
                self.text_action(
                    Area(137, 232, 233, 64),
                    "Phone projection",
                    Act::Menu(Command::Open(View::Leaf("projection"))),
                    true,
                );
            }
            Ok(g) => {
                let (name, icon) = match g.mixer {
                    Mixer::CarPlay => ("Apple CarPlay", Icon::Source(0)),
                    Mixer::AndroidAuto => ("Android Auto", Icon::Source(1)),
                    Mixer::AppRadio => ("AppRadio Mode +", Icon::Symbol('\u{e050}')),
                };
                self.p.icon(icon, 154, 125, 30, t.key);
                self.p.left(Area(184, 98, 290, 54), name, 22, t.text);
                self.p.right(
                    Area(480, 98, 300, 54),
                    &format!("{} / 31", g.level),
                    25,
                    t.key,
                );
                for (x, icon, step) in [(167, Icon::Minus, -1), (753, Icon::Plus, 1)] {
                    let active = g.can_step(step);
                    self.p
                        .dot(x, 195, 33., if active { t.shade } else { t.edge });
                    self.p
                        .icon(icon, x, 195, 30, if active { t.on_shade } else { t.hint });
                    if active {
                        self.add(Area(x - 40, 155, 80, 80), Act::GuidanceStep(step, g.ticket));
                    }
                }
                for i in 0..31 {
                    let ink = if i < g.level { t.key } else { t.edge };
                    self.p
                        .block(Area(214 + 16 * i32::from(i), 183, 12, 24), 5, ink);
                }
                let muted = g.mute == AVH_MUTE_MUTED;
                let state = if g.mixer == Mixer::AppRadio {
                    if muted {
                        "App audio muted"
                    } else {
                        "App audio"
                    }
                } else if muted {
                    "Guidance muted"
                } else if g.mixer == Mixer::AndroidAuto
                    && tel.is_some_and(|v| v.proj_audio_focus & AVH_PROJ_AA_NAV != 0)
                {
                    "Navigation audio active"
                } else {
                    "Navigation prompts"
                };
                self.p.left(Area(137, 240, 372, 64), state, 18, t.text);
                let r = Area(564, 239, 218, 66);
                if g.ready() {
                    let label = match (g.mixer, muted) {
                        (Mixer::AppRadio, true) => "Unmute app",
                        (Mixer::AppRadio, false) => "Mute app",
                        (_, true) => "Unmute prompts",
                        (_, false) => "Mute prompts",
                    };
                    self.text_action(r, label, Act::GuidanceMute(3 - g.mute, g.ticket), true);
                } else {
                    self.p.label(r, "Updating…", 17, t.hint);
                }
            }
        }
        let music = match tel.map(|t| t.mute_level) {
            Some(1) => "Keep playing",
            Some(2) => "Mute music",
            Some(3) => "Lower music",
            _ => "Output & muting",
        };
        let app = match tel.map(|t| t.app_radio) {
            Some(1) => "Head unit",
            Some(2) => "Phone",
            _ => "Input & output",
        };
        for (x, title, value, page) in [
            (110, "Music during prompts", music, "speaker_output"),
            (466, "AppRadio sound", app, "input"),
        ] {
            let r = Area(x, 334, 344, 86);
            self.p.block(r, 23, t.rail);
            self.p.left(Area(x + 22, 343, 265, 36), title, 18, t.text);
            self.p.left(Area(x + 22, 378, 265, 30), value, 16, t.key);
            self.p.icon(Icon::Next, x + 311, r.cy(), 24, t.hint);
            self.add(r, Act::Menu(Command::Open(View::Leaf(page))));
        }
        if favorites_full {
            self.p.note(
                Area(116, 428, 696, 39),
                "12 favorites pinned. Unpin one to add another.",
                16,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::AVH_PROJ_AA_CALL;

    fn fixture() -> Panel {
        let mut panel = Panel {
            factory_home: true,
            page: Page::Settings,
            telemetry: Some(NativeTelemetry {
                front_source: 2,
                top_window: 43,
                cam_mode: 0,
                autoeq_status: 1,
                carplay_raw: 3,
                aap_connected: 1,
                aap_allowed: 1,
                guidance: 0x8004_0110,
                ..Default::default()
            }),
            ..Panel::default()
        };
        panel.menu_action(Command::Open(View::Leaf("guidance")), 0);
        panel
    }

    #[test]
    fn mute_and_steps_require_live_receiver_readings() {
        let mut p = fixture();
        let t = p.telemetry.unwrap();
        let valid = Act::GuidanceStep(1, t.guidance);
        assert_eq!(p.guidance_request(valid), Some((130, 1, t.guidance as i32)));
        for act in [
            Act::GuidanceStep(1, t.guidance ^ 1),
            Act::GuidanceStep(-1, t.guidance ^ 0x100),
            Act::GuidanceStep(2, t.guidance),
            Act::GuidanceMute(1, t.guidance),
            Act::GuidanceMute(0, t.guidance),
        ] {
            assert_eq!(p.guidance_request(act), None);
        }
        for next in [
            NativeTelemetry {
                front_source: 30,
                ..t
            },
            NativeTelemetry {
                top_window: 20,
                ..t
            },
            NativeTelemetry { cam_mode: 1, ..t },
            NativeTelemetry { ext_mode: 4, ..t },
            NativeTelemetry {
                autoeq_status: 2,
                ..t
            },
            NativeTelemetry {
                vol_osd_active: 1,
                ..t
            },
            NativeTelemetry {
                bt_hfp_state: 2,
                ..t
            },
            NativeTelemetry {
                proj_audio_focus: AVH_PROJ_AA_VIDEO,
                ..t
            },
            NativeTelemetry {
                proj_audio_focus: AVH_PROJ_AA_CALL,
                ..t
            },
            NativeTelemetry {
                aap_connected: 0,
                ..t
            },
            NativeTelemetry {
                aap_allowed: 0,
                ..t
            },
            NativeTelemetry {
                carplay_raw: 1,
                ..t
            },
            NativeTelemetry {
                guidance: 0x8004_0120,
                ..t
            },
            NativeTelemetry {
                guidance: 0x8004_0310,
                ..t
            },
            NativeTelemetry {
                guidance: 0x8003_0110,
                ..t
            },
        ] {
            p.telemetry = Some(next);
            assert!(Guidance::read(&next).is_err());
            assert_eq!(p.guidance_request(valid), None);
        }
        p.telemetry = Some(t);
        p.vol_hud_active = true;
        assert_eq!(p.guidance_request(valid), None);
        p.vol_hud_active = false;
        p.menu_action(Command::Back, 0);
        assert_eq!(p.guidance_request(valid), None);
    }

    #[test]
    fn appradio_controls_are_bound_to_the_observed_mix_and_phone() {
        let mut p = fixture();
        let mut t = NativeTelemetry {
            carplay_raw: 0,
            aap_connected: 0,
            guidance: 0x8305_0110,
            ..p.telemetry.unwrap()
        };
        let hold = Act::GuidanceStep(1, t.guidance);
        for route in [5u8, 6] {
            t.guidance = u32::from_le_bytes([16, 1, route, 0x83]);
            p.telemetry = Some(t);
            let mute = Act::GuidanceMute(2, t.guidance);
            assert!(Guidance::read(&t).unwrap().mixer == Mixer::AppRadio);
            let f = p.render();
            assert!(f.center(mute).is_some());
            assert_eq!(p.guidance_request(mute), Some((131, 2, t.guidance as i32)));
            assert_eq!(p.guidance_request(hold).is_some(), route == 5);
            for (cp, aa) in [(3, 0), (1, 0), (0, 1)] {
                p.telemetry = Some(NativeTelemetry {
                    carplay_raw: cp,
                    aap_connected: aa,
                    ..t
                });
                assert_eq!(p.guidance_request(mute), None);
            }
        }
        t.guidance = 0x0006_0210; // readback still pending
        p.telemetry = Some(t);
        assert!(p
            .render()
            .center(Act::GuidanceMute(1, t.guidance))
            .is_none());
        assert_eq!(p.guidance_request(Act::GuidanceStep(-1, t.guidance)), None);
    }

    #[test]
    fn native_targets_follow_echoes_and_ignore_portable_percentages() {
        let mut p = fixture();
        let before = p.settings.clone();
        for cmd in [
            Command::Delta("cp_guidance", 1),
            Command::Slide("aa_guidance"),
            Command::Tap("guide_mute"),
            Command::Slide("app_volume"),
            Command::Tap("app_mute"),
        ] {
            p.menu_action(cmd, 320);
        }
        assert_eq!(p.settings, before);
        for (key, minus, plus, target) in [
            (0x8004_0100, false, true, 2),
            (0x8104_021f, true, false, 1),
            (0x8204_0117, true, true, 2),
            (0x0004_0217, false, false, 0), // busy
            (0x0000_0000, false, false, 0),
        ] {
            p.telemetry.as_mut().unwrap().guidance = key;
            let f = p.render();
            for (act, active) in [
                (Act::GuidanceStep(-1, key), minus),
                (Act::GuidanceStep(1, key), plus),
                (Act::GuidanceMute(1, key), target == 1),
                (Act::GuidanceMute(2, key), target == 2),
            ] {
                assert_eq!(f.center(act).is_some(), active);
                assert_eq!(p.guidance_request(act).is_some(), active);
                if let Some((x, y)) = f.center(act) {
                    assert_eq!(f.pick(x + 28, y + 22), Some(act));
                }
            }
            assert!(f.center(Act::Menu(Command::Slide("cp_guidance"))).is_none());
            for page in ["speaker_output", "input"] {
                assert!(f
                    .center(Act::Menu(Command::Open(View::Leaf(page))))
                    .is_some());
            }
        }
        p.factory_home = false;
        let f = p.render();
        assert!(f.center(Act::Menu(Command::Slide("cp_guidance"))).is_some());
        assert!(f.center(Act::Menu(Command::Slide("app_volume"))).is_some());
    }
}
