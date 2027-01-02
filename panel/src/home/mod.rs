//! Replacement Home application for the display CPU. The board owns the layer,
//! RTC and storage. This application owns navigation, hit testing, rendering,
//! touch filtering and the settings profile. It needs no Linux process.
use crate::{
    bridge::{
        ACTION_CAP, AVH_ACT_AUTOEQ, AVH_ACT_AUTOEQ_MEASURE, AVH_ACT_AUX_EN, AVH_ACT_BT_AUDIO_EN,
        AVH_ACT_CAM_EN, AVH_ACT_CAM_GUIDES, AVH_ACT_CROSSOVER_HP, AVH_ACT_DAP_SYNC,
        AVH_ACT_AV_OPEN, AVH_ACT_DIMMER_PERSIST, AVH_ACT_DISC_OPEN, AVH_ACT_DISPLAY_OFF,
        AVH_ACT_EXPORT_LOGS,
        AVH_ACT_FOLDER_STEP, AVH_ACT_LISTEN_POS, AVH_ACT_LOAD_SOUND, AVH_ACT_MEDIA_LIST,
        AVH_ACT_MUTE_TOGGLE, AVH_ACT_OPEN_CAMERA, AVH_ACT_OPEN_PIONEER_SRC, AVH_ACT_PIC_ADJUST,
        AVH_ACT_REAR_OUT, AVH_ACT_SAVE_SOUND, AVH_ACT_SLA, AVH_ACT_SMARTPHONE_MODE,
        AVH_ACT_SOURCE_OFF, AVH_ACT_SPK_LEVEL, AVH_ACT_USB_MTP, AVH_ACT_VOL_DOWN, AVH_ACT_VOL_UP,
    },
    draw::{kernel, Area, Dirty, MotionPatch, Tiles},
    menu::{Command, View},
    screen::Contact,
    ui::{Act, Frame, Page, Panel},
};
use alloc::{collections::VecDeque, sync::Arc, vec::Vec};
use avh_state::{
    clock::Date,
    connection::{Mode, Status},
    Settings,
};
use core::sync::atomic::{AtomicU32, Ordering};

mod abi;
mod audio;
mod files;
mod owner;
mod pixels;
#[cfg(test)]
mod radio_tests;
#[cfg(test)]
mod redraw_tests;
#[cfg(test)]
mod tests;
pub use pixels::Format;

pub const PROFILE_MAX: usize = 65536;
pub const IMAGE_BYTES: usize = 840 * 480 * 3;
pub const FRAME: i32 = 1;
pub const PROFILE: i32 = 2;
pub const SOURCE: i32 = 4;
pub const POLICY: i32 = 8;
pub const LIGHT: i32 = 16;
pub const SOUND: i32 = 32;
pub const TRANSPORT: i32 = 64;
pub const QUERY: i32 = 128;
pub const FACTORY: i32 = 256;
pub const INVALID: i32 = -1;
pub const STATE: i32 = -2;
pub const BUSY: i32 = -3;
pub const SPACE: i32 = -4;
pub const STALE: i32 = -5;
pub const BAD_PROFILE: i32 = -6;
pub type Reply<T> = Result<T, i32>;

