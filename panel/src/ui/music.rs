//! Stereo music high-pass preview. The graph edits the same discrete cutoff
//! as the list. Neither touch previews nor rendering send receiver commands.
use super::{item, Act, Area, Command, Frame, Icon, Panel};
use crate::menu::View;
use avh_controls::dsp::{cabin::MUSIC_HP_HZ, dolby::VIRTUAL_BASS_SRC_LOW_HZ};
use avh_state::Settings;
use core::f32::consts::{LOG10_2, PI};
use libm::{exp2f, log2f, roundf, tanf};

// Four octaves from 20 to 320 Hz. Leave room for the dB and Hz scales.
const LEFT: i32 = 168;
const OCTAVE: i32 = 84;
const RIGHT: i32 = LEFT + 4 * OCTAVE;
const TOP: i32 = 136;
const BOTTOM: i32 = TOP + 36 * 3;

fn x_at(hz: u8) -> i32 {
    LEFT + roundf(OCTAVE as f32 * log2f(f32::from(hz) / 20.0)) as i32
}

pub(super) fn cutoff_at(x: i32) -> i16 {
    // Off is an explicit choice, never a consequence of dragging too far.
    (1..MUSIC_HP_HZ.len())
        .min_by_key(|&i| x.abs_diff(x_at(MUSIC_HP_HZ[i])))
        .unwrap() as i16
}

#[derive(Clone, Copy)]
struct HighPass {
    hz: u8,
    butterworth: bool,
    fourth: bool,
}

impl HighPass {
    fn preview(s: &Settings) -> Self {
        let hz = MUSIC_HP_HZ[s.value("pcm_hp") as usize];
        // Both PCM engines share one high-pass stage. An explicit crossover
        // replaces the Bass Enhancer's rumble cut.
        if hz == 0
            && s.value("dolby_enable") != 0
            && s.value("dolby_profile") != 0
            && s.value("dolby_bass") != 0
        {
            return Self {
                hz: VIRTUAL_BASS_SRC_LOW_HZ as u8,
                butterworth: true,
                fourth: true,
            };
        }
        Self {
            hz,
            butterworth: s.value("pcm_shape") == 1,
            fourth: s.value("pcm_slope") != 1,
        }
    }