/// The token is global to this boot, so an input queued before a stop/start
/// cannot commit a touch in a later session.
static NEXT: AtomicU32 = AtomicU32::new(1);
fn token() -> u32 {
    loop {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        if n != 0 {
            return n;
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Input {
    Down(u16, u16),
    Move(u16, u16),
    Up(u16, u16),
    Cancel,
    Home,
    Back,
    Eq,
    Sub,
    Light,
    Settings,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct StatusReport {
    pub focus: u32,
    pub revision: u32,
    pub frame: u32,
    pub source: u32,
    pub policy: u32,
    pub brightness: u32,
    pub dark: u32,
    pub night: u32,
    pub sound_revision: u32,
    pub page: u32,
    pub detail: u32,
    pub session: u32,
    pub item: u32,
    pub transport: u32,
    pub argument: u32,
}
pub(super) const INTENT_EQ_PARTIAL: u16 = 1 << 0;
pub(super) const INTENT_EQ_BULK: u16 = 1 << 1;
pub(super) const INTENT_SLOT_SWITCH: u16 = 1 << 2;
pub(super) const INTENT_SUB_EN: u16 = 1 << 3;
pub(super) const INTENT_SUB_CUTOFF: u16 = 1 << 4;
pub(super) const INTENT_SUB_SLOPE: u16 = 1 << 5;
pub(super) const INTENT_SUB_PHASE: u16 = 1 << 6;
pub(super) const INTENT_SUB_LEVEL: u16 = 1 << 7;
pub(super) const INTENT_UNDO: u16 = 1 << 8;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct SoundIntent {
    pub eq_mask: u16,
    pub flags: u16,
}

impl SoundIntent {
    fn band_range(first: usize, last: usize) -> u16 {
        let mut mask = 0u16;
        let end = last.min(12);
        let mut i = first;
        while i <= end {
            mask |= 1u16 << i;
            i += 1;
        }
        mask
    }

    fn for_action(act: Act) -> Self {
        use crate::ui::Knob;
        match act {
            Act::TuneBand(i) => Self {
                eq_mask: 1u16 << i.min(12),
                flags: INTENT_EQ_PARTIAL,
            },
            Act::Adjust(Knob::Equalize(a, b), _) | Act::Slide(Knob::Equalize(a, b)) => Self {
                eq_mask: Self::band_range(a, b),
                flags: INTENT_EQ_PARTIAL,
            },
            Act::Flat | Act::Menu(Command::Choose("recipe", _)) => Self {
                eq_mask: 0x1fff,
                flags: INTENT_EQ_BULK,
            },
            Act::Preset(_) | Act::Menu(Command::Choose("slot", _)) => Self {
                eq_mask: 0,
                flags: INTENT_SLOT_SWITCH,
            },
            Act::Menu(Command::Tap("copy")) => Self {
                eq_mask: 0x1fff,
                flags: INTENT_EQ_BULK | INTENT_SLOT_SWITCH,
            },
            Act::Menu(Command::Confirm("load_audio" | "reset_audio" | "reset_all")) => Self {
                eq_mask: 0x1fff,
                flags: INTENT_EQ_BULK
                    | INTENT_SLOT_SWITCH
                    | INTENT_SUB_EN
                    | INTENT_SUB_CUTOFF
                    | INTENT_SUB_SLOPE
                    | INTENT_SUB_PHASE
                    | INTENT_SUB_LEVEL,
            },
            Act::Undo | Act::Menu(Command::Tap("undo")) => Self {
                eq_mask: 0,
                flags: INTENT_UNDO,
            },
            Act::Sub => Self {
                eq_mask: 0,
                flags: INTENT_SUB_EN,
            },
            Act::Adjust(Knob::Cutoff, _) | Act::Slide(Knob::Cutoff) => Self {
                eq_mask: 0,
                flags: INTENT_SUB_CUTOFF,
            },
            Act::Menu(Command::Choose("lp_order", 0 | 1)) => Self {
                eq_mask: 0,
                flags: INTENT_SUB_SLOPE,
            },
            Act::Phase => Self {
                eq_mask: 0,
                flags: INTENT_SUB_PHASE,
            },
            Act::Adjust(Knob::Trim, _) | Act::Slide(Knob::Trim) => Self {
                eq_mask: 0,
                flags: INTENT_SUB_LEVEL,
            },
            Act::Reset => Self {
                eq_mask: 0,
                flags: INTENT_SUB_EN | INTENT_SUB_CUTOFF | INTENT_SUB_PHASE | INTENT_SUB_LEVEL,
            },
            _ => Self::default(),
        }
    }
}

pub(super) const STAGE_INTENT_BALANCE: u8 = 1 << 0;
pub(super) const STAGE_INTENT_FADER: u8 = 1 << 1;
pub(super) const STAGE_INTENT_CENTER: u8 = 1 << 2;

fn stage_intent_for_action(act: Act) -> u8 {
    match act {
        Act::Menu(Command::Slide("balance") | Command::Delta("balance", _)) => STAGE_INTENT_BALANCE,
        Act::Menu(Command::Slide("fader") | Command::Delta("fader", _)) => STAGE_INTENT_FADER,
        Act::Menu(Command::Tap("center")) => STAGE_INTENT_CENTER,
        _ => 0,
    }
}

// One physical release edits at most one field. Loading settings, switching
// EQ slots and undoing other controls never imply a tone request.
fn tone_edit(act: Act) -> Option<(&'static str, u8)> {
    match act {
        Act::Menu(Command::Slide("boost") | Command::Delta("boost", _)) => Some(("boost", 1)),
        Act::Menu(Command::Choose("loudness", _)) => Some(("loudness", 2)),
        Act::Menu(Command::Choose("leveler", _)) => Some(("leveler", 4)),
        Act::Menu(Command::Choose("retriever", _)) => Some(("retriever", 8)),
        _ => None,
    }
}

// The low four bits of blocked_sound_edits correspond to the tone fields.
// Stage shares their permission gate but may be available without any of them.
const BLOCK_STAGE: u8 = 1 << 4;

// Presets own only these two tone fields. Boost and Loudness are manual, even
// when an old receiver readback happens to match a previous preset's values.
const DSP_TONES: [(&str, u8); 2] = [("leveler", 4), ("retriever", 8)];

/// Compute a subtle, reversible spatial soundstage contour for Pioneer's 13-band GEQ
/// (even dB steps in `-4..=+4` dB across `1.25k-12.5k Hz`).
/// Pass `virt = 0` when preset effects handle it in `compose_hardware_dsp`.
fn spatial_stage_contour(virt: i16, space: i16, width: i16) -> [i8; 13] {
    let mut acc = [0.0f32; 13];

    let w_delta = width.clamp(0, 150) - 100;
    if w_delta < -5 {
        let norm = (-w_delta as f32) / 100.0;
        let weights = [
            0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.6, -2.2, -2.8, -3.4, -3.8,
        ];
        for i in 7..13 {
            acc[i] += weights[i] * norm;
        }
    } else if w_delta > 5 {
        let norm = (w_delta as f32) / 50.0;
        let weights = [
            0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.6, 2.2, 2.6, 3.2, 3.6,
        ];
        for i in 7..13 {
            acc[i] += weights[i] * norm;
        }
    }

    match space {
        1 => {
            let weights = [
                0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.2, 1.6, 1.8, 2.0, 2.0,
            ];
            for i in 7..13 {
                acc[i] += weights[i];
            }
        }
        2 => {
            let weights = [
                0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.4, 1.8, 2.0, 2.4, 3.0, 3.2,
            ];
            for i in 7..13 {
                acc[i] += weights[i];
            }
        }
        _ => {}
    }

    match virt {
        1 => {
            let weights = [
                0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.6, 1.0, 1.4, 1.6, 1.8, 2.0,
            ];
            for i in 7..13 {
                acc[i] += weights[i];
            }
        }
        2 => {
            let weights = [
                0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.2, 1.6, 2.0, 2.2, 2.6, 2.8,
            ];
            for i in 7..13 {
                acc[i] += weights[i];
            }
        }
        _ => {}
    }

    core::array::from_fn(|i| {
        let clamped = acc[i].clamp(-4.0, 4.0);
        ((libm::roundf(clamped / 2.0) as i32) * 2).clamp(-4, 4) as i8
    })
}

/// Map Stereo soundstage settings onto Pioneer's real Sound Retriever register (`0=Off`, `1=Mode1`, `2=Mode2`).
fn spatial_retriever(virt: i16, space: i16, width: i16) -> u8 {
    let from_virt = virt.clamp(0, 2) as u8;
    let from_space = space.clamp(0, 2) as u8;
    let from_width = if width >= 130 {
        2
    } else if width > 105 {
        1
    } else {
        0
    };
    from_virt.max(from_space).max(from_width)
}

/// Two frames that differ in this rarely share any pixels.
type Shown = (Page, Option<View>, [bool; 6]);

/// Some of the pixels are only known to the VM host.
const HOST_PIXELS: bool = cfg!(all(feature = "vm-display", target_os = "none"));

pub struct Home {
    panel: Panel,
    frame: Option<Frame>,
    touch: Contact,
    pressed: Option<u32>,
    press_started_ms: u32,
    preview_visible: bool,
    local: u32,
    focus: u32,
    revision: u32,
    generation: u32,
    policy: u32,
    sound_revision: u32,
    sound_intent: SoundIntent,
    sound_captured_rev: u32,
    stage_intent: u8,
    stage_captured_rev: u32,
    tone_intent: u8,
    tone_edit_revision: u32,
    blocked_sound_edits: u8,
    dsp_base_eq: [Option<[i8; 13]>; 2],
    dsp_base_tone: Option<[i16; DSP_TONES.len()]>,
    dsp_active: bool,
    standalone_virtualizer: bool,
    native_actions: VecDeque<(u32, i32, i32)>,
    anim_enabled: bool,
    bt_art: crate::artwork::chunks::Chunks,
    /// Everything drawn since [`Home::take_dirty`].
    dirty: Dirty,
    /// Checksums of the frame, apart from what was drawn in `touched` later.
    tiles: Tiles,
    touched: Dirty,
    /// The view in the frame. None if something else overwrote its pixels.
    shown: Option<Shown>,
    motion_patch: MotionPatch,
    session: u32,
    // Last confirmed stock input for this grant. Some(0) means a tile was
    // tapped before the first poll, so the first sample is a baseline only.
    front_baseline: Option<u8>,
    /// Source picked just before the display was lost, see `release`.
    resume_source: Option<u8>,
    readback_due: bool,
    command: (u32, u32),
}
impl Home {
    pub fn start(profile: &[u8], local: u32, lights: Option<bool>) -> Reply<Self> {
        if profile.len() > PROFILE_MAX || Date::from_minutes(local).is_none() {
            return Err(INVALID);
        }
        let settings = if profile.is_empty() {
            Settings::default()
        } else {
            Settings::parse(profile).map_err(|_| BAD_PROFILE)?
        };
        let mut panel = Panel::new(settings);
        panel.receiver_build = true;
        panel.time_unset = local == 0;
        panel.headlights = lights;
        let mut result = Self {
            panel,
            frame: None,
            touch: Contact::surface(),
            pressed: None,
            press_started_ms: 0,
            preview_visible: false,
            local,
            focus: 0,
            revision: token(),
            generation: 0,
            policy: 0,
            sound_revision: token(),
            sound_intent: SoundIntent::default(),
            sound_captured_rev: 0,
            stage_intent: 0,
            stage_captured_rev: 0,
            tone_intent: 0,
            tone_edit_revision: 0,
            blocked_sound_edits: 0,
            dsp_base_eq: [None; 2],
            dsp_base_tone: None,
            dsp_active: false,
            standalone_virtualizer: false,
            native_actions: VecDeque::new(),
            anim_enabled: false,
            bt_art: Default::default(),
            dirty: Dirty::full(),
            tiles: Tiles::default(),
            touched: Dirty::default(),
            shown: None,
            motion_patch: MotionPatch::default(),
            session: 0,
            front_baseline: None,
            resume_source: None,
            readback_due: false,
            command: (0, 0),
        };
        result.environment();
        Ok(result)
    }
    pub(crate) fn queue_native_action(&mut self, op: u32, arg0: i32, arg1: i32) {
        if self.native_actions.len() >= ACTION_CAP {
            self.native_actions.pop_front();
        }
        self.native_actions.push_back((op, arg0, arg1));
    }
    pub(crate) fn queue_dap_sync(&mut self) {
        let s = &self.panel.settings;
        let enabled = u32::from(s.value("dolby_enable") != 0);
        let profile = (s.value("dolby_profile").clamp(0, 5)) as u32;
        // DAP1 uses the processor IDs from linux-dap/avh_dap_cfg.h, not
        // the four indices stored in the Material Intelligent EQ menu.
        use avh_controls::DolbyIeq;
        let ieq = match DolbyIeq::from_index(s.value("dolby_ieq")) {
            DolbyIeq::Off => 0,
            DolbyIeq::Detailed => 5,
            DolbyIeq::Balanced => 1,
            DolbyIeq::Warm => 2,
        };
        let dialogue = (s.value("dolby_dialogue").clamp(0, 3)) as u32;
        let bass = u32::from(s.value("dolby_bass") != 0);
        let leveler = u32::from(s.value("dolby_leveler") != 0);
        let virt = (s.value("dolby_virtualizer").clamp(0, 2)) as u32;
        let space = (s.value("space").clamp(0, 2)) as u32;
        let width = s.value("stereo_width").clamp(50, 150) as i32;
        let packed = enabled
            | (profile << 1)
            | (ieq << 4)
            | (dialogue << 7)
            | (bass << 9)
            | (leveler << 10)
            | (virt << 11)
            | (space << 13);
        self.native_actions
            .retain(|&(op, _, _)| op != AVH_ACT_DAP_SYNC);
        let (hp, delays) = self.panel.pcm_tuning();
        self.queue_native_action(AVH_ACT_DAP_SYNC, (packed | hp) as i32, width | delays);
    }
    pub fn status(&self) -> StatusReport {
        let s = &self.panel.settings;
        StatusReport {
            focus: self.focus,
            session: self.session,
            item: self.panel.now.map_or(0, |v| v.item),
            transport: self.command.0,
            argument: self.command.1,
            revision: self.revision,
            frame: self.generation,
            source: s.mixer.active_source().into(),
            policy: self.policy,
            brightness: self.panel.light_request().into(),
            dark: u32::from(self.panel.dark()),
            night: u32::from(s.mixer.night()),
            sound_revision: self.sound_revision,
            detail: match (self.panel.page, self.panel.menu.current()) {
                (Page::Settings, Some(View::Leaf(id))) => avh_state::catalog::detail_code(id),
                (Page::Settings, Some(View::Dial)) => avh_state::catalog::detail_code("calls"),
                (Page::Settings, Some(View::WheelSetup(_))) => avh_state::catalog::detail_code("wheel"),
                (Page::Settings, Some(View::WheelKey { .. })) => {
                    avh_state::catalog::detail_code("wheel_learn")
                }
                (Page::Settings, Some(View::Choices("zoom"))) => {
                    avh_state::catalog::detail_code("screen")
                }
                _ => 0,
            },
            page: match self.panel.page {
                Page::Home => 0,
                Page::Eq => 1,
                Page::Sub => 2,
                Page::Light => 3,
                Page::Settings => 4,
                Page::Phone(Mode::Apple) => 5,
                Page::Phone(Mode::Android) => 6,
                Page::Player => 7,
            },
        }
    }
    /// Read catalog controls as signed values. A complete set must be read
    /// against one revision. Status rows and action buttons have no setting.
    pub fn setting(&self, revision: u32, key: &str) -> Reply<i16> {
        use avh_state::catalog::{item, Kind};
        if revision != self.revision {
            return Err(STALE);
        }
        if key == "contrast" {
            return Ok(i16::from(self.panel.settings.contrast));
        }
        let row = item(key).ok_or(INVALID)?;
        if !matches!(row.kind, Kind::Toggle | Kind::Range | Kind::Choice) {
            return Err(INVALID);
        }
        let value =
            Date::on_receiver(self.local, || self.panel.settings.value(key)).ok_or(STATE)?;
        if !row.valid(value) {
            return Err(INVALID);
        }
        Ok(value)
    }
    pub fn snapshot(&self) -> Reply<Vec<u8>> {
        let b = self.panel.settings.encode().map_err(|_| BAD_PROFILE)?;
        if b.len() > PROFILE_MAX {
            return Err(SPACE);
        }
        Ok(b)
    }
    fn require(&self, focus: u32) -> Reply<()> {
        if focus == 0 || focus != self.focus {
            return Err(STALE);
        }
        Ok(())
    }
    fn paint(&mut self) -> i32 {
        // A new snapshot supersedes transient pixels and their saved backing.
        self.panel.motion.reset();
        self.paint_snapshot()
    }
    fn paint_snapshot(&mut self) -> i32 {
        if self.focus == 0 {
            return 0;
        }
        if self.panel.page != Page::Settings
            || self.panel.menu.current() != Some(View::Leaf("wheel"))
        {
            self.panel.last_volume_key = None;
        }
        // Reuse the existing 840x480 Pixmap buffer in place to avoid 1.61 MiB
        // alloc/free churn and double-fill on every touch or redraw.
        let mut prev = self.frame.take().map(|f| f.p.pixels);
        let view = self.view();
        let same = !HOST_PIXELS
            && prev.is_some()
            && self.shown == Some(view)
            && !self.panel.motion.page_active;
        if !same {
            self.tiles.forget();
        } else if let Some(px) = prev.as_mut() {
            // Partial repaints can add up to more than another checksum costs.
            if !self.tiles.known() || self.touched.pixels() > 840 * 480 / 4 {
                self.tiles.update(kernel::words(px.data_mut()));
                self.touched = Dirty::default();
            }
        }
        self.preview_visible = self.touch.preview().is_some() || self.panel.pressed_area.is_some();
        self.frame = Date::on_receiver(self.local, || {
            self.panel.preview_into(prev, self.touch.preview())
        });
        if let (true, Some(frame)) = (same, self.frame.as_mut()) {
            self.dirty.add_all(self.touched);
            self.dirty.add_all(self.tiles.update(kernel::words(frame.p.rows())));
        } else {
            self.dirty = Dirty::full();
        }
        self.touched = Dirty::default();
        self.shown = Some(view);
        self.motion_patch.clear();
        self.generation = token();
        FRAME
    }
    fn view(&self) -> Shown {
        let p = &self.panel;
        let live = |f: fn(&crate::bridge::NativeTelemetry) -> bool| p.telemetry.as_ref().is_some_and(f);
        (
            p.page,
            p.menu.current(),
            [
                p.day_colors_open,
                p.fine || p.expanded_eq,
                p.media_browser,
                p.files.is_some(),
                live(|t| t.call_key().is_some()),
                live(|t| t.pair_key().is_some()),
            ],
        )
    }
    /// The frame holds the current track. A finished call can leave its screen
    /// there until the finger lifts.
    fn track_shown(&self) -> bool {
        self.shown == Some(self.view()) && self.panel.track_visible()
    }
    /// Report pixels drawn straight into the current frame.
    fn drew(&mut self, areas: Dirty) -> i32 {
        self.dirty.add_all(areas);
        self.touched.add_all(areas);
        self.generation = token();
        FRAME
    }
    /// The frame holds something other than the last painted page.
    fn forget_pixels(&mut self) {
        self.dirty = Dirty::full();
        self.touched = Dirty::default();
        self.tiles.forget();
        self.shown = None;
    }
    /// Slide the page that was just painted into place.
    fn start_slide(&mut self) {
        let Some(frame) = self.frame.as_mut() else {
            return;
        };
        frame.motion = self.panel.motion;
        self.motion_patch
            .start_slide(&mut frame.p, frame.motion.content_offset());
        if frame.motion.nav_active {
            frame.repaint_nav(&self.panel);
        }
        self.drew(Dirty::full());
    }
    /// Show, change or hide the volume overlay without painting the page under
    /// it again. False if only a full paint can do that.
    #[cfg(any(test, target_os = "none"))]
    fn paint_volume(&mut self) -> bool {
        use crate::ui::{below_hud, HUD};
        // Reports that arrive during a touch wait for the next full paint.
        if HOST_PIXELS
            || self.pressed.is_some()
            || self.panel.motion.is_active()
            || self.shown != Some(self.view())
        {
            return false;
        }
        let Some(mut frame) = self.frame.take() else {
            return false;
        };
        let mut ok = true;
        if self.panel.vol_hud_active {
            frame.volume_hud(&self.panel);
        } else {
            let strip = Date::on_receiver(self.local, || {
                let pixels = Some(frame.p.pixels);
                self.panel
                    .preview_rows(pixels, self.touch.preview(), HUD.1 + HUD.3)
            });
            let Some(strip) = strip else {
                return false;
            };
            // The rows below must still show the same controls.
            ok = strip.hits.iter().filter(|h| below_hud(&h.0)).eq(&frame.hits);
            frame = strip;
        }
        self.frame = Some(frame);
        let mut drawn = Dirty::default();
        drawn.add(if self.panel.vol_hud_active {
            HUD
        } else {
            Area(0, 0, 840, HUD.1 + HUD.3)
        });
        self.drew(drawn);
        ok
    }
    fn cancel(&mut self) {
        self.touch = Contact::surface();
        self.pressed = None;
        self.panel.pressed_area = None;
        self.blocked_sound_edits = 0;
        self.tone_intent = 0;
    }
    pub fn acquire(&mut self) -> Reply<i32> {
        if self.focus != 0 {
            return Err(STATE);
        }
        self.cancel();
        self.panel.motion.reset();
        self.motion_patch.clear();
        self.forget_pixels();
        self.focus = token();
        let mut query = self.new_session();
        if self.panel.factory_home {
            query |= QUERY;
        }
        Ok(self.paint() | LIGHT | query)
    }
    pub fn release(&mut self, focus: u32) -> Reply<i32> {
        self.require(focus)?;
        self.focus = 0;
        self.generation = 0;
        self.preview_visible = false;
        self.panel.motion.reset();
        self.motion_patch.clear();
        self.forget_pixels();
        self.frame = None;
        self.policy = 0;
        self.panel.reported_light = None;
        self.panel.thermal_limit = None;
        self.panel.refresh_millihz = None;
        self.panel.connection = None;
        self.front_baseline = None;
        self.readback_due = false;
        self.panel.cancel_bt_pin();
        self.panel.cancel_dial();
        while matches!(
            self.panel.menu.current(),
            Some(
                View::ForgetPhone(_)
                    | View::AutoEqReview
                    | View::UpdateReview
                    | View::ClockReview { .. }
                    | View::RadioScan { .. }
                    | View::WheelSetup(_)
                    | View::WheelKey { .. }
            )
        ) {
            self.panel.menu_action(Command::Back, 0);
        }
        // A call or pairing prompt can interrupt an active player. Keep its
        // destination but throw away transport handles and stale track data.
        let resume_player = self.panel.page == Page::Player
            && self.panel.now.is_some_and(|v| {
                v.state != 0 && v.source == u32::from(self.panel.settings.mixer.active_source())
            });
        // Pioneer can cover Home as soon as a switch completes, before the new
        // source has reported playback. Return to its player only once the
        // receiver confirms that source, see `follow_front`.
        self.resume_source =
            (self.panel.factory_home && self.panel.page == Page::Player && !resume_player)
                .then(|| self.panel.settings.mixer.active_source());
        self.end_session();
        if self.panel.factory_home
            && !resume_player
            && matches!(self.panel.page, Page::Player | Page::Phone(_))
        {
            self.panel.page = Page::Home;
            self.panel.source_settings = None;
        }
        self.panel.native_stage = 0;
        self.panel.native_slope_known = false;
        self.sound_intent.flags &= !INTENT_SUB_SLOPE;
        self.stage_intent = 0;
        self.panel.native_tone_valid = 0;
        self.panel.native_tone_editable = 0;
        self.panel.master_vol = None;
        self.panel.mute_mode = 0;
        self.panel.vol_hud_active = false;
        self.panel.call_pending = false;
        self.panel.pair_pending = false;
        self.panel.telemetry = None;
        self.panel.smartphone_mode = 0;
        self.panel.autoeq_en = 0;
        self.panel.disc_view = false;
        self.dsp_base_eq = [None; 2];
        self.dsp_base_tone = None;
        self.dsp_active = false;
        self.standalone_virtualizer = false;
        self.native_actions.clear();
        self.cancel();
        Ok(0)
    }
    // Hardware, steering and Pioneer controls can change the source while any
    // Material page is open. Follow confirmed changes without selecting it again.
    fn follow_front(&mut self, snap: &crate::bridge::NativeTelemetry) -> i32 {
        // Only the first report after Material returns may reopen the player.
        let resume = self.resume_source.take();
        if matches!(self.panel.menu.current(), Some(View::RadioScan { .. }))
            && self.panel.radio_review() != self.panel.menu.current()
        {
            self.cancel();
            self.panel.menu_action(Command::Back, 0);
        }
        if !self.panel.can_browse_media() {
            self.close_media_browser();
        }
        // CarPlay reports 3 on boot and 2 during teardown, even with a live tuner.
        if snap.ext_mode != 0
            || snap.carplay_raw > 3
            || snap.aap_connected > 1
            || (snap.carplay_raw == 1 && snap.aap_connected == 1)
        {
            return 0;
        }
        let front = snap.front_source;
        let source = match front {
            1 | 13 => None, // Source OFF, or composite AV without a Material player.
            22 => Some(2),
            2 => Some(3),
            6 | 16 => Some(4), // Disc and USB have distinct sessions.
            14 => Some(5),
            _ => return 0, // Unknown, unsupported or a telephone interrupt.
        };
        let previous = self.front_baseline.replace(front);
        let selected = self.panel.settings.mixer.active_source();
        // Task 31 samples the receiver after touch-up but before dispatching
        // the select request. An intermediate OFF report (or the old input)
        // is only a baseline until the first playback reply, even when that
        // reply says the requested input is unavailable.
        if self.panel.page == Page::Player
            && self.session != 0
            && self.panel.now.is_none()
            && source != Some(selected)
        {
            return 0;
        }
        if source == Some(selected) && !self.panel.source_enabled(selected) {
            if self.session != 0 {
                self.end_session();
                return FRAME;
            }
            return 0;
        }
        // A rejected input-disable request restores the live setting on the
        // next poll. Rebind that input even though its hardware ID didn't change.
        let restore =
            source == Some(selected) && self.session == 0 && (front == 6) == self.panel.disc_view;
        if previous == Some(0) || (previous == Some(front) && !restore) {
            return 0;
        }
        if source.is_some_and(|id| !self.panel.source_enabled(id)) {
            self.front_baseline = previous;
            return 0;
        }
        let Some(id) = source else {
            self.end_session();
            self.panel.disc_view = false;
            if self.panel.page == Page::Player {
                self.panel.page = Page::Home;
            }
            if self.panel.source_settings == Some(Page::Player) {
                self.panel.source_settings = None;
            }
            return FRAME;
        };
        let disc = front == 6;
        if resume == Some(id) && self.panel.page == Page::Home && !self.panel.arranging {
            self.panel.page = Page::Player;
            if self.panel.disc_view == disc && self.session != 0 {
                return FRAME;
            }
            self.panel.disc_view = disc;
            return FRAME | self.new_session();
        }
        if self.panel.settings.mixer.active_source() == id
            && self.panel.disc_view == disc
            && self.session != 0
            && !matches!((previous, front), (Some(6), 16) | (Some(16), 6))
        {
            return 0;
        }
        self.panel.settings.mixer.choose_source(usize::from(id));
        self.panel.disc_view = disc;
        FRAME | self.new_session()
    }

    fn close_media_browser(&mut self) {
        self.panel.media_browser = false;
        self.panel.files = None;
        // A request can wait behind other actions until the same drive is
        // selected again. Its front ID alone would match the new session.
        self.clear_file_requests();
        self.native_actions.retain(|a| a.0 != AVH_ACT_FOLDER_STEP);
    }

    fn end_session(&mut self) {
        if matches!(self.panel.menu.current(), Some(View::RadioScan { .. })) {
            self.cancel();
            self.panel.menu_action(Command::Back, 0);
        }
        self.close_media_browser();
        self.session = 0;
        self.panel.now = None;
        self.panel.bt_album.clear();
        self.panel.cover = None;
        self.command = (0, 0);
    }
    fn new_session(&mut self) -> i32 {
        self.end_session();
        let source = self.panel.settings.mixer.active_source();
        if source >= 2 && self.panel.source_enabled(source) && self.focus != 0 {
            self.session = token();
            QUERY
        } else {
            0
        }
    }
    /// Late status for a previous selection, even the same source, must not
    /// change the meaning of a finger already down on the new controls.
    pub fn playback(&mut self, focus: u32, report: crate::media::Now) -> Reply<i32> {
        self.playback_with_album(focus, report, "")
    }
    fn playback_with_album(
        &mut self,
        focus: u32,
        report: crate::media::Now,
        album: &str,
    ) -> Reply<i32> {
        self.require(focus)?;
        if self.session == 0
            || self.session != report.session
            || report.source != u32::from(self.panel.settings.mixer.active_source())
        {
            return Err(STALE);
        }
        if !report.valid() {
            return Err(INVALID);
        }
        let album = if report.source == 2 && report.state != 0 {
            album
        } else {
            ""
        };
        let same_report = self.panel.now == Some(report);
        let album_changed = self.panel.bt_album != album;
        // A late album alone doesn't acknowledge a pending transport request.
        if !same_report || !album_changed {
            self.command = (0, 0);
        }
        if same_report && !album_changed {
            return Ok(0);
        }
        if album_changed {
            self.panel.bt_album.clear();
            self.panel.bt_album.push_str(album);
        }
        let was_available = self.panel.now.is_some_and(|old| old.state != 0);
        let stable = self.panel.now.is_some_and(|old| old.same_controls(&report));
        let retire_cover = self
            .panel
            .cover
            .as_ref()
            .is_some_and(|c| !c.matches(&report));
        if retire_cover {
            self.panel.cover = None;
        }
        let tuner = self.panel.factory_home
            && self.panel.page == Page::Settings
            && matches!(
                self.panel.menu.current(),
                Some(View::Leaf("stations") | View::RadioScan { .. })
            );
        let wheel = self.panel.factory_home
            && self.panel.page == Page::Settings
            && matches!(
                self.panel.menu.current(),
                Some(View::Leaf("wheel" | "wheel_learn"))
            )
            // This view has no elapsed time or album line.
            && (!stable || self.panel.now.as_ref().is_some_and(|old| old.title != report.title));
        let old = self.panel.now.replace(report);
        // Once a second while a track plays.
        let moved = old.filter(|old| {
            !album_changed
                && !retire_cover
                && !self.preview_visible
                && !self.panel.motion.content_active()
                && self.track_shown()
                && crate::media::Now {
                    position_ms: report.position_ms,
                    ..*old
                } == report
        });
        if let (Some(old), Some(frame)) = (moved, self.frame.as_mut()) {
            let drawn = frame.repaint_progress(&self.panel, &report, old.position_ms);
            return Ok(self.drew(drawn));
        }
        self.panel.settle_pty();
        if report.source == 4 && !self.panel.can_browse_media() {
            self.close_media_browser();
        }
        if self.panel.page == Page::Player || wheel || tuner {
            if !stable {
                self.cancel();
                if matches!(self.panel.menu.current(), Some(View::RadioScan { .. })) {
                    self.panel.menu_action(Command::Back, 0);
                }
            } else if self.panel.motion.cover_veil != 0 {
                return Ok(self.paint_snapshot());
            }
            return Ok(self.paint());
        }
        if retire_cover {
            return Ok(self.paint());
        }
        if self.panel.factory_home
            && self.panel.page == Page::Home
            && !self.panel.arranging
            && was_available != (report.state != 0)
        {
            return Ok(self.paint());
        }
        Ok(0)
    }
    fn cover(&mut self, focus: u32, session: u32, item: u32, pixels: &[u8]) -> Reply<i32> {
        self.require(focus)?;
        let n = self.panel.now.as_ref().ok_or(STALE)?;
        if n.session != session
            || self.session != session
            || n.item != item
            || n.state == 0
            || !matches!(n.source, 2 | 4)
        {
            return Err(STALE);
        }
        if !pixels.is_empty() && pixels.len() != crate::artwork::BYTES {
            return Err(INVALID);
        }
        // Drop the old thumbnail before copying a replacement in the compact arena.
        let had_art = self.panel.cover.take().is_some();
        if !pixels.is_empty() {
            self.panel.cover = crate::artwork::Cover::from_blocks(n, pixels);
        }
        // New colors change nearly every pixel, so don't look for the rest.
        self.forget_pixels();
        Ok(self.paint_cover(had_art))
    }
    fn paint_cover(&mut self, repaint: bool) -> i32 {
        let player = self.panel.page == Page::Player;
        let has_art = self.panel.current_cover().is_some();
        if self.anim_enabled
            && player
            && has_art
            && !self.panel.sunlight
            && !self.panel.settings.contrast
            && !self.panel.vol_hud_active
            && !self.preview_visible
        {
            self.panel.motion.reset();
            self.panel.motion.focus_cover();
            return self.paint_snapshot();
        }
        if player || repaint || has_art {
            self.paint()
        } else {
            0
        }
    }
    fn environment(&mut self) {
        self.panel.sync_illumination();
        if !self.panel.time_unset {
            self.panel.settings.schedule((self.local % 1440) as i16);
        }
        self.panel.sunlight &= self.panel.can_use_sunlight();
    }
    pub fn display(&mut self, focus: u32, light: u32, millihz: u32) -> Reply<i32> {
        self.display_report(focus, light, millihz, 0)
    }
    fn display_report(&mut self, focus: u32, light: u32, millihz: u32, limit: u32) -> Reply<i32> {
        self.require(focus)?;
        let actual = match light {
            0..=100 => Some(light as u8),
            u32::MAX => None,
            _ => return Err(INVALID),
        };
        let hz = match millihz {
            0 => None,
            1..=1000000 => Some(millihz),
            _ => return Err(INVALID),
        };
        let limit = actual.filter(|&duty| {
            self.panel.factory_home && (1..100).contains(&duty) && u32::from(duty) == limit
        });
        let repaint = match self.panel.page {
            Page::Light => actual != self.panel.reported_light || limit != self.panel.thermal_limit,
            Page::Settings if self.panel.menu.current() == Some(View::Leaf("screen")) => {
                hz != self.panel.refresh_millihz
            }
            _ => false,
        };
        self.panel.reported_light = actual;
        self.panel.thermal_limit = limit;
        self.panel.refresh_millihz = hz;
        Ok(if repaint { self.paint() } else { 0 })
    }
    fn changes(&mut self, old: &Settings) -> i32 {
        let new = &self.panel.settings;
        if new == old {
            return 0;
        }
        self.revision = token();
        let mut effects = PROFILE;
        if new.request() != old.request() || new.mixer.night() != old.mixer.night() {
            effects |= LIGHT;
        }
        if audio::changed(new, old)
            || (self.panel.factory_home && new.mixer.slot() != old.mixer.slot())
        {
            self.sound_revision = token();
            effects |= SOUND;
        }
        effects
    }
    fn record_sound_intent(&mut self, fresh: bool, intent: SoundIntent) {
        if fresh {
            self.sound_intent = intent;
        } else {
            self.sound_intent.eq_mask |= intent.eq_mask;
            self.sound_intent.flags |= intent.flags;
            if (self.sound_intent.flags & INTENT_EQ_BULK) != 0 {
                self.sound_intent.eq_mask = 0x1fff;
            }
        }
    }
    fn record_stage_intent(&mut self, fresh: bool, intent: u8) {
        if fresh {
            self.stage_intent = intent;
        } else {
            self.stage_intent |= intent;
        }
    }
    fn sync_global_sub_slots(&mut self, before: &Settings) {
        let cur = self.panel.settings.mixer.tuning();
        let prev = before.mixer.tuning();
        if cur.sub_enabled == prev.sub_enabled
            && cur.cutoff == prev.cutoff
            && cur.sub_db == prev.sub_db
            && cur.reversed == prev.reversed
        {
            return;
        }
        let slot = self.panel.settings.mixer.slot();
        let other = slot ^ 1;
        self.panel.settings.mixer.select_slot(other);
        let mut t = self.panel.settings.mixer.tuning();
        t.sub_enabled = cur.sub_enabled;
        t.cutoff = cur.cutoff;
        t.sub_db = cur.sub_db;
        t.reversed = cur.reversed;
        self.panel.settings.mixer.apply(t);
        self.panel.settings.mixer.clear_undo();
        self.panel.settings.mixer.select_slot(slot);
    }
    pub fn clock(&mut self, local: u32, lights: Option<bool>) -> Reply<i32> {
        if Date::from_minutes(local).is_none() {
            return Err(INVALID);
        }
        let minute_change = self.local != local;
        if !minute_change && lights == self.panel.headlights {
            return Ok(0);
        }
        let was_unset = self.panel.time_unset;
        let was_clock_visible = self.panel.clock_visible();
        let was_sun = self.panel.sunlight;
        let could_use_sun = self.panel.can_use_sunlight();
        self.local = local;
        self.panel.time_unset = local == 0;
        self.panel.headlights = lights;
        let was = self.panel.settings.clone();
        self.environment();
        let mut flags = self.changes(&was);
        if was_sun != self.panel.sunlight {
            flags |= LIGHT;
        }
        let unset_changed = was_unset != self.panel.time_unset;
        let time_menu = self.panel.page == Page::Settings
            && matches!(
                self.panel.menu.current(),
                Some(
                    View::Leaf("brightness" | "date_time" | "set_clock" | "theme" | "wallpaper")
                        | View::ClockReview { .. }
                        | View::Choices("trigger" | "clock" | "date_order" | "clock_style")
                )
            );
        if flags != 0
            || minute_change
                && (was_clock_visible
                    || self.panel.clock_visible()
                    || matches!(self.panel.menu.current(), Some(View::ClockReview { .. })))
            || unset_changed && (was_clock_visible || self.panel.clock_visible() || time_menu)
            || self.panel.page == Page::Light && could_use_sun != self.panel.can_use_sunlight()
        {
            flags |= self.paint();
        }
        Ok(flags)
    }
    pub fn phone(&mut self, status: Option<Status>) -> i32 {
        self.policy = 0;
        if self.panel.connection == status {
            return 0;
        }
        self.panel.connection = status;
        if matches!(self.panel.page, Page::Phone(_)) {
            self.cancel();
            return self.paint();
        }
        if self.panel.factory_home
            && (self.panel.page == Page::Home
                || (self.panel.page == Page::Settings
                    && matches!(
                        self.panel.menu.current(),
                        Some(View::Leaf("projection" | "device"))
                    )))
        {
            return self.paint();
        }
        0
    }
    pub fn wallpaper(&mut self, rgb: &[u8]) -> Reply<i32> {
        if self.panel.factory_home && !rgb.is_empty() {
            return Err(SPACE);
        }
        if !rgb.is_empty() && rgb.len() != IMAGE_BYTES {
            return Err(INVALID);
        }
        self.panel.wallpaper = None;
        if !rgb.is_empty() {
            self.panel.wallpaper = Some(Arc::from(rgb));
        }
        Ok(self.paint())
    }
    fn back(&self) -> Act {
        match self.panel.page {
            Page::Light if self.panel.day_colors_open => Act::DayColors(false),
            Page::Player if self.panel.files.is_some() => Act::FileBack,
            Page::Player if self.panel.media_browser => Act::BrowseMedia(false),
            Page::Settings if self.panel.menu.current().is_some() => Act::Menu(Command::Back),
            Page::Eq if self.panel.expanded_eq => Act::ExpandEq(false),
            Page::Eq if self.panel.fine => Act::Detail(false),
            Page::Eq | Page::Light | Page::Sub | Page::Phone(_)
                if self.panel.menu.current().is_some() =>
            {
                Act::Return
            }
            _ => Act::Show(Page::Home),
        }
    }
    fn apply(&mut self, act: Act, x: i32, y: i32) -> i32 {
        self.apply_at(act, x, y, None)
    }
    fn apply_at(&mut self, act: Act, x: i32, y: i32, at: Option<u32>) -> i32 {
        if self.panel.factory_home {
            let call = self.panel.telemetry.as_ref().and_then(|t| t.call_key());
            if let Some((token, phase, _)) = call {
                // No navigation or underlying control can act through the call screen.
                let op = match act {
                    Act::BtAnswer(id) if id == token && phase == 2 => {
                        crate::bridge::AVH_ACT_BT_ANSWER
                    }
                    Act::BtHangUp(id) if id == token => crate::bridge::AVH_ACT_BT_HANGUP,
                    _ => return 0,
                };
                if self.focus == 0 || self.panel.call_pending {
                    return 0;
                }
                self.panel.call_pending = true;
                self.queue_native_action(op, i32::from(phase), token as i32);
                return self.paint();
            }
        }
        if self.panel.factory_home {
            let pair = self.panel.telemetry.as_ref().and_then(|t| t.pair_key());
            if let Some((ticket, phase)) = pair {
                let accept = match act {
                    Act::BtPair(id, accept)
                        if id == ticket && phase == crate::bridge::PairPhase::Confirm =>
                    {
                        accept
                    }
                    _ => return 0,
                };
                if self.focus == 0 || self.panel.pair_pending {
                    return 0;
                }
                self.panel.pair_pending = true;
                self.queue_native_action(
                    crate::bridge::AVH_ACT_BT_PAIR,
                    if accept { 1 } else { 2 },
                    ticket as i32,
                );
                return self.paint();
            }
        }
        if matches!(act, Act::BtAnswer(_) | Act::BtHangUp(_) | Act::BtPair(_, _)) {
            return 0;
        }
        let entering = at.filter(|_| {
            self.panel.factory_home
                && self.anim_enabled
                && self.panel.page == Page::Settings
                && !self.panel.menu.calibrating()
        });
        let depth = self.panel.menu.depth();
        let previous_view = self.panel.menu.current();
        // Neither a stale review nor a direct media key authorizes writing
        // the preset bank. A scan and a stop each need their own release.
        use crate::media::Transport::{BestStations, CancelBestStations, Store};
        match act {
            Act::Menu(Command::Open(view @ View::RadioScan { .. })) => {
                if self.panel.page != Page::Settings
                    || previous_view != Some(View::Leaf("stations"))
                    || self.panel.radio_review() != Some(view)
                {
                    return 0;
                }
                self.command = (0, 0);
            }
            Act::Media(control @ (BestStations | CancelBestStations)) => {
                self.command = (0, 0);
                let Some(View::RadioScan { session, stop, .. }) = previous_view else {
                    return 0;
                };
                self.panel.menu_action(Command::Back, 0);
                if at.is_some()
                    && self.panel.page == Page::Settings
                    && self.session == session
                    && stop == (control == CancelBestStations)
                    && self.panel.radio_review() == previous_view
                {
                    if let Some(req) = self.panel.now.and_then(|n| n.command(control, 0)) {
                        self.command = req;
                        return self.paint() | TRANSPORT;
                    }
                }
                return self.paint();
            }
            Act::Media(_)
                if self.panel.radio_pty_active()
                    && self.panel.now.is_some_and(|n| n.source == 3) =>
            {
                self.command = (0, 0);
                return 0;
            }
            Act::Media(Store(_))
                if at.is_none()
                    || self.panel.page != Page::Player
                    || (self.panel.factory_home && self.panel.live_radio().is_none()) =>
            {
                return self.paint();
            }
            _ => (),
        }
        self.tone_intent = 0;
        let tone = tone_edit(act).filter(|_| self.panel.factory_home);
        let stage = stage_intent_for_action(act);
        let tone_blocked = tone.is_some_and(|(_, bit)| {
            let enabled = self.panel.native_tone_valid & self.panel.native_tone_editable;
            self.focus == 0 || enabled & bit == 0 || self.blocked_sound_edits & bit != 0
        });
        // Reject before apply_position: Center also resets seat and ambience,
        // and a pending stock request can defer readback past the next press.
        if tone_blocked || (self.blocked_sound_edits & BLOCK_STAGE != 0 && stage != 0) {
            return if self.preview_visible {
                self.paint()
            } else {
                0
            };
        }
        if self.panel.factory_home {
            if matches!(
                act,
                Act::DialDigit(_)
                    | Act::DialErase
                    | Act::DialClear
                    | Act::DialReview
                    | Act::DialEdit
                    | Act::DialSend
            ) {
                self.panel.edit_dial(act);
                return self.paint();
            }
            if self.panel.menu.current() == Some(View::Dial) {
                self.panel.cancel_dial();
                if act == Act::Menu(Command::Back) {
                    return self.paint();
                }
            }
            if matches!(
                act,
                Act::BtPinDigit(_) | Act::BtPinErase | Act::BtPinNext | Act::BtPinSet
            ) {
                self.panel.edit_bt_pin(act);
                return self.paint();
            }
            if self.panel.menu.current() == Some(View::BluetoothPin) {
                self.panel.cancel_bt_pin();
                if act == Act::Menu(Command::Back) {
                    return self.paint();
                }
            }
        }
        if act == Act::Pioneer && self.panel.factory_home {
            return FACTORY;
        }
        if self.panel.factory_home {
            match act {
                Act::MasterVol(-1) => {
                    self.queue_native_action(AVH_ACT_VOL_DOWN, 0, 0);
                    return self.paint();
                }
                Act::MasterVol(1) => {
                    self.queue_native_action(AVH_ACT_VOL_UP, 0, 0);
                    return self.paint();
                }
                Act::MasterMute(expected) => {
                    if expected == self.panel.mute_mode && (1..=3).contains(&expected) {
                        self.queue_native_action(AVH_ACT_MUTE_TOGGLE, i32::from(expected), 0);
                    }
                    return self.paint();
                }
                Act::GuidanceStep(_, _) | Act::GuidanceMute(_, _) => {
                    use crate::bridge::{AVH_ACT_GUIDANCE_MUTE, AVH_ACT_GUIDANCE_STEP};
                    if self.focus != 0
                        && !self
                            .native_actions
                            .iter()
                            .any(|a| matches!(a.0, AVH_ACT_GUIDANCE_STEP | AVH_ACT_GUIDANCE_MUTE))
                    {
                        if let Some((op, arg, ticket)) = self.panel.guidance_request(act) {
                            self.queue_native_action(op, arg, ticket);
                        }
                    }
                    return 0;
                }
                Act::PhoneVolume(step @ (-1 | 1), ticket) => {
                    if self.focus != 0
                        && self.panel.page == Page::Player
                        && self.panel.settings.mixer.active_source() == 2
                        && self
                            .panel
                            .telemetry
                            .as_ref()
                            .and_then(|t| t.phone_level())
                            .is_some_and(|(key, level)| {
                                key == ticket && if step > 0 { level < 127 } else { level > 0 }
                            })
                    {
                        let op = crate::bridge::AVH_ACT_PHONE_VOLUME;
                        if !self.native_actions.iter().any(|a| a.0 == op) {
                            self.queue_native_action(op, i32::from(step), ticket as i32);
                        }
                    }
                    return 0;
                }
                Act::OpenPioneerSource => {
                    let src = i32::from(self.panel.settings.mixer.active_source());
                    self.queue_native_action(AVH_ACT_OPEN_PIONEER_SRC, src, 0);
                    return self.paint();
                }
                Act::Menu(
                    cmd @ (Command::Tap(
                        "region" | "alternate" | "pi" | "alarm" | "traffic" | "news",
                    )
                    | Command::Choose("fm_step" | "am_step" | "local_fm" | "local_am", _)),
                ) => {
                    if self.focus == 0 {
                        return 0;
                    }
                    let Some((op, target, stamp)) = self.panel.tuner_request(cmd) else {
                        return 0;
                    };
                    if target != (stamp & 255) && !self.native_actions.iter().any(|a| a.0 == op) {
                        self.queue_native_action(op, target, stamp);
                    }
                    if matches!(cmd, Command::Choose(_, _)) {
                        self.panel.menu_action(Command::Back, 0);
                    }
                    return self.paint();
                }
                Act::Menu(Command::Confirm(command @ ("wheel_assign" | "wheel_setup"))) => {
                    if self.focus == 0
                        || !at.is_some_and(|ms| {
                            (2_000..=15_000).contains(&ms.wrapping_sub(self.press_started_ms))
                        })
                    {
                        return self.paint();
                    }
                    let (op, request) = if command == "wheel_setup" {
                        (crate::bridge::AVH_ACT_WHEEL_SETUP, self.panel.wheel_setup_request())
                    } else {
                        (crate::bridge::AVH_ACT_WHEEL_ASSIGN, self.panel.wheel_request())
                    };
                    if let Some((target, stamp)) = request {
                        if !self.native_actions.iter().any(|a| a.0 == op) {
                            self.queue_native_action(op, target, stamp);
                        }
                    }
                    return self.paint();
                }
                Act::Menu(
                    cmd @ Command::Tap(
                        "pty_open" | "pty_up" | "pty_down" | "pty_search" | "pty_cancel"
                        | "pty_close" | "pty_done",
                    ),
                ) => {
                    if self.focus == 0 {
                        return 0;
                    }
                    // A stopped search has no outcome to report.
                    if !matches!(cmd, Command::Tap("pty_up" | "pty_down" | "pty_search")) {
                        self.panel.pty_search = None;
                    }
                    if let Some((op, target, stamp)) = self.panel.radio_pty_request(cmd) {
                        if !self.native_actions.iter().any(|a| a.0 == op) {
                            self.queue_native_action(op, target, stamp);
                        }
                    }
                    return self.paint();
                }
                Act::Menu(
                    cmd @ (Command::Choose("key_mode" | "key_memo" | "mix_flash" | "mix_effect", _)
                    | Command::Tap("key_tone" | "key_level")
                    | Command::Delta("key_tone" | "key_level", _)),
                ) => {
                    if self.focus == 0
                        || (matches!(cmd, Command::Choose("key_memo", _)) && at.is_none())
                    {
                        return 0;
                    }
                    let Some((op, target, expected)) = self.panel.mix_request(cmd, x) else {
                        return 0;
                    };
                    if (op == crate::bridge::AVH_ACT_MIX_EFFECT || target != expected)
                        && !self.native_actions.iter().any(|a| a.0 == op)
                    {
                        self.queue_native_action(op, target, expected);
                    }
                    return self.paint();
                }
                Act::Menu(
                    cmd @ (Command::Tap("angle" | "auto_dvd")
                    | Command::Choose(
                        "aspect" | "subtitles" | "dub" | "dvd_menu" | "interval" | "zoom",
                        _,
                    )
                    | Command::AcceptCode("code_0" | "code_1" | "code_2")),
                ) => {
                    if self.focus == 0 {
                        return 0;
                    }
                    if let Some((op, target, stamp)) = self.panel.video_request(cmd) {
                        if !self.native_actions.iter().any(|a| a.0 == op) {
                            self.queue_native_action(op, target, stamp);
                        }
                    } else if self.panel.menu.current() == previous_view {
                        return 0;
                    }
                    return self.paint();
                }
                Act::Menu(
                    cmd @ (Command::Tap(
                        "av_input" | "beep" | "ring" | "auto_mix" | "demo" | "aa_launch"
                        | "mix_display" | "cut_in",
                    )
                    | Command::Choose(
                        "app_radio" | "signal_av" | "signal_aux" | "side" | "mute"
                        | "keyboard_lang_id" | "duration" | "effect",
                        _,
                    )),
                ) => {
                    if self.focus == 0 {
                        return 0;
                    }
                    let Some((op, target, expected)) = self.panel.input_request(cmd) else {
                        return 0;
                    };
                    if target != expected && !self.native_actions.iter().any(|a| a.0 == op) {
                        self.queue_native_action(op, target, expected);
                    }
                    if matches!(cmd, Command::Choose(_, _)) {
                        self.panel.menu_action(Command::Back, 0);
                    }
                    return self.paint();
                }
                Act::Menu(Command::Choose(id @ ("polarity" | "signal_camera"), index)) => {
                    use crate::bridge::{AVH_ACT_CAM_POLARITY, AVH_ACT_CAM_SIGNAL, CAMERA_FORMATS};
                    if self.focus == 0
                        || self.panel.page != Page::Settings
                        || previous_view != Some(View::Choices(id))
                    {
                        return 0;
                    }
                    let Ok(current) = self.panel.camera_choice(id) else {
                        return 0;
                    };
                    if current != index {
                        if id == "polarity" && matches!(index, 0 | 1) {
                            self.queue_native_action(AVH_ACT_CAM_POLARITY, i32::from(index), 0);
                        } else if id == "signal_camera" {
                            let Some(&target) = CAMERA_FORMATS.get(index as usize) else {
                                return 0;
                            };
                            let expected = CAMERA_FORMATS[current as usize];
                            self.queue_native_action(
                                AVH_ACT_CAM_SIGNAL,
                                target.into(),
                                expected.into(),
                            );
                        } else {
                            return 0;
                        }
                    }
                    self.panel.menu_action(Command::Back, 0);
                    return self.paint();
                }
                Act::OpenCamera | Act::Menu(Command::Tap("camera_input" | "guides")) => {
                    if self.focus == 0
                        || self.panel.page != Page::Settings
                        || !matches!(previous_view, Some(View::Leaf("camera_view" | "rear")))
                    {
                        return 0;
                    }
                    if let Act::Menu(Command::Tap(id)) = act {
                        if let Ok(on) = self.panel.camera_toggle(id) {
                            let op = if id == "guides" {
                                AVH_ACT_CAM_GUIDES
                            } else {
                                AVH_ACT_CAM_EN
                            };
                            self.queue_native_action(op, i32::from(!on), 0);
                        }
                    } else if self.panel.camera_can_open() {
                        self.queue_native_action(AVH_ACT_OPEN_CAMERA, 0, 0);
                    }
                    return self.paint();
                }
                Act::DisplayOff => {
                    self.queue_native_action(AVH_ACT_DISPLAY_OFF, 0, 0);
                    return self.paint();
                }
                Act::BtSelectDevice(_)
                | Act::BtConnect(_)
                | Act::BtDisconnect(_)
                | Act::BtDelete(_)
                | Act::BtClearMem
                | Act::Menu(Command::Tap("auto_connect" | "visible" | "answer")) => {
                    if let Some((op, arg)) = self.panel.native_bt_request(act) {
                        let generation = if matches!(act, Act::Menu(_)) {
                            0
                        } else {
                            self.panel.telemetry.as_ref().map_or(0, |t| {
                                let base = u32::from(t.bt_generation);
                                let hfp_only = matches!(act, Act::BtConnect(slot)
                                    if t.bt_connected != 0
                                        && t.bt_active_slot == slot
                                        && !(t.bt_hfp_state != 0 && t.bt_hfp_slot == slot));
                                (if hfp_only { base | 0x8000_0000 } else { base }) as i32
                            })
                        };
                        self.queue_native_action(op, arg, generation);
                    }
                    return self.paint();
                }
                Act::SmartphoneMode(mode) if (2..=4).contains(&mode) => {
                    self.panel.smartphone_mode = mode;
                    self.queue_native_action(AVH_ACT_SMARTPHONE_MODE, i32::from(mode), 0);
                    return self.paint();
                }
                Act::MediaList
                | Act::FileBack
                | Act::FilePage(_, _)
                | Act::FilePlay(_, _)
                | Act::FileUp(_) => {
                    return self.file_action(act);
                }
                Act::FolderStep(dir @ (-1 | 1)) => {
                    if self.panel.can_browse_media()
                        && self
                            .panel
                            .now
                            .as_ref()
                            .is_some_and(|n| n.session == self.session)
                    {
                        let expected = if self.panel.disc_view { 6 } else { 16 };
                        if self.panel.files.is_none() && self.panel.media_has_folders() {
                            self.queue_native_action(AVH_ACT_FOLDER_STEP, i32::from(dir), expected);
                        }
                    }
                    return self.paint();
                }
                Act::DiscOpen => {
                    let Some(tel) = self.panel.telemetry else {
                        return 0;
                    };
                    if tel.disc_avail == 0 && tel.front_source != 6 {
                        return 0;
                    }
                    if tel.disc_avail != 0 && tel.front_source != 6 {
                        self.queue_native_action(AVH_ACT_DISC_OPEN, 0, 0);
                    }
                    self.panel.settings.mixer.choose_source(4);
                    let query = if tel.front_source == 6 {
                        self.new_session()
                    } else {
                        // Don't give the disc page control over the old USB track.
                        self.end_session();
                        0
                    };
                    self.panel.disc_view = true;
                    self.panel.page = Page::Player;
                    self.panel.source_settings = None;
                    self.panel.menu = Default::default();
                    return self.paint() | query;
                }
                Act::AvOpen => {
                    if self.panel.telemetry.is_some_and(|t| t.av_ready() && t.front_source != 13) {
                        self.queue_native_action(AVH_ACT_AV_OPEN, 0, 0);
                    }
                    return self.paint();
                }
                Act::AvVideo => {
                    if self.panel.telemetry.is_some_and(|t| t.front_source == 13) {
                        self.queue_native_action(AVH_ACT_AV_OPEN, 1, 0);
                    }
                    return self.paint();
                }
                Act::SourceOff(front) => {
                    if !(2..=34).contains(&front)
                        || front == 7
                        || !self
                            .panel
                            .telemetry
                            .as_ref()
                            .is_some_and(|t| t.front_source == front)
                    {
                        return 0;
                    }
                    let context = if matches!(self.panel.page, Page::Home | Page::Player) {
                        0
                    } else {
                        match previous_view {
                            Some(View::Leaf("update"))
                                if self.panel.update_source() == Ok(front) =>
                            {
                                crate::bridge::AVH_ACT_SYSTEM_INFO as i32
                            }
                            Some(View::Leaf("speaker_output" | "measure")) => 0,
                            Some(View::Leaf("general"))
                                if self.panel.demo_source_off() == Some(front) =>
                            {
                                0
                            }
                            Some(View::Leaf("radio" | "rds"))
                                if self.panel.tuner_source_off() == Some(front) =>
                            {
                                crate::bridge::AVH_ACT_RADIO_FM_STEP as i32
                            }
                            _ => return 0,
                        }
                    };
                    self.queue_native_action(AVH_ACT_SOURCE_OFF, front.into(), context);
                    return self.paint();
                }
                Act::Menu(cmd @ Command::Tap("time_align"))
                | Act::Menu(
                    cmd @ Command::Delta("dist0" | "dist1" | "dist2" | "dist3" | "dist4", _),
                ) => {
                    if self.blocked_sound_edits & BLOCK_STAGE != 0 {
                        return self.paint();
                    }
                    if let Some((op, arg, expected)) = self.panel.ta_request(cmd) {
                        self.queue_native_action(op, arg, expected);
                        // Keep the last reported value visible without predicting success.
                        if let Some(t) = &mut self.panel.telemetry {
                            t.ta_mask &= !0x80;
                        }
                    }
                    return self.paint();
                }
                Act::AutoEqToggle | Act::Menu(Command::Tap("automatic")) => {
                    if !self.panel.autoeq_toggle_allowed() {
                        return 0;
                    }
                    let next_on = !self.panel.autoeq_is_on();
                    self.queue_native_action(AVH_ACT_AUTOEQ, i32::from(next_on), 0);
                    return self.paint();
                }
                Act::Menu(Command::Tap("run_measure")) => {
                    if self.panel.page != Page::Settings
                        || previous_view != Some(View::Leaf("measure"))
                        || self.panel.autoeq_setup_blocked().is_some()
                    {
                        return 0;
                    }
                    self.panel.menu_action(Command::Open(View::AutoEqReview), 0);
                    return self.paint();
                }
                Act::AutoEqMeasure => {
                    if self.panel.page != Page::Settings
                        || previous_view != Some(View::AutoEqReview)
                        || self.panel.autoeq_setup_blocked().is_some()
                    {
                        return 0;
                    }
                    // Consume the review once, even if Task 31 rejects a stale request.
                    self.panel.menu_action(Command::Back, 0);
                    self.queue_native_action(AVH_ACT_AUTOEQ_MEASURE, 0, 0);
                    return self.paint();
                }
                Act::Menu(Command::Tap("autoeq_load")) => {
                    if !self.panel.autoeq_load_allowed() {
                        return 0;
                    }
                    self.queue_native_action(AVH_ACT_LOAD_SOUND, 1, 0);
                    return self.paint();
                }
                Act::Menu(Command::Open(View::ClockReview { .. })) => return 0,
                Act::Menu(Command::Tap("apply_clock") | Command::Confirm("apply_clock")) => {
                    if at.is_none() || self.panel.page != Page::Settings || self.focus == 0 {
                        return 0;
                    }
                    let edit = Date::on_receiver(self.local, || self.panel.review_clock())
                        .and_then(Result::ok);
                    match (act, previous_view, edit) {
                        (
                            Act::Menu(Command::Tap(_)),
                            Some(View::Leaf("set_clock")),
                            Some((expected, target)),
                        ) => {
                            self.panel.menu_action(
                                Command::Open(View::ClockReview { expected, target }),
                                0,
                            );
                        }
                        (
                            Act::Menu(Command::Confirm(_)),
                            Some(View::ClockReview { expected, target }),
                            Some(pair),
                        ) if pair == (expected, target) => {
                            self.panel.menu_action(Command::Back, 0);
                            // Clear the offset before readback so a successful edit can't be
                            // applied twice. Show the actual receiver time even on rejection.
                            let old = self.panel.settings.clone();
                            self.panel.settings.sync_clock();
                            self.environment();
                            self.queue_native_action(
                                crate::bridge::AVH_ACT_SET_CLOCK,
                                target as i32,
                                expected as i32,
                            );
                            return self.changes(&old) | self.paint();
                        }
                        _ => return 0,
                    }
                    return self.paint();
                }
                Act::Menu(Command::Tap("updater")) => {
                    if self.panel.page != Page::Settings
                        || previous_view != Some(View::Leaf("update"))
                        || self.panel.update_blocked().is_some()
                    {
                        return 0;
                    }
                    self.panel.menu_action(Command::Open(View::UpdateReview), 0);
                    return self.paint();
                }
                Act::Menu(Command::Confirm("updater")) => {
                    if self.panel.page != Page::Settings
                        || previous_view != Some(View::UpdateReview)
                    {
                        return 0;
                    }
                    self.panel.menu_action(Command::Back, 0);
                    if self.panel.update_blocked().is_none() {
                        self.queue_native_action(crate::bridge::AVH_ACT_SYSTEM_INFO, 0, 0);
                    }
                    return self.paint();
                }
                Act::Menu(Command::Tap("export_logs")) => {
                    self.panel.export_requested = true;
                    self.queue_native_action(AVH_ACT_EXPORT_LOGS, 0, 0);
                    return self.paint();
                }
                Act::Menu(Command::Tap("bt_pin")) if self.panel.bt_pin_ready() => {
                    self.panel.menu_action(Command::Open(View::BluetoothPin), 0);
                    return self.paint();
                }
                Act::Menu(Command::Tap("bt_scan" | "bt_pin" | "ssp")) => {
                    self.panel.menu_action(Command::Open(View::PairPhone), 0);
                    return self.paint();
                }
                Act::Menu(Command::Tap("bt_connect" | "bt_remove")) => {
                    self.panel
                        .menu_action(Command::Open(View::Leaf("paired")), 0);
                    return self.paint();
                }
                _ => (),
            }
        }
        let was_sun = self.panel.sunlight;
        // A live playback reply can be newer than the cached source report.
        // Keep its session (and album theme) when opening another page.
        let leaving_unconfirmed_player = self.panel.factory_home
            && matches!(self.panel.page, Page::Player | Page::Phone(_))
            && self.panel.now.as_ref().is_none_or(|n| n.state == 0)
            && matches!(act, Act::Show(_));
        let before = self.panel.settings.clone();
        let select = match act {
            Act::Source(_) => !self.panel.arranging,
            Act::Menu(Command::Tap("carplay" | "android")) => true,
            _ => false,
        };
        self.command = (0, 0);
        let mut flags = 0;
        if let (Act::Media(control), Some(report)) = (act, &self.panel.now) {
            let arg_x = if control == crate::media::Transport::Seek {
                crate::ui::map_seek_x(x)
            } else {
                x
            };
            if let Some(req) = report.command(control, arg_x) {
                self.command = req;
                flags |= TRANSPORT;
            }
        }
        let change =
            Date::on_receiver(self.local, || self.panel.apply_position(act, x, y)).flatten();
        let mut intent = SoundIntent::for_action(act);
        if matches!(act, Act::Menu(cmd) if self.panel.preserve_native_slope(cmd)) {
            intent.flags &= !INTENT_SUB_SLOPE;
        }
        // Stereo presets and soundstage map to Pioneer 13-band GEQ and tone registers.
        let mut dsp_tone_bits = 0u8;
        let mut dsp_applied_eq = false;
        if self.panel.factory_home {
            let slot_idx = self.panel.settings.mixer.slot();
            if matches!(
                act,
                Act::Flat
                    | Act::Reset
                    | Act::Preset(_)
                    | Act::Band(_)
                    | Act::TuneBand(_)
                    | Act::Slide(crate::ui::Knob::Equalize(_, _) | crate::ui::Knob::Band)
                    | Act::Menu(Command::Choose("recipe", _))
            ) {
                self.dsp_base_eq[slot_idx] = None;
            }
            if matches!(
                act,
                Act::Menu(Command::Confirm("load_audio" | "reset_audio" | "reset_all"))
            ) {
                self.dsp_base_eq = [None; 2];
                self.dsp_base_tone = None;
                self.dsp_active = false;
                self.standalone_virtualizer = false;
                self.queue_dap_sync();
            }
            if let (Some(base), Some((id, _))) = (&mut self.dsp_base_tone, tone) {
                if let Some(i) = DSP_TONES.iter().position(|&(key, _)| key == id) {
                    base[i] = self.panel.settings.value(id);
                }
            }

            let bass_changed =
                self.panel.settings.value("dolby_bass") != before.value("dolby_bass");
            let dolby_changed = [
                "dolby_enable",
                "dolby_profile",
                "dolby_ieq",
                "dolby_dialogue",
                "dolby_leveler",
                "dolby_virtualizer",
            ]
            .iter()
            .any(|id| self.panel.settings.value(id) != before.value(id));
            let virt_changed =
                self.panel.settings.value("dolby_virtualizer") != before.value("dolby_virtualizer");
            let is_restore_space = matches!(act, Act::Menu(Command::Tap("restore_space")));
            let spatial_changed = is_restore_space
                || virt_changed
                || self.panel.settings.value("space") != before.value("space")
                || self.panel.settings.value("stereo_width") != before.value("stereo_width");

            if dolby_changed || spatial_changed {
                let cfg = audio::dolby_config(&self.panel.settings);
                let virt = self.panel.settings.value("dolby_virtualizer");
                let space = self.panel.settings.value("space");
                let width = self.panel.settings.value("stereo_width");
                if is_restore_space || virt == 0 {
                    self.standalone_virtualizer = false;
                } else if virt_changed && !cfg.is_active() {
                    self.standalone_virtualizer = true;
                }
                let eff_virt = if cfg.is_active() || self.standalone_virtualizer {
                    virt
                } else {
                    0
                };
                let new_contour =
                    spatial_stage_contour(if cfg.is_active() { 0 } else { eff_virt }, space, width);
                let spatial_ret = spatial_retriever(eff_virt, space, width);
                let now_active = cfg.is_active() || new_contour != [0; 13] || spatial_ret != 0;
                let permitted = self.panel.native_tone_valid & self.panel.native_tone_editable;

                if now_active {
                    let base_eq =
                        *self.dsp_base_eq[slot_idx].get_or_insert_with(|| before.mixer.curve());
                    let base_tone = *self
                        .dsp_base_tone
                        .get_or_insert_with(|| DSP_TONES.map(|(id, _)| before.value(id)));
                    let cur_curve = self.panel.settings.mixer.curve();
                    let (next_gains, next_tone) = if cfg.is_active() {
                        let target = avh_controls::compose_hardware_dsp(cfg, base_eq);
                        let gains: [i8; 13] = core::array::from_fn(|i| {
                            (i16::from(target.bands[i]) + i16::from(new_contour[i])).clamp(-12, 12)
                                as i8
                        });
                        let tone_vals = [
                            if cfg.volume_leveler {
                                i16::from(target.leveler)
                            } else {
                                base_tone[0]
                            },
                            i16::from(target.retriever.max(spatial_ret)).max(base_tone[1]),
                        ];
                        (gains, tone_vals)
                    } else {
                        let gains: [i8; 13] = core::array::from_fn(|i| {
                            (i16::from(base_eq[i]) + i16::from(new_contour[i])).clamp(-12, 12) as i8
                        });
                        let tone_vals = [base_tone[0], i16::from(spatial_ret).max(base_tone[1])];
                        (gains, tone_vals)
                    };
                    if next_gains != cur_curve {
                        let mut t = self.panel.settings.mixer.tuning();
                        t.gains = next_gains;
                        self.panel.settings.mixer.apply(t);
                        intent.eq_mask = 0x1fff;
                        intent.flags |= INTENT_EQ_BULK;
                        dsp_applied_eq = true;
                    }
                    for ((id, bit), value) in DSP_TONES.into_iter().zip(next_tone) {
                        if (permitted & bit) != 0 && self.panel.settings.value(id) != value {
                            self.panel.settings.set(id, value);
                            dsp_tone_bits |= bit;
                        }
                    }
                    self.dsp_active = true;
                } else if self.dsp_active || is_restore_space {
                    if let Some(orig_eq) = self.dsp_base_eq[slot_idx].take() {
                        if self.panel.settings.mixer.curve() != orig_eq {
                            let mut t = self.panel.settings.mixer.tuning();
                            t.gains = orig_eq;
                            self.panel.settings.mixer.apply(t);
                            intent.eq_mask = 0x1fff;
                            intent.flags |= INTENT_EQ_BULK;
                            dsp_applied_eq = true;
                        }
                    }
                    if let Some(orig_tone) = self.dsp_base_tone.take() {
                        for ((id, bit), value) in DSP_TONES.into_iter().zip(orig_tone) {
                            if (permitted & bit) != 0 && self.panel.settings.value(id) != value {
                                self.panel.settings.set(id, value);
                                dsp_tone_bits |= bit;
                            }
                        }
                    }
                    self.dsp_active = false;
                }
            }
            // Bass Enhancer is PCM-only. A toggle still sends bit 9 of DAP1,
            // but must never recompose a user's edited EQ or send tone writes.
            let pcm_changed = matches!(act, Act::Menu(Command::Tap("pcm_reset")))
                || crate::menu::PCM_CONTROLS
                    .iter()
                    .any(|id| self.panel.settings.value(id) != before.value(id));
            if dolby_changed || spatial_changed || bass_changed || pcm_changed {
                self.queue_dap_sync();
            }
            self.emit_native_setting_actions(&before, act);
            // Android Auto and ordinary USB share the same front-source ID.
            // The controller may reject a release if the route changed while
            // held. Never compound that unconfirmed change on the next tap.
            if let Some(t) = self
                .panel
                .telemetry
                .as_ref()
                .filter(|t| t.front_source == 16)
            {
                if let Some(id) = crate::menu::active_sla_row(t) {
                    self.panel.settings.set(id, i16::from(t.sla_db));
                }
            }
            if is_restore_space && before.value("seat") == 0 {
                self.queue_native_action(AVH_ACT_LISTEN_POS, 0, 0);
            }
            if matches!(act, Act::Menu(Command::Confirm("save_audio")))
                || (matches!(act, Act::Menu(Command::Tap("save_audio"))) && !before.has_sound())
            {
                self.queue_native_action(AVH_ACT_SAVE_SOUND, 0, 0);
            } else if matches!(act, Act::Menu(Command::Confirm("load_audio"))) {
                self.queue_native_action(AVH_ACT_LOAD_SOUND, 0, 0);
            }
        }
        let stage_act = if self.panel.factory_home {
            use crate::menu::{
                stage_balance_editable, stage_center_editable, stage_fader_editable,
                STAGE_UI_BAL_OOR, STAGE_UI_FADER_AVAIL, STAGE_UI_FAD_OOR, STAGE_UI_HAS_BALANCE,
                STAGE_UI_HAS_FADER,
            };
            match stage {
                STAGE_INTENT_BALANCE if stage_balance_editable(self.panel.native_stage) => stage,
                STAGE_INTENT_FADER if stage_fader_editable(self.panel.native_stage) => stage,
                STAGE_INTENT_CENTER if stage_center_editable(self.panel.native_stage) => {
                    self.panel.native_stage =
                        (self.panel.native_stage & !STAGE_UI_BAL_OOR) | STAGE_UI_HAS_BALANCE;
                    if (self.panel.native_stage & STAGE_UI_FADER_AVAIL) != 0 {
                        self.panel.native_stage =
                            (self.panel.native_stage & !STAGE_UI_FAD_OOR) | STAGE_UI_HAS_FADER;
                    }
                    stage
                }
                _ => 0,
            }
        } else {
            0
        };
        if self.panel.factory_home
            && intent.flags != 0
            && (intent.flags & (INTENT_SLOT_SWITCH | INTENT_EQ_BULK)) != INTENT_SLOT_SWITCH
            && self.panel.settings.mixer.slot() == before.mixer.slot()
        {
            self.sync_global_sub_slots(&before);
        }
        let active = self.panel.settings.mixer.active_source();
        if select && matches!(self.panel.page, Page::Player | Page::Phone(_)) {
            if self.panel.factory_home {
                self.front_baseline.get_or_insert(0);
            }
            let query = self.new_session();
            flags |= SOURCE;
            if self.panel.factory_home {
                flags |= query | QUERY;
            }
        } else if active != before.mixer.active_source()
            || (active >= 2 && self.session != 0 && !self.panel.source_enabled(active))
            || (active == 2 && before.value("bt_audio") == 0 && self.panel.source_enabled(2))
            || (active == 5 && before.value("aux") == 0 && self.panel.source_enabled(5))
        {
            flags |= self.new_session();
        }
        if leaving_unconfirmed_player && !matches!(self.panel.page, Page::Player | Page::Phone(_)) {
            // Keep the retry page while it is open. Once dismissed, restore the
            // actual source even if a rejected selection left it unchanged.
            self.front_baseline = None;
            self.readback_due = true;
            if let Some(tel) = self.panel.telemetry {
                flags |= self.follow_front(&tel);
            }
        }
        if let Some((mode, allow)) = change {
            if !self.panel.factory_home {
                self.policy = match mode {
                    Mode::Apple => 1,
                    Mode::Android => 2,
                } | (u32::from(allow) << 8);
                flags |= POLICY;
            }
        }
        self.environment();
        let explicit_light = self.panel.factory_home
            && match act {
                Act::Max
                | Act::LightStep(_)
                | Act::Slide(crate::ui::Knob::Light)
                | Act::Adjust(crate::ui::Knob::Light, _) => true,
                Act::Menu(Command::Choose("trigger", 1)) => !self.panel.time_unset,
                Act::Menu(Command::Choose("trigger", 2)) => true,
                _ => false,
            };
        if was_sun != self.panel.sunlight || explicit_light {
            flags |= LIGHT;
        }
        // Coalesced Day/Night dimmer persistence on release/preset press — NEVER for Sunlight!
        let persist_dimmer = self.panel.factory_home
            && !self.panel.sunlight
            && match act {
                Act::Max
                | Act::LightStep(_)
                | Act::Slide(crate::ui::Knob::Light)
                | Act::Adjust(crate::ui::Knob::Light, _) => true,
                Act::Menu(Command::Slide("picture_step") | Command::Delta("picture_step", _)) => {
                    self.panel.settings.value("picture_source") == 0
                }
                _ => false,
            };
        if persist_dimmer {
            let night = i32::from(self.panel.settings.mixer.night());
            let step = i32::from(self.panel.settings.step().clamp(1, 48));
            self.queue_native_action(AVH_ACT_DIMMER_PERSIST, night, step);
        }
        let fresh_intent = self.sound_captured_rev == self.sound_revision;
        let fresh_stage = self.stage_captured_rev == self.sound_revision;
        let mut effects = self.changes(&before);
        if self.panel.factory_home {
            if intent.flags != 0 || dsp_tone_bits != 0 {
                let explicit_force = dsp_applied_eq
                    || dsp_tone_bits != 0
                    || matches!(
                        act,
                        Act::Flat | Act::Menu(Command::Choose("recipe" | "lp_order", _))
                    );
                if (effects & SOUND) == 0 && explicit_force {
                    self.revision = token();
                    self.sound_revision = token();
                    effects |= PROFILE | SOUND;
                }
            }
            if stage_act != 0 && (effects & SOUND) == 0 && stage_act == STAGE_INTENT_CENTER {
                self.revision = token();
                self.sound_revision = token();
                effects |= PROFILE | SOUND;
            }
            if (effects & SOUND) != 0 {
                if let Some((id, bit)) = tone {
                    if self.panel.settings.value(id) != before.value(id) {
                        self.tone_intent = bit;
                        self.tone_edit_revision = self.sound_revision;
                    }
                }
                if dsp_tone_bits != 0 {
                    self.tone_intent |= dsp_tone_bits;
                    self.tone_edit_revision = self.sound_revision;
                }
                if intent.flags != 0 {
                    self.record_sound_intent(fresh_intent, intent);
                } else if fresh_intent {
                    self.sound_intent = SoundIntent::default();
                }
            }
            if stage_act != 0 && effects & SOUND != 0 {
                self.record_stage_intent(fresh_stage, stage_act);
            } else if fresh_stage {
                // A reset that preserves stage may have no sound delta. Do not
                // expose a previously captured edit as a request from that reset.
                self.stage_intent = 0;
            }
        }
        if let Some(ms) = entering {
            if self.panel.page == Page::Settings
                && previous_view != self.panel.menu.current()
                && !self.panel.menu.calibrating()
                && flags & FACTORY == 0
            {
                // Paint the final page once. The slide moves its pixels.
                let back = self.panel.menu.depth() < depth;
                if !self.panel.vol_hud_active {
                    self.paint();
                    self.panel.motion.start_settings(back, ms);
                    self.start_slide();
                    return flags | effects | FRAME;
                }
                self.panel.motion.start_settings(back, ms);
                return flags | effects | self.paint_snapshot();
            }
        }
        flags | effects | self.paint()
    }
    fn emit_native_setting_actions(&mut self, before: &Settings, act: Act) {
        let new = &self.panel.settings;
        if new == before {
            return;
        }
        let actions = &mut self.native_actions;
        let mut push = |op: u32, arg0: i32, arg1: i32| {
            if actions.len() >= ACTION_CAP {
                actions.pop_front();
            }
            actions.push_back((op, arg0, arg1));
        };
        let edit = match act {
            Act::Menu(
                Command::Delta(id, _)
                | Command::Slide(id)
                | Command::Tap(id)
                | Command::Choose(id, _),
            ) => Some(id),
            _ => None,
        };
        for (ch, id) in ["gain0", "gain1", "gain2", "gain3"].into_iter().enumerate() {
            let old_v = before.value(id);
            let new_v = new.value(id);
            if edit == Some(id) && new_v != old_v {
                let diff = new_v - old_v;
                let step = i32::from(diff.signum());
                for _ in 0..diff.abs().min(34) {
                    push(AVH_ACT_SPK_LEVEL, ch as i32, step);
                }
            }
        }
        if new.value("seat") != before.value("seat") {
            push(AVH_ACT_LISTEN_POS, i32::from(new.value("seat")), 0);
        }
        let hp_changed = edit.is_some_and(|id| {
            matches!(id, "front_hp" | "rear_hp" | "hp_order") && new.value(id) != before.value(id)
        });
        if hp_changed {
            let slope = i32::from(new.value("hp_order").clamp(0, 1));
            let encode_hp = |v: i16| -> i32 {
                let (on, cut) = match v {
                    1 => (0, 0),
                    0 => {
                        if new.mixer.sub() {
                            (1, i32::from(new.mixer.cutoff()))
                        } else {
                            (0, 0)
                        }
                    }
                    n => (1, i32::from(n.clamp(2, 10))),
                };
                (on << 8) | (slope << 5) | cut
            };
            if new.value("front_hp") != before.value("front_hp")
                || new.value("hp_order") != before.value("hp_order")
            {
                push(AVH_ACT_CROSSOVER_HP, 0, encode_hp(new.value("front_hp")));
            }
            if self.panel.telemetry.is_some_and(|t| t.rear_out == 1)
                && (new.value("rear_hp") != before.value("rear_hp")
                    || new.value("hp_order") != before.value("hp_order"))
            {
                push(AVH_ACT_CROSSOVER_HP, 1, encode_hp(new.value("rear_hp")));
            }
        }
        // SLA writes affect whichever input is live when the controller
        // receives the command. Carry the expected input for a final check.
        if let Some(tel) = self.panel.telemetry.as_ref() {
            if let Some(id) = crate::menu::active_sla_row(tel) {
                if edit == Some(id) && new.value(id) != before.value(id) {
                    let stamp = match id {
                        "src_am" => i32::from_le_bytes([
                            tel.front_source,
                            tel.radio_family,
                            tel.radio_subband,
                            tel.sla_db as u8,
                        ]),
                        // Stock source 16 uses group 24 for Android Auto. Bind the
                        // request to this route so a USB drive cannot inherit it.
                        "src1" => i32::from_le_bytes([
                            tel.front_source,
                            24,
                            tel.carplay_raw,
                            tel.sla_db as u8,
                        ]),
                        _ => i32::from(tel.front_source),
                    };
                    push(AVH_ACT_SLA, i32::from(new.value(id)), stamp);
                }
            }
        }
        if edit == Some("rear_output")
            && new.value("rear_output") != before.value("rear_output")
            && self.panel.rear_output_allowed()
        {
            push(AVH_ACT_REAR_OUT, i32::from(new.value("rear_output")), 0);
        }
        for (id, kind) in [
            ("black", 0i32),
            ("picture_contrast", 1),
            ("chroma", 2),
            ("hue", 3),
            ("temp", 5),
        ] {
            let v = new.value(id);
            if edit == Some(id) && new.value("picture_source") == 0 && v != before.value(id) {
                push(AVH_ACT_PIC_ADJUST, kind, i32::from(v));
            }
        }
        if edit == Some("bt_audio") && new.value("bt_audio") != before.value("bt_audio") {
            push(AVH_ACT_BT_AUDIO_EN, i32::from(new.value("bt_audio")), 0);
        }
        if edit == Some("usb_mtp") && new.value("usb_mtp") != before.value("usb_mtp") {
            push(
                AVH_ACT_USB_MTP,
                if new.value("usb_mtp") != 0 { 2 } else { 1 },
                0,
            );
        }
        if edit == Some("aux") && new.value("aux") != before.value("aux") {
            push(AVH_ACT_AUX_EN, i32::from(new.value("aux")), 0);
        }
    }
    /// Logical media keys routed by the owner (front panel or steering).
    /// Keep tuning active even while another app page has the user's focus.
    pub fn media_key(&mut self, focus: u32, key: u32, session: u32, item: u32) -> Reply<i32> {
        use crate::media::{Transport::*, PLAYING};
        self.require(focus)?;
        let action = match key {
            18..=20 => {
                let now = self.panel.now.as_ref().ok_or(STALE)?;
                if session == 0 || now.session != session || item == 0 || now.item != item {
                    return Err(STALE);
                }
                let request = match (now.source, key) {
                    (3, 18) => ScanDown,
                    (3, 20) => ScanUp,
                    (_, 18) => Previous,
                    (_, 19) if now.state == PLAYING => Pause,
                    (_, 19) => Play,
                    _ => Next,
                };
                if now.command(request, 0).is_none() {
                    return Ok(0);
                }
                Act::Media(request)
            }
            21..=23 if session != 0 || item != 0 => return Err(INVALID),
            21 if self.panel.factory_home => Act::MasterVol(-1),
            22 if self.panel.factory_home => Act::MasterVol(1),
            23 if self.panel.factory_home => Act::MasterMute(self.panel.mute_mode),
            21 => Act::Level(-1),
            22 => Act::Level(1),
            23 => Act::Menu(Command::Tap("monitor_mute")),
            _ => return Err(INVALID),
        };
        self.cancel();
        Ok(self.apply(action, 0, 0))
    }
    pub fn input(&mut self, focus: u32, event: Input, ms: u32) -> Reply<i32> {
        self.require(focus)?;
        use Input::*;
        self.tone_intent = 0;
        if matches!(event, Down(..)) {
            self.blocked_sound_edits = 0;
            self.press_started_ms = ms;
        }
        let (x, y) = match event {
            Down(x, y) | Move(x, y) | Up(x, y) => (x, y),
            Cancel => {
                let repaint = self.preview_visible;
                self.cancel();
                return Ok(if repaint { self.paint() } else { 0 });
            }
            key => {
                let action = match key {
                    Home => Act::Show(Page::Home),
                    Back => self.back(),
                    Eq => Act::Show(Page::Eq),
                    Sub => Act::Show(Page::Sub),
                    Light => Act::Show(Page::Light),
                    Settings => Act::Show(Page::Settings),
                    _ => return Err(INVALID),
                };
                self.cancel();
                return Ok(self.apply_at(action, 0, 0, Some(ms)));
            }
        };
        if x >= 840 || y >= 480 {
            self.cancel();
            return Err(INVALID);
        }
        if matches!(event, Down(..)) != self.pressed.is_none()
            || self.pressed.is_some_and(|at| ms.wrapping_sub(at) > 3000)
        {
            self.cancel();
            return Err(STATE);
        }
        self.pressed = if matches!(event, Up(..)) {
            None
        } else {
            Some(ms)
        };
        let raw = self.panel.page == Page::Settings
            && self.panel.menu.calibrating()
            && self
                .panel
                .telemetry
                .as_ref()
                .is_none_or(|t| t.call_key().is_none() && t.pair_key().is_none());
        self.touch.configure(&self.panel.settings, raw);
        self.touch.set_native(self.panel.factory_home);
        let last = self.touch.preview();
        let prev_pressed = self.panel.pressed_area;
        // The 840-wide panel reports the outer gutter too. Extend the
        // left rail to that edge without moving its visible 800-wide layout
        // or shifting raw calibration samples.
        let x = if self.panel.factory_home && !raw {
            x.max(20)
        } else {
            x
        };
        let commit = self.touch.point_at(
            x,
            y,
            self.pressed.is_some(),
            self.frame.as_ref().ok_or(STATE)?,
            ms,
        );
        let hit_area = |act: Act| {
            if !self.panel.factory_home || act.is_slider() || matches!(act, Act::Band(_)) {
                return None;
            }
            let frame = self.frame.as_ref()?;
            let (cx, cy) = (self.touch.last_x(), self.touch.last_y());
            frame
                .hits
                .iter()
                .find(|(r, a)| *a == act && r.has(cx, cy))
                .or_else(|| frame.hits.iter().find(|(_, a)| *a == act))
                .map(|(r, _)| *r)
        };
        let next_pressed = self
            .touch
            .pressed_act()
            .and_then(hit_area)
            .and_then(|area| {
                if area.0 == 20 && area.2 == 76 {
                    // Inset the highlight equally on every side.
                    self.anim_enabled
                        .then_some(crate::draw::Area(22, area.1 + 2, 72, area.3 - 4))
                } else {
                    Some(area)
                }
            });
        let commit_area = commit
            .filter(|(act, _)| !matches!(act, Act::ExpandEq(_)))
            .and_then(|(act, _)| hit_area(act));
        self.panel.pressed_area = next_pressed;
        // The pressed state is a final overlay. Paint only its bounds on
        // DOWN. Cancellation and UP rebuild the unmodified underlying page.
        if matches!(event, Down(..))
            && !self.panel.motion.is_active()
            && !self.panel.vol_hud_active
            && !self.preview_visible
        {
            if let (Some(area), Some(frame)) = (next_pressed, self.frame.as_mut()) {
                frame.pressed_ring(area);
                self.preview_visible = true;
                let mut drawn = Dirty::default();
                drawn.add(area);
                return Ok(self.drew(drawn));
            }
        }
        let flags = if let Some((act, cx)) = commit {
            let cy = self.touch.last_y();
            // A preset or light Memo hold uses the original DOWN time across repeat samples.
            // Promote only a completed on-target release. The native ten-pixel
            // edge tolerance for ordinary taps must never authorize a write.
            let act = match act {
                Act::Menu(Command::Confirm("wheel_assign" | "wheel_setup"))
                    if self
                        .frame
                        .as_ref()
                        .ok_or(STATE)?
                        .pick(self.touch.last_x(), cy)
                        != Some(act) =>
                {
                    return Ok(self.paint());
                }
                Act::Menu(Command::Tap("key_memo")) if self.panel.factory_home => {
                    if self
                        .frame
                        .as_ref()
                        .ok_or(STATE)?
                        .pick(self.touch.last_x(), cy)
                        != Some(act)
                    {
                        return Ok(self.paint());
                    }
                    Act::Menu(Command::Choose(
                        "key_memo",
                        i16::from(ms.wrapping_sub(self.press_started_ms) >= 2_000),
                    ))
                }
                Act::Media(
                    crate::media::Transport::BestStations
                    | crate::media::Transport::CancelBestStations,
                ) if self
                    .frame
                    .as_ref()
                    .ok_or(STATE)?
                    .pick(self.touch.last_x(), cy)
                    != Some(act) =>
                {
                    return Ok(self.paint());
                }
                Act::Media(crate::media::Transport::Recall(slot))
                    if ms.wrapping_sub(self.press_started_ms) >= 2000
                        && self
                            .panel
                            .now
                            .is_some_and(|n| n.caps & crate::media::STORE_PRESET != 0) =>
                {
                    if self
                        .frame
                        .as_ref()
                        .ok_or(STATE)?
                        .pick(self.touch.last_x(), cy)
                        != Some(act)
                    {
                        return Ok(self.paint());
                    }
                    Act::Media(crate::media::Transport::Store(slot))
                }
                _ => act,
            };
            let old_page = self.panel.page;
            let old_day_colors = self.panel.day_colors_open;
            let old_slot = old_page.rail_slot();
            let old_menu_view = self.panel.menu.current();
            let old_switch = commit_area.and_then(|r| self.frame.as_ref()?.switch_in(r));
            let f = self.apply_at(act, cx, cy, Some(ms));
            if self.panel.factory_home
                && self.anim_enabled
                && !self.panel.motion.settings_active
                && f >= 0
                && f & (FRAME | FACTORY) == FRAME
            {
                let new_slot = self.panel.page.rail_slot();
                let view_changed = old_page != self.panel.page
                    || old_menu_view != self.panel.menu.current()
                    || old_day_colors != self.panel.day_colors_open;
                if view_changed || matches!(act, Act::Detail(_)) {
                    if new_slot != old_slot {
                        self.panel.motion.start_nav(old_slot, new_slot, ms);
                    } else if let Act::Detail(fine) = act {
                        self.panel
                            .motion
                            .start_page_slide(if fine { 16 } else { -16 }, 0, ms);
                    } else {
                        let back = old_day_colors
                            || matches!(act, Act::Menu(Command::Back) | Act::Return)
                            || self.panel.page == Page::Home;
                        self.panel
                            .motion
                            .start_page_slide(if back { -28 } else { 28 }, 0, ms);
                    }
                    if self.panel.vol_hud_active {
                        // The volume overlay stays fixed above the moving page.
                        self.paint_snapshot();
                    } else {
                        self.start_slide();
                    }
                } else if let (Some(area), Some(frame)) = (commit_area, self.frame.as_mut()) {
                    if area.0 >= 96 && area.0 + area.2 <= 820 && area.2 > 8 && area.3 > 8 {
                        if let Some((x, y, on)) = frame.switch_in(area) {
                            // Only animate the thumb when the value actually changed.
                            if old_switch == Some((x, y, !on)) {
                                self.panel.motion.start_switch(x, y, on, ms);
                            }
                        }
                        self.panel
                            .motion
                            .start_ripple(area, self.touch.last_x(), cy, ms);
                        if self.panel.vol_hud_active {
                            self.paint_snapshot();
                        } else {
                            // Save the clean final control before either effect is drawn.
                            self.motion_patch.capture(&frame.p, area);
                            let motion = self.panel.motion;
                            frame.motion = motion;
                            if motion.switch_active {
                                frame.repaint_switch(
                                    &self.panel,
                                    motion.switch_x.into(),
                                    motion.switch_y.into(),
                                    motion.switch_to_on,
                                );
                            }
                            frame.draw_ripple(true);
                            let mut drawn = Dirty::default();
                            drawn.add(area);
                            self.drew(drawn);
                        }
                    }
                }
            }
            if f == 0 && prev_pressed.is_some() {
                self.paint()
            } else {
                f
            }
        } else if self.touch.preview() != last || next_pressed != prev_pressed {
            if let (Some((Act::TuneBand(prev), _)), Some((Act::TuneBand(band), travel))) =
                (last, self.touch.preview())
            {
                if band == prev
                    && band < 13
                    && self.panel.factory_home
                    && self.panel.page == Page::Eq
                    && self.preview_visible
                    && !self.panel.vol_hud_active
                    && !self.panel.motion.is_active()
                {
                    let drawn = self.frame.as_mut().ok_or(STATE)?.repaint_band(
                        &self.panel,
                        band,
                        travel,
                    );
                    return Ok(self.drew(drawn));
                }
            }
            self.paint()
        } else {
            0
        };
        if matches!(event, Up(..)) {
            self.blocked_sound_edits = 0;
        }
        Ok(flags)
    }
    /// Advance active Material animations. Returns 0 if idle, 1 if
    /// still animating, or 2 if just settled on the final resting frame.
    pub fn anim_tick(&mut self, focus: u32, ms: u32) -> Reply<i32> {
        self.require(focus)?;
        if !self.panel.factory_home {
            return Ok(0);
        }
        self.anim_enabled = true;
        let was_page = self.panel.motion.page_active;
        let nav_to = self.panel.motion.nav_to;
        let old_emphasis = self.panel.motion.nav_emphasis(nav_to, nav_to);
        let was_sw = self.panel.motion.switch_active;
        let was_rip = self.panel.motion.ripple_active;
        let sw_x = i32::from(self.panel.motion.switch_x);
        let sw_y = i32::from(self.panel.motion.switch_y);
        let sw_on = self.panel.motion.switch_to_on;
        let old_offset = self.panel.motion.content_offset();
        let old_veil = self.panel.motion.cover_veil;
        let state = self.panel.motion.advance(ms);
        if old_veil != 0 {
            if self.panel.motion.cover_veil != old_veil {
                let shown = self.track_shown();
                let area = self
                    .frame
                    .as_mut()
                    .filter(|_| shown)
                    .and_then(|f| f.repaint_cover(&self.panel));
                if let Some(area) = area {
                    let mut drawn = Dirty::default();
                    drawn.add(area);
                    self.drew(drawn);
                } else {
                    self.paint_snapshot();
                }
            }
            return Ok(state);
        }
        if (was_page || was_rip) && self.motion_patch.area().is_none() {
            // Rich images may exceed the patch budget. Keep the same motion
            // and composition order with a fresh render in the existing surface.
            self.paint_snapshot();
            return Ok(state);
        }
        if state == 0 {
            return Ok(0);
        }
        let Some(frame) = self.frame.as_mut() else {
            return Ok(0);
        };
        let mut drawn = Dirty::default();
        frame.motion = self.panel.motion;
        if was_page {
            let offset = frame.motion.content_offset();
            if offset != old_offset {
                // Shift retained pixels by just the delta. Expose the clipped
                // edge at its absolute position, including the last resting frame.
                frame.p.shift_content(
                    offset.0 - old_offset.0,
                    offset.1 - old_offset.1,
                    frame.p.t.canvas,
                    96,
                    820,
                );
                self.motion_patch.restore(&mut frame.p, offset);
                drawn.add(Area(96, 0, 724, 480));
            }
        }
        if old_emphasis != frame.motion.nav_emphasis(nav_to, nav_to) {
            for area in frame.repaint_nav(&self.panel) {
                drawn.add(area);
            }
        }
        if was_rip {
            let area = self.motion_patch.area().ok_or(STATE)?;
            frame.p.block(area, 0, frame.p.t.canvas);
            self.motion_patch.restore(&mut frame.p, (0, 0));
            drawn.add(area);
        }
        if was_sw && sw_x >= 0 && sw_y >= 0 {
            drawn.add(frame.repaint_switch(&self.panel, sw_x, sw_y, sw_on));
        }
        if was_rip {
            frame.draw_ripple(true);
        }
        if !frame.motion.page_active && !frame.motion.ripple_active {
            self.motion_patch.clear();
        }
        if drawn != Dirty::default() {
            self.drew(drawn);
        }
        Ok(state)
    }
    /// The area drawn since the previous call. Several paints can precede one
    /// presentation.
    pub fn take_dirty(&mut self, focus: u32, frame: u32) -> Reply<Dirty> {
        self.require(focus)?;
        if self.generation != frame {
            return Err(STALE);
        }
        Ok(core::mem::take(&mut self.dirty))
    }
    pub fn copy_frame(
        &self,
        focus: u32,
        generation: u32,
        dst: &mut [u8],
        stride: usize,
        format: Format,
    ) -> Reply<()> {
        self.require(focus)?;
        if self.generation != generation {
            return Err(STALE);
        }
        let pixels = self.frame.as_ref().ok_or(STATE)?.p.pixels.data();
        pixels::write(pixels, dst, stride, format)
    }
}