    fn response(self) -> impl Fn(f32) -> f32 {
        // Use the bilinear frequency ratio of the PCM filter at 48 kHz.
        // With order n and ratio r = tan(wc/2) / tan(w/2), the Butterworth
        // power gain is 1/(1+r^(2n)). LR cascades two half-order sections.
        // This form avoids subtracting nearly equal coefficients in f32.
        const SCALE: f32 = PI / 48_000.0;
        let corner = tanf(f32::from(self.hz) * SCALE);
        move |hz| {
            let r = corner / tanf(hz * SCALE);
            let mut power = r * r;
            if self.fourth {
                power *= power;
            }
            if self.butterworth {
                -10.0 * LOG10_2 * log2f(1.0 + power * power)
            } else {
                -20.0 * LOG10_2 * log2f(1.0 + power)
            }
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum MusicLock {
    Pending,
    Service,
    Routing,
    AutoEq,
    Timing,
    FullRange,
}

impl MusicLock {
    pub(super) fn reason(self) -> &'static str {
        match self {
            Self::Pending => "Waiting for the receiver",
            Self::Service => "Stereo DSP unavailable",
            Self::Routing => "Requires Standard speaker mode",
            Self::AutoEq => "Auto EQ is active or busy",
            Self::Timing => "Time alignment is active",
            Self::FullRange => "Requires full-range speakers",
        }
    }
}

impl Panel {
    pub(super) fn music_lock(&self, id: &str) -> Option<MusicLock> {
        use MusicLock::*;
        let delay = matches!(id, "pcm_left" | "pcm_right");
        if !self.factory_home {
            let s = &self.settings;
            if s.value("speaker_mode") != 0 {
                return Some(Routing);
            }
            if delay && s.value("time_align") != 0 {
                return Some(Timing);
            }
            return (id == "pcm_hp"
                && (s.mixer.sub() || s.value("front_hp") >= 2 || s.value("rear_hp") >= 2))
                .then_some(FullRange);
        }
        match self.telemetry.as_ref() {
            None => Some(Pending),
            Some(t) if t.ta_mask & 0x40 == 0 => Some(Service),
            Some(t) if t.speaker_mode != 1 => Some(Routing),
            Some(t) if !t.autoeq_idle() || t.autoeq_en != 1 => Some(AutoEq),
            Some(t) if delay && t.ta_mode != 1 => Some(Timing),
            Some(t) if !delay && t.ta_mask & 0x20 == 0 => Some(FullRange),
            _ => None,
        }
    }
}

impl Frame {
    pub(super) fn music_filters(&mut self, m: &Panel, favorites_full: bool) {
        let t = self.p.t;
        self.text_action(
            Area(614, 10, 122, 60),
            "Reset",
            Act::Menu(Command::Tap("pcm_reset")),
            true,
        );
        let blocked = m.music_lock("pcm_hp");
        let hp = HighPass::preview(&m.settings);
        let enhancer = hp.hz != 0 && m.settings.value("pcm_hp") == 0;
        self.music_chart(hp, enhancer, blocked);
        for (i, (id, label)) in [
            ("pcm_hp", "Cutoff"),
            ("pcm_shape", "Curve"),
            ("pcm_slope", "Slope"),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 78 + i as i32 * 70;
            let row = Area(552, y, 260, 70);
            let enabled = m.native_audio_blocked(id).is_none();
            let value = m.settings.value(id);
            let name = if id == "pcm_slope" && value == 0 && blocked.is_none() {
                "Auto · 24 dB/oct"
            } else {
                item(id).unwrap().options[value as usize]
            };
            self.group_item(Area(row.0, y + 2, row.2, 66), i == 0, i == 2, t.rail);
            self.p.left(
                Area(570, y, 70, 70),
                label,
                17,
                if enabled { t.text } else { t.hint },
            );
            self.p.right(
                Area(638, y, 134, 70),
                name,
                17,
                if enabled { t.key } else { t.hint },
            );
            if enabled {
                self.p.icon(Icon::Next, 790, row.cy(), 22, t.hint);
                self.cmd(row, Command::Tap(id));
            }
        }
        let delay_lock = m.music_lock("pcm_left");
        for (i, id) in ["pcm_left", "pcm_right"].into_iter().enumerate() {
            let y = 294 + i as i32 * 66;
            self.group_item(Area(108, y + 2, 704, 62), i == 0, i == 1, t.rail);
            let row = item(id).unwrap();
            if delay_lock.is_some() {
                let saved = row.formatted(m.settings.value(id));
                self.p.left(Area(122, y, 160, 66), row.label, 17, t.hint);
                self.p.right(
                    Area(530, y, 262, 66),
                    &alloc::format!("{saved} · Paused"),
                    17,
                    t.hint,
                );
            } else {
                self.row(m, row, Area(122, y, 690, 66));
            }
        }
        let note = if delay_lock.is_some() && delay_lock != blocked {
            "Turn time alignment off to adjust stereo delay."
        } else if favorites_full {
            "12 favorites pinned. Unpin one to add another."
        } else if blocked == Some(MusicLock::FullRange) {
            "Stereo high-pass stays off while the sub or speaker filters are active."
        } else if blocked == Some(MusicLock::Service) {
            "The receiver has no live stereo DSP service. Use the speaker controls above."
        } else if blocked.is_some() {
            "Your filter settings are kept while the high-pass is paused."
        } else if enhancer {
            "Bass Enhancer uses a 24 dB/oct Butterworth cut until you choose a cutoff."
        } else if hp.hz == 0 {
            "The graph previews the high-pass alone at 48 kHz. Delays change timing only."
        } else {
            "Drag to change the cutoff. The graph previews the high-pass alone at 48 kHz."
        };
        self.p.note(Area(116, 428, 696, 39), note, 16);
    }

    fn music_chart(&mut self, hp: HighPass, enhancer: bool, blocked: Option<MusicLock>) {
        let t = self.p.t;
        self.p.block(Area(108, 80, 434, 206), 24, t.rail);
        self.p
            .left(Area(126, 84, 208, 40), "Stereo high-pass", 19, t.text);
        let status = Area(336, 84, 186, 40);
        if let Some(reason) = blocked {
            self.p.right(status, "Paused", 17, t.hint);
            self.p
                .label(Area(126, 128, 396, 64), reason.reason(), 22, t.text);
            let second = match reason {
                MusicLock::AutoEq => ("Auto EQ", "autoeq"),
                MusicLock::Routing => ("Speaker setup", "speaker_output"),
                _ => ("Time alignment", "timing"),
            };
            for (x, (title, id)) in [(126, ("Speaker filters", "filters")), (330, second)] {
                self.text_action(
                    Area(x, 198, 192, 64),
                    title,
                    Act::Menu(Command::Open(View::Leaf(id))),
                    true,
                );
            }
            return;
        }
        self.cmd(Area(144, 120, 384, 158), Command::Slide("pcm_hp"));
        if hp.hz == 0 {
            self.p.right(status, "Off", 17, t.hint);
        } else if enhancer {
            self.p.right(
                status,
                &alloc::format!("Bass Enhancer · {} Hz", hp.hz),
                17,
                t.key,
            );
        } else {
            let db = if hp.butterworth { 3 } else { 6 };
            self.p.right(
                status,
                &alloc::format!("−{db} dB at {} Hz", hp.hz),
                17,
                t.key,
            );
        }

        for (i, label) in ["0 dB", "−12", "−24", "−36"].into_iter().enumerate() {
            let y = TOP + 36 * i as i32;
            self.p.right(Area(116, y - 12, 42, 24), label, 15, t.hint);
            self.p.block(Area(LEFT, y, RIGHT - LEFT + 1, 1), 0, t.edge);
        }
        for (i, label) in ["20", "40", "80", "160", "320 Hz"].into_iter().enumerate() {
            let x = LEFT + i as i32 * OCTAVE;
            self.p.block(Area(x, TOP, 1, BOTTOM - TOP), 0, t.edge);
            self.p
                .label(Area(x - 32, BOTTOM + 4, 64, 28), label, 15, t.hint);
        }
        if hp.hz == 0 {
            self.p.block(Area(LEFT, TOP - 2, RIGHT - LEFT, 4), 2, t.key);
            self.p.label(
                Area(LEFT, 168, RIGHT - LEFT, 44),
                "Drag to set cutoff",
                18,
                t.key,
            );
            return;
        }
        // Sample one segment at a time. Clip to the floor instead of drawing
        // a false horizontal response at -36 dB below the visible range.
        let db = hp.response();
        let y_at = |hz| TOP - roundf(db(hz) * 3.0) as i32;
        let mut prev = (LEFT, y_at(20.0));
        for x in (LEFT + 7..=RIGHT).step_by(7) {
            let next = (x, y_at(20.0 * exp2f((x - LEFT) as f32 / OCTAVE as f32)));
            if next.1 <= BOTTOM {
                if prev.1 > BOTTOM {
                    prev.0 += (x - prev.0) * (prev.1 - BOTTOM) / (prev.1 - next.1);
                    prev.1 = BOTTOM;
                }
                self.p.guide_line(&[prev, next], 5.0, t.key);
            }
            prev = next;
        }
        let x = x_at(hp.hz);
        let y = y_at(f32::from(hp.hz));
        for tick in (y + 12..BOTTOM).step_by(10) {
            self.p.block(Area(x - 1, tick, 2, 5), 1, t.key);
        }
        self.p.dot(x, y, 12., t.rail);
        self.p.dot(x, y, 9., t.key);
        self.p.dot(x, y, 4., t.on_key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{bridge::NativeTelemetry, screen::Contact, ui::Page};
    use avh_controls::dsp::cabin::Mixer;

    fn ready() -> Panel {
        let mut m = Panel {
            factory_home: true,
            telemetry: Some(NativeTelemetry {
                speaker_mode: 1,
                ta_mode: 1,
                autoeq_en: 1,
                autoeq_status: 1,
                ta_mask: 0x60,
                ..Default::default()
            }),
            page: Page::Settings,
            ..Default::default()
        };
        m.menu_action(Command::Open(View::Leaf("music_filters")), 0);
        m
    }

    #[test]
    fn preview_matches_the_stereo_mixer_impulse_response() {
        let mut s = Settings::default();
        // A flat profile isolates the high-pass. Sample the measured impulse
        // response below, at, and above the corner, including Auto.
        for (index, hz) in MUSIC_HP_HZ.into_iter().enumerate().skip(1) {
            let hz = f64::from(hz);
            s.set("pcm_hp", index as i16);
            for shape in 0..=1 {
                s.set("pcm_shape", shape);
                for slope in 0..=2 {
                    s.set("pcm_slope", slope);
                    let curve = HighPass::preview(&s).response();
                    let mut mixer = Mixer::new(48_000, s.mixer.tuning(), s.scene()).unwrap();
                    let mut bins = [(0.0_f64, 0.0_f64); 5];
                    let frequencies = [20.0, hz / 2.0, hz, hz * 2.0, 320.0];
                    for i in 0..16_384 {
                        let impulse = if i == 0 { 1.0 } else { 0.0 };
                        let [l, r, ..] = mixer.tick(impulse, impulse).0;
                        assert_eq!(l, r);
                        for ((re, im), f) in bins.iter_mut().zip(frequencies) {
                            let phase = core::f64::consts::TAU * f64::from(i) * f / 48_000.0;
                            *re += f64::from(l) * phase.cos();
                            *im -= f64::from(l) * phase.sin();
                        }
                    }
                    for ((re, im), f) in bins.into_iter().zip(frequencies) {
                        let db = 20.0 * re.hypot(im).log10();
                        assert!(
                            (db - f64::from(curve(f as f32))).abs() < 0.005,
                            "{hz} Hz, shape {shape}, slope {slope} at {f} Hz measured {db} dB"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn enhancer_cut_is_a_fallback_only() {
        let mut s = Settings::default();
        s.set("dolby_bass", 1);
        assert_eq!(HighPass::preview(&s).response()(40.), 0.);
        s.set("dolby_profile", 3);
        assert_eq!(HighPass::preview(&s).hz, 0);
        s.set("dolby_enable", 1);
        let hp = HighPass::preview(&s);
        assert_eq!(hp.hz, 40);
        assert!(hp.butterworth && hp.fourth);
        s.set("pcm_hp", 6);
        s.set("pcm_slope", 1);
        let hp = HighPass::preview(&s);
        assert_eq!(hp.hz, 63);
        assert!(!hp.butterworth && !hp.fourth);
    }

    #[test]
    fn dragging_previews_and_commits_only_supported_cutoffs() {
        let mut m = ready();
        let frame = m.render();
        let slider = Act::Menu(Command::Slide("pcm_hp"));
        let mut touch = Contact::surface();
        touch.set_native(true);
        touch.configure(&m.settings, false);
        assert_eq!(cutoff_at(0), 1);
        assert_eq!(cutoff_at(839), 9);
        for (i, hz) in MUSIC_HP_HZ.iter().enumerate().skip(1) {
            let x = x_at(*hz);
            assert_eq!(cutoff_at(x), i as i16);
            assert_eq!(frame.pick(x, TOP), Some(slider));
            assert_eq!(
                touch.point_at(x as u16, 180, true, &frame, i as u32 * 20),
                None
            );
            assert_eq!(touch.preview(), Some((slider, x)));
        }
        let preview = m.preview(touch.preview());
        assert_ne!(preview.p.pixels.data(), frame.p.pixels.data());
        assert_eq!(m.pcm_tuning(), (0, 0));
        let (act, x) = touch
            .point_at(x_at(125) as u16, 180, false, &frame, 210)
            .unwrap();
        m.apply(act, x);
        assert_eq!(m.pcm_tuning(), (9 << 15, 0));
        assert_eq!(m.render().p.pixels.data(), preview.p.pixels.data());
        assert_eq!(m.menu.current(), Some(View::Leaf("music_filters")));
        m.menu_action(Command::Tap("pcm_hp"), 0);
        m.menu_action(Command::Choose("pcm_hp", 0), 0);
        assert_eq!(m.pcm_tuning(), (0, 0));
    }

    #[test]
    fn paused_filter_shortcuts_open_the_correct_editor_without_editing_audio() {
        let mut m = ready();
        m.settings.set("pcm_hp", 7);
        m.telemetry.as_mut().unwrap().ta_mask = 0;
        let frame = m.render();
        let open = |leaf| Act::Menu(Command::Open(View::Leaf(leaf)));
        assert!(frame.center(open("filters")).is_some());
        assert!(frame.center(open("timing")).is_some());
        m.telemetry.as_mut().unwrap().ta_mask = 0x60;
        m.telemetry.as_mut().unwrap().autoeq_en = 2;
        let frame = m.render();
        assert!(frame.center(open("autoeq")).is_some());
        assert!(frame.center(open("timing")).is_none());
        m.apply(open("filters"), 0);
        assert_eq!(m.menu.current(), Some(View::Leaf("filters")));
        assert_eq!(m.settings.value("pcm_hp"), 7);
        assert_eq!(m.pcm_tuning(), (0, 0));
    }

    #[test]
    fn cancellation_and_new_locks_preserve_the_selected_cutoff() {
        let mut m = ready();
        m.settings.set("pcm_hp", 7);
        let frame = m.render();
        let slide = Act::Menu(Command::Slide("pcm_hp"));
        let mut touch = Contact::surface();
        touch.set_native(true);
        touch.configure(&m.settings, false);
        assert_eq!(touch.point_at(252, 150, true, &frame, 1), None);
        assert!(touch.preview().is_some());
        assert_eq!(touch.point_at(252, 300, true, &frame, 10), None);
        assert_eq!(touch.preview(), None);
        assert_eq!(touch.point_at(252, 300, false, &frame, 30), None);
        assert_eq!(m.settings.value("pcm_hp"), 7);
        let ready = m.telemetry.unwrap();
        for (speaker_mode, autoeq_en, ta_mask) in
            [(2, 1, 0x60), (1, 2, 0x60), (1, 1, 0x40), (1, 1, 0x20)]
        {
            m.telemetry = Some(NativeTelemetry {
                speaker_mode,
                autoeq_en,
                ta_mask,
                ..ready
            });
            assert_eq!(m.render().center(slide), None);
            m.apply(slide, x_at(40));
            assert_eq!(m.settings.value("pcm_hp"), 7);
            assert_eq!(m.pcm_tuning(), (0, 0));
        }
        m.telemetry = Some(NativeTelemetry {
            ta_mode: 2,
            ..ready
        });
        let frame = m.render();
        assert!(frame.center(slide).is_some());
        assert!(frame
            .center(Act::Menu(Command::Slide("pcm_left")))
            .is_none());
        assert_eq!(m.pcm_tuning(), (7 << 15, 0));
    }
}
