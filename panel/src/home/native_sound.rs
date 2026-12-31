//! Typed, zero-allocation sound snapshot and stock readback seeding exports for
//! the cooperative AVH-Z5190BT India 8.11 controller port. Included from
//! `panel/src/home/abi.rs` for `#[cfg(any(test, target_os = "none"))]`.
use super::super::{STAGE_INTENT_BALANCE, STAGE_INTENT_CENTER, STAGE_INTENT_FADER};
use super::{token, with, Home, Reply, SoundIntent, INVALID, STALE, STATE};
use crate::menu::{
    STAGE_UI_BAL_OOR, STAGE_UI_FADER_AVAIL, STAGE_UI_FAD_OOR, STAGE_UI_HAS_BALANCE,
    STAGE_UI_HAS_FADER, STAGE_UI_READY,
};
use core::mem::size_of;

pub(super) const SEED_HAS_EQ: u8 = 1 << 0;
const SEED_SELECT_SLOT: u8 = 1 << 1;
pub(super) const SEED_HAS_SUB_EN: u8 = 1 << 2;
pub(super) const SEED_HAS_CUTOFF: u8 = 1 << 3;
pub(super) const SEED_HAS_SLOPE: u8 = 1 << 4;
const SEED_HAS_PHASE: u8 = 1 << 5;
const SEED_HAS_LEVEL: u8 = 1 << 6;
pub(super) const SEED_EQ_ONLY: u8 = 1 << 7;

/// Exact 24-byte C-compatible layout matching `struct avh_sound_snap` in
/// `panel/port/avh811/sound.h`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NativeSound {
    pub gains: [i8; 13],
    pub slot: u8,
    pub sub_enabled: u8,
    pub cutoff: u8,
    pub lp_order: u8,
    pub reversed: u8,
    pub sub_db: i8,
    pub _pad: u8,
    pub eq_mask: u16,
    pub intent: u16,
}

const _: () = assert!(size_of::<NativeSound>() == 24);

/// Exact 21-byte C-compatible layout matching `struct avh_sound_seed` in
/// `panel/port/avh811/sound.h`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NativeSoundSeed {
    pub gains: [i8; 13],
    pub flags: u8,
    pub eq_slot: u8,
    pub sub_enabled: u8,
    pub cutoff: u8,
    pub lp_order: u8,
    pub reversed: u8,
    pub sub_db: i8,
    pub observe: u8,
}

const _: () = assert!(size_of::<NativeSoundSeed>() == 21);

/// Exact 4-byte additive C layout matching `struct avh_stage_snap` in
/// `panel/port/avh811/sound.h`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NativeStage {
    pub balance: i8, // -15..+15 (- Left, + Right)
    pub fader: i8,   // -15..+15 (- Front, + Rear)
    pub intent: u8,  // STAGE_INTENT_* bitmask
    pub _pad: u8,    // 0
}

const _: () = assert!(size_of::<NativeStage>() == 4);

/// Exact 4-byte additive C layout matching `struct avh_stage_seed` in
/// `panel/port/avh811/sound.h`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NativeStageSeed {
    pub balance: i8, // -15..+15 (valid iff STAGE_UI_HAS_BALANCE)
    pub fader: i8,   // -15..+15 (valid iff STAGE_UI_HAS_FADER; Material polarity)
    pub flags: u8,   // STAGE_UI_* bitmask
    pub _pad: u8,    // 0
}

const _: () = assert!(size_of::<NativeStageSeed>() == 4);

impl NativeStageSeed {
    fn valid(&self) -> bool {
        if self._pad != 0 || (self.flags & STAGE_UI_READY) == 0 {
            return false;
        }
        if (self.flags & STAGE_UI_HAS_BALANCE) != 0
            && ((self.flags & STAGE_UI_BAL_OOR) != 0 || !(-15..=15).contains(&self.balance))
        {
            return false;
        }
        if (self.flags & STAGE_UI_HAS_FADER) != 0
            && ((self.flags & STAGE_UI_FADER_AVAIL) == 0
                || (self.flags & STAGE_UI_FAD_OOR) != 0
                || !(-15..=15).contains(&self.fader))
        {
            return false;
        }
        if (self.flags & STAGE_UI_FAD_OOR) != 0 && (self.flags & STAGE_UI_FADER_AVAIL) == 0 {
            return false;
        }
        true
    }
}

fn gains_valid(gains: &[i8; 13]) -> bool {
    gains.iter().all(|&g| (-12..=12).contains(&g) && g % 2 == 0)
}

impl NativeSoundSeed {
    fn valid(&self) -> bool {
        if self.flags == 0 {
            return false;
        }
        if (self.flags & SEED_SELECT_SLOT) != 0 && (self.flags & SEED_HAS_EQ) == 0 {
            return false;
        }
        if (self.flags & SEED_HAS_EQ) != 0 && (self.eq_slot >= 2 || !gains_valid(&self.gains)) {
            return false;
        }
        if (self.flags & SEED_EQ_ONLY) != 0
            && (self.flags
                & (SEED_HAS_SUB_EN
                    | SEED_HAS_CUTOFF
                    | SEED_HAS_SLOPE
                    | SEED_HAS_PHASE
                    | SEED_HAS_LEVEL))
                != 0
        {
            return false;
        }
        if (self.flags & SEED_HAS_SUB_EN) != 0 && self.sub_enabled > 1 {
            return false;
        }
        if (self.flags & SEED_HAS_CUTOFF) != 0 && self.cutoff > 10 {
            return false;
        }
        if (self.flags & SEED_HAS_SLOPE) != 0 && self.lp_order > 1 {
            return false;
        }
        if (self.flags & SEED_HAS_PHASE) != 0 && self.reversed > 1 {
            return false;
        }
        if (self.flags & SEED_HAS_LEVEL) != 0 && !(-24..=10).contains(&self.sub_db) {
            return false;
        }
        true
    }
}

pub(super) fn snapshot(home: &mut Home, revision: u32, sound_revision: u32) -> Reply<NativeSound> {
    if !home.panel.factory_home {
        return Err(STATE);
    }
    if revision == 0 || sound_revision == 0 {
        return Err(INVALID);
    }
    if home.revision != revision || home.sound_revision != sound_revision {
        return Err(STALE);
    }
    let settings = &home.panel.settings;
    let mixer = &settings.mixer;
    let gains = mixer.curve();
    let slot = mixer.slot();
    let sub_enabled = u8::from(mixer.sub());
    let cutoff = mixer.cutoff();
    let sub_db = mixer.trim();
    let reversed = u8::from(mixer.reversed());
    let lp_order = settings.value("lp_order");

    if slot >= 2
        || cutoff > 10
        || !(-24..=10).contains(&sub_db)
        || !matches!(lp_order, 0 | 1)
        || !gains_valid(&gains)
    {
        return Err(STATE);
    }

    home.sound_captured_rev = sound_revision;

    Ok(NativeSound {
        gains,
        slot: slot as u8,
        sub_enabled,
        cutoff,
        lp_order: lp_order as u8,
        reversed,
        sub_db,
        _pad: 0,
        eq_mask: home.sound_intent.eq_mask & 0x1fff,
        intent: home.sound_intent.flags,
    })
}

pub(super) fn seed_home(home: &mut Home, seed: NativeSoundSeed) -> Reply<i32> {
    if !home.panel.factory_home {
        return Err(STATE);
    }
    if home.pressed.is_some() || home.touch.preview().is_some() {
        return Err(STATE);
    }
    if !seed.valid() {
        return Err(INVALID);
    }

    let before = home.panel.settings.clone();
    let orig_slot = home.panel.settings.mixer.slot();
    let eq_only = (seed.flags & SEED_EQ_ONLY) != 0;

    if (seed.flags & SEED_HAS_EQ) != 0 {
        let target_slot = usize::from(seed.eq_slot);
        home.panel.settings.mixer.select_slot(target_slot);
        let mut t = home.panel.settings.mixer.tuning();
        t.gains = seed.gains;
        home.panel.settings.mixer.apply(t);
        home.panel.settings.mixer.clear_undo();
        if target_slot < home.dsp_base_eq.len() {
            home.dsp_base_eq[target_slot] = None;
        }
    }

    let has_sub =
        (seed.flags & (SEED_HAS_SUB_EN | SEED_HAS_CUTOFF | SEED_HAS_PHASE | SEED_HAS_LEVEL)) != 0;
    if !eq_only && has_sub {
        for slot_i in 0..2 {
            home.panel.settings.mixer.select_slot(slot_i);
            let mut t = home.panel.settings.mixer.tuning();
            if (seed.flags & SEED_HAS_SUB_EN) != 0 {
                t.sub_enabled = seed.sub_enabled != 0;
            }
            if (seed.flags & SEED_HAS_CUTOFF) != 0 {
                t.cutoff = seed.cutoff;
            }
            if (seed.flags & SEED_HAS_PHASE) != 0 {
                t.reversed = seed.reversed != 0;
            }
            if (seed.flags & SEED_HAS_LEVEL) != 0 {
                t.sub_db = seed.sub_db;
            }
            home.panel.settings.mixer.apply(t);
            home.panel.settings.mixer.clear_undo();
        }
    }

    // EQ-only refreshes do not observe subwoofer state. A fresh subwoofer
    // reading without a listed slope must hide the stored fallback.
    let slope_was_known = home.panel.native_slope_known;
    if (seed.flags & SEED_HAS_SLOPE) != 0 {
        home.panel.native_slope_known = true;
        home.panel
            .settings
            .set("lp_order", i16::from(seed.lp_order));
    } else if has_sub {
        home.panel.native_slope_known = false;
    }

    let final_slot = if (seed.flags & SEED_SELECT_SLOT) != 0 {
        usize::from(seed.eq_slot)
    } else {
        orig_slot
    };
    home.panel.settings.mixer.select_slot(final_slot);

    if home.panel.settings != before {
        home.revision = token();
        home.sound_revision = token();
    } else if home.panel.native_slope_known == slope_was_known {
        return Ok(0);
    }
    home.sound_intent = SoundIntent::default();
    home.sound_captured_rev = home.sound_revision;
    Ok(home.paint())
}

/// Export the active Material EQ and Subwoofer controls plus per-action edit
/// intent as a typed 24-byte struct without allocating on the heap.
///
/// # Safety
/// For the cooperative controller port only. `dest` must point to a writable,
/// exclusive `NativeSound` of `size_of::<NativeSound>()` (24) bytes. On any
/// error, `dest` is left untouched and no pointers are retained.
#[no_mangle]
pub unsafe extern "C" fn material_native_sound(
    revision: u32,
    sound_revision: u32,
    dest: *mut NativeSound,
    bytes: usize,
) -> i32 {
    if dest.is_null() || !dest.is_aligned() || bytes != size_of::<NativeSound>() {
        return INVALID;
    }
    if revision == 0 || sound_revision == 0 {
        return INVALID;
    }
    with(|home| {
        let snap = snapshot(home, revision, sound_revision)?;
        // SAFETY: caller supplies an exclusive 24-byte output buffer.
        unsafe { dest.write(snap) };
        Ok(0)
    })
}

/// Seed Material Home EQ and Subwoofer settings from validated live stock
/// readback without scheduling outbound stock writes.
///
/// # Safety
/// For the cooperative controller port only. `src` must point to a readable,
/// initialized `NativeSoundSeed` of `size_of::<NativeSoundSeed>()` (21) bytes.
#[no_mangle]
pub unsafe extern "C" fn material_native_seed(src: *const NativeSoundSeed, bytes: usize) -> i32 {
    if src.is_null() || !src.is_aligned() || bytes != size_of::<NativeSoundSeed>() {
        return INVALID;
    }
    // SAFETY: caller supplies one readable, aligned NativeSoundSeed for this call.
    let seed = unsafe { src.read() };
    if !seed.valid() {
        return INVALID;
    }
    with(|home| seed_home(home, seed))
}

pub(super) fn stage_snapshot(
    home: &mut Home,
    revision: u32,
    sound_revision: u32,
) -> Reply<NativeStage> {
    if !home.panel.factory_home {
        return Err(STATE);
    }
    if revision == 0 || sound_revision == 0 {
        return Err(INVALID);
    }
    if home.revision != revision || home.sound_revision != sound_revision {
        return Err(STALE);
    }
    let bal = home.panel.settings.value("balance");
    let fad = home.panel.settings.value("fader");
    if !(-15..=15).contains(&bal) || !(-15..=15).contains(&fad) {
        return Err(STATE);
    }
    home.stage_captured_rev = sound_revision;
    Ok(NativeStage {
        balance: bal as i8,
        fader: fad as i8,
        intent: home.stage_intent
            & (STAGE_INTENT_BALANCE | STAGE_INTENT_FADER | STAGE_INTENT_CENTER),
        _pad: 0,
    })
}

pub(super) fn seed_stage_home(home: &mut Home, seed: NativeStageSeed) -> Reply<i32> {
    if !home.panel.factory_home {
        return Err(STATE);
    }
    if home.pressed.is_some() || home.touch.preview().is_some() {
        return Err(STATE);
    }
    if !seed.valid() {
        return Err(INVALID);
    }

    let before_settings = home.panel.settings.clone();
    let before_ui = home.panel.native_stage;

    if (seed.flags & STAGE_UI_HAS_BALANCE) != 0 {
        home.panel.settings.set("balance", i16::from(seed.balance));
    }
    if (seed.flags & STAGE_UI_HAS_FADER) != 0 {
        home.panel.settings.set("fader", i16::from(seed.fader));
    }

    home.panel.native_stage = seed.flags;

    let settings_changed = home.panel.settings != before_settings;
    let ui_changed = home.panel.native_stage != before_ui;
    if !settings_changed && !ui_changed {
        return Ok(0);
    }

    if settings_changed {
        home.revision = token();
        home.sound_revision = token();
    }
    home.stage_intent = 0;
    home.stage_captured_rev = home.sound_revision;
    Ok(home.paint())
}

/// Export the active Material stage (balance/fader) values and explicit stage
/// edit intent as a typed 4-byte struct without heap allocation.
///
/// # Safety
/// For the cooperative controller port only. `dest` must point to a writable,
/// exclusive `NativeStage` of `size_of::<NativeStage>()` (4) bytes.
#[no_mangle]
pub unsafe extern "C" fn material_native_stage(
    revision: u32,
    sound_revision: u32,
    dest: *mut NativeStage,
    bytes: usize,
) -> i32 {
    if dest.is_null() || !dest.is_aligned() || bytes != size_of::<NativeStage>() {
        return INVALID;
    }
    if revision == 0 || sound_revision == 0 {
        return INVALID;
    }
    with(|home| {
        let snap = stage_snapshot(home, revision, sound_revision)?;
        // SAFETY: caller supplies an exclusive 4-byte output buffer.
        unsafe { dest.write(snap) };
        Ok(0)
    })
}

/// Seed Material stage availability and live in-range balance/fader readback
/// without scheduling outbound stock writes.
///
/// # Safety
/// For the cooperative controller port only. `src` must point to a readable,
/// aligned `NativeStageSeed` of `size_of::<NativeStageSeed>()` (4) bytes.
#[no_mangle]
pub unsafe extern "C" fn material_native_stage_seed(
    src: *const NativeStageSeed,
    bytes: usize,
) -> i32 {
    if src.is_null() || !src.is_aligned() || bytes != size_of::<NativeStageSeed>() {
        return INVALID;
    }
    // SAFETY: caller supplies one readable, aligned NativeStageSeed for this call.
    let seed = unsafe { src.read() };
    if !seed.valid() {
        return INVALID;
    }
    with(|home| seed_stage_home(home, seed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::home::{
        abi::{APP, TEST_APP_LOCK},
        Home, Input, BUSY, FRAME, INTENT_EQ_BULK, INTENT_EQ_PARTIAL, INTENT_SLOT_SWITCH,
        INTENT_SUB_CUTOFF, INTENT_SUB_SLOPE,
    };
    use crate::menu::STAGE_UI_EDITABLE;
    use crate::ui::Act;
    use core::ptr;

    const NOW: u32 = 29_974_208;

    struct ClearApp;
    impl Drop for ClearApp {
        fn drop(&mut self) {
            *APP.lock() = None;
        }
    }

    #[test]
    fn native_sound_snapshot_validation_and_layout() {
        let mut home = Home::start(&[], NOW, Some(false)).unwrap();
        let rev = home.revision;
        let srev = home.sound_revision;

        // Non-native instance is rejected.
        assert_eq!(snapshot(&mut home, rev, srev), Err(STATE));

        home.panel.factory_home = true;
        assert_eq!(snapshot(&mut home, 0, srev), Err(INVALID));
        assert_eq!(snapshot(&mut home, rev, 0), Err(INVALID));
        assert_eq!(snapshot(&mut home, rev.wrapping_add(1), srev), Err(STALE));
        assert_eq!(snapshot(&mut home, rev, srev.wrapping_add(1)), Err(STALE));

        let base = snapshot(&mut home, rev, srev).unwrap();
        assert_eq!(
            base,
            NativeSound {
                gains: [0; 13],
                slot: 0,
                sub_enabled: 0,
                cutoff: 5,
                lp_order: 1,
                reversed: 0,
                sub_db: 0,
                _pad: 0,
                eq_mask: 0,
                intent: 0,
            }
        );

        // Edit Preset B and subwoofer parameters, verify exact byte mapping.
        home.panel.settings.mixer.select_slot(1);
        home.panel.settings.mixer.change(0, 0, 1); // +2 dB @ 50 Hz
        home.panel.settings.mixer.change(12, 12, -1); // -2 dB @ 12.5 kHz
        home.panel.settings.mixer.set_sub(1);
        home.panel.settings.mixer.set_cutoff(3); // 50 Hz
        home.panel.settings.mixer.set_trim(-18);
        home.panel.settings.mixer.set_reversed(1);
        assert!(home.panel.settings.set("lp_order", 0)); // 12 dB/oct
        home.sound_intent = SoundIntent {
            eq_mask: (1 << 0) | (1 << 12),
            flags: INTENT_EQ_PARTIAL,
        };

        let edited = snapshot(&mut home, rev, srev).unwrap();
        let mut exp_gains = [0i8; 13];
        exp_gains[0] = 2;
        exp_gains[12] = -2;
        assert_eq!(
            edited,
            NativeSound {
                gains: exp_gains,
                slot: 1,
                sub_enabled: 1,
                cutoff: 3,
                lp_order: 0,
                reversed: 1,
                sub_db: -18,
                _pad: 0,
                eq_mask: (1 << 0) | (1 << 12),
                intent: INTENT_EQ_PARTIAL,
            }
        );

        // Verify exact C ABI byte offsets (0..24).
        let raw: [u8; 24] = unsafe { core::mem::transmute(edited) };
        assert_eq!(raw[0], 2);
        assert_eq!(raw[12], (-2i8) as u8);
        assert_eq!(raw[13], 1); // slot
        assert_eq!(raw[14], 1); // sub_enabled
        assert_eq!(raw[15], 3); // cutoff
        assert_eq!(raw[16], 0); // lp_order
        assert_eq!(raw[17], 1); // reversed
        assert_eq!(raw[18], (-18i8) as u8); // sub_db
        assert_eq!(raw[19], 0); // _pad
        assert_eq!(u16::from_le_bytes([raw[20], raw[21]]), (1 << 0) | (1 << 12));
        assert_eq!(u16::from_le_bytes([raw[22], raw[23]]), INTENT_EQ_PARTIAL);
    }

    #[test]
    fn native_sound_seed_and_intent_preservation() {
        let mut home = Home::start(&[], NOW, Some(false)).unwrap();
        home.panel.factory_home = true;
        home.acquire().unwrap();

        // Seed non-flat Custom2 curve + global subwoofer (unsupported slope omitted).
        let c2 = [-10, -8, -6, -4, -2, 0, 2, 4, 6, 8, 10, 12, -12];
        let seed = NativeSoundSeed {
            gains: c2,
            flags: SEED_HAS_EQ
                | SEED_SELECT_SLOT
                | SEED_HAS_SUB_EN
                | SEED_HAS_CUTOFF
                | SEED_HAS_PHASE
                | SEED_HAS_LEVEL,
            eq_slot: 1,
            sub_enabled: 1,
            cutoff: 7, // 125 Hz
            lp_order: 0,
            reversed: 1,
            sub_db: -6,
            observe: 0,
        };
        assert_eq!(seed_home(&mut home, seed), Ok(FRAME));
        assert_eq!(home.panel.settings.mixer.slot(), 1);
        assert_eq!(home.panel.settings.mixer.curve(), c2);
        assert!(home.panel.settings.mixer.sub());
        assert_eq!(home.panel.settings.mixer.cutoff(), 7);
        assert!(home.panel.settings.mixer.reversed());
        assert_eq!(home.panel.settings.mixer.trim(), -6);
        assert_eq!(home.panel.settings.value("lp_order"), 1); // untouched!
        assert!(!home.panel.settings.mixer.undo_ready());

        // Re-seeding identical state returns 0 (no frame repaint).
        assert_eq!(seed_home(&mut home, seed), Ok(0));

        let take = |h: &mut Home| -> NativeSound {
            let (r, sr) = (h.revision, h.sound_revision);
            snapshot(h, r, sr).unwrap()
        };

        // Switching to Preset A preserves global subwoofer values in Material!
        home.apply(Act::Preset(0), 0, 0);
        let snap_switch = take(&mut home);
        assert_eq!(snap_switch.slot, 0);
        assert_eq!(snap_switch.intent, INTENT_SLOT_SWITCH);
        assert_eq!(snap_switch.eq_mask, 0);
        assert_eq!(snap_switch.sub_enabled, 1);
        assert_eq!(snap_switch.cutoff, 7);
        assert_eq!(snap_switch.reversed, 1);
        assert_eq!(snap_switch.sub_db, -6);

        // Post-slot-switch EQ-only re-seed updates Preset A curve without touching sub.
        let c1 = [6, 4, 2, 0, -2, -4, -6, -4, -2, 0, 2, 4, 6];
        let eq_seed = NativeSoundSeed {
            gains: c1,
            flags: SEED_HAS_EQ | SEED_EQ_ONLY,
            eq_slot: 0,
            sub_enabled: 0,
            cutoff: 0,
            lp_order: 0,
            reversed: 0,
            sub_db: 0,
            observe: 0,
        };
        assert_eq!(seed_home(&mut home, eq_seed), Ok(FRAME));
        assert_eq!(home.panel.settings.mixer.curve(), c1);
        assert!(home.panel.settings.mixer.sub());
        assert_eq!(home.panel.settings.mixer.cutoff(), 7);

        // Single-band edit records exact 1-band mask.
        home.apply(Act::Adjust(crate::ui::Knob::Equalize(2, 2), 1), 0, 0);
        let snap_band = take(&mut home);
        assert_eq!(snap_band.eq_mask, 1 << 2);
        assert_eq!(snap_band.intent, INTENT_EQ_PARTIAL);

        // Explicit Flatten records bulk intent even if already flat.
        home.apply(Act::Flat, 0, 0);
        let snap_flat = take(&mut home);
        assert_eq!(snap_flat.eq_mask, 0x1fff);
        assert_eq!(snap_flat.intent, INTENT_EQ_BULK);
        assert_eq!(snap_flat.gains, [0; 13]);

        // Cutoff edit mirrors across both slots and sets CUTOFF intent only (not SLOPE).
        home.apply(Act::Adjust(crate::ui::Knob::Cutoff, 1), 0, 0);
        let snap_cut = take(&mut home);
        assert_eq!(snap_cut.cutoff, 8);
        assert_eq!(snap_cut.intent, INTENT_SUB_CUTOFF);
        home.apply(Act::Preset(1), 0, 0);
        assert_eq!(home.panel.settings.mixer.cutoff(), 8);
        assert_eq!(take(&mut home).intent, INTENT_SLOT_SWITCH);

        // Explicit lp_order choice sets SLOPE intent even when value matches existing default.
        home.apply(Act::Menu(crate::menu::Command::Choose("lp_order", 1)), 0, 0);
        let snap_slope = take(&mut home);
        assert_eq!(snap_slope.lp_order, 1);
        assert_eq!(snap_slope.intent, INTENT_SUB_SLOPE);

        // Active touch press rejects seeding conservatively.
        let focus = home.focus;
        home.input(focus, Input::Down(100, 100), 10).unwrap();
        assert_eq!(seed_home(&mut home, eq_seed), Err(STATE));
    }

    #[test]
    fn native_sound_ffi_guards_and_busy_lock() {
        let _serial = TEST_APP_LOCK.lock().unwrap();
        let _cleanup = ClearApp;
        let sentinel = NativeSound {
            gains: [-12; 13],
            slot: 99,
            sub_enabled: 99,
            cutoff: 99,
            lp_order: 99,
            reversed: 99,
            sub_db: 99,
            _pad: 99,
            eq_mask: 0xffff,
            intent: 0xffff,
        };
        let mut out = sentinel;
        let bad_seed = NativeSoundSeed {
            gains: [1; 13], // odd gain is invalid
            flags: SEED_HAS_EQ,
            eq_slot: 0,
            sub_enabled: 0,
            cutoff: 0,
            lp_order: 0,
            reversed: 0,
            sub_db: 0,
            observe: 0,
        };
        let good_seed = NativeSoundSeed {
            gains: [2; 13],
            flags: SEED_HAS_EQ | SEED_HAS_SUB_EN,
            eq_slot: 0,
            sub_enabled: 1,
            cutoff: 0,
            lp_order: 0,
            reversed: 0,
            sub_db: 0,
            observe: 0,
        };

        // Invalid pointer / size / zero revisions fail before touching dest.
        unsafe {
            assert_eq!(material_native_sound(1, 1, ptr::null_mut(), 24), INVALID);
            assert_eq!(material_native_sound(1, 1, &mut out, 23), INVALID);
            assert_eq!(material_native_sound(1, 1, &mut out, 25), INVALID);
            assert_eq!(material_native_sound(0, 1, &mut out, 24), INVALID);
            assert_eq!(material_native_sound(1, 0, &mut out, 24), INVALID);
            assert_eq!(material_native_sound(1, 1, &mut out, 24), STATE);

            assert_eq!(material_native_seed(ptr::null(), 21), INVALID);
            assert_eq!(material_native_seed(&good_seed, 20), INVALID);
            assert_eq!(material_native_seed(&bad_seed, 21), INVALID);
            assert_eq!(material_native_seed(&good_seed, 21), STATE);
        }
        assert_eq!(out, sentinel);

        let home = Home::start(&[], NOW, Some(false)).unwrap();
        let rev = home.revision;
        let srev = home.sound_revision;

        // Non-native instance rejected with STATE.
        *APP.lock() = Some(Box::new(home));
        unsafe {
            assert_eq!(material_native_sound(rev, srev, &mut out, 24), STATE);
            assert_eq!(material_native_seed(&good_seed, 21), STATE);
        }
        assert_eq!(out, sentinel);

        // Enable factory_home, verify lock contention returns BUSY.
        {
            let mut guard = APP.lock();
            guard.as_mut().unwrap().panel.factory_home = true;
            unsafe {
                assert_eq!(material_native_sound(rev, srev, &mut out, 24), BUSY);
                assert_eq!(material_native_seed(&good_seed, 21), BUSY);
            }
            assert_eq!(out, sentinel);
        }

        // Valid seed succeeds (unfocused -> returns 0) and updates snapshot.
        unsafe {
            assert_eq!(material_native_seed(&good_seed, 21), 0);
        }
        let (nrev, nsrev) = {
            let guard = APP.lock();
            let h = guard.as_ref().unwrap();
            (h.revision, h.sound_revision)
        };
        unsafe {
            assert_eq!(material_native_sound(rev, srev, &mut out, 24), STALE);
            assert_eq!(material_native_sound(nrev, nsrev, &mut out, 24), 0);
        }
        assert_eq!(out.gains, [2; 13]);
        assert_eq!(out.sub_enabled, 1);
    }

    #[test]
    fn native_stage_seed_intent_and_ffi_guards() {
        let _serial = TEST_APP_LOCK.lock().unwrap();
        let _cleanup = ClearApp;
        let sentinel = NativeStage {
            balance: 99,
            fader: 99,
            intent: 99,
            _pad: 99,
        };
        let mut out = sentinel;
        let bad_unready = NativeStageSeed {
            balance: 0,
            fader: 0,
            flags: 0,
            _pad: 0,
        };
        let bad_oor_conflict = NativeStageSeed {
            balance: 16,
            fader: 0,
            flags: STAGE_UI_READY | STAGE_UI_EDITABLE | STAGE_UI_HAS_BALANCE,
            _pad: 0,
        };
        let bad_fad_unavail = NativeStageSeed {
            balance: 0,
            fader: -4,
            flags: STAGE_UI_READY | STAGE_UI_EDITABLE | STAGE_UI_HAS_FADER,
            _pad: 0,
        };
        unsafe {
            assert_eq!(material_native_stage(1, 1, ptr::null_mut(), 4), INVALID);
            assert_eq!(material_native_stage(1, 1, &mut out, 3), INVALID);
            assert_eq!(material_native_stage(0, 1, &mut out, 4), INVALID);
            assert_eq!(material_native_stage(1, 0, &mut out, 4), INVALID);
            assert_eq!(material_native_stage(1, 1, &mut out, 4), STATE);
            assert_eq!(material_native_stage_seed(ptr::null(), 4), INVALID);
            assert_eq!(material_native_stage_seed(&bad_unready, 3), INVALID);
            assert_eq!(material_native_stage_seed(&bad_unready, 4), INVALID);
            assert_eq!(material_native_stage_seed(&bad_oor_conflict, 4), INVALID);
            assert_eq!(material_native_stage_seed(&bad_fad_unavail, 4), INVALID);
        }
        assert_eq!(out, sentinel);

        let mut home = Home::start(&[], NOW, Some(false)).unwrap();
        home.panel.factory_home = true;
        home.acquire().unwrap();

        // Seed Balance-only (Network / RearSub) with live balance = -6, fader unavailable.
        let bal_only = NativeStageSeed {
            balance: -6,
            fader: 0,
            flags: STAGE_UI_READY | STAGE_UI_EDITABLE | STAGE_UI_HAS_BALANCE,
            _pad: 0,
        };
        assert_eq!(seed_stage_home(&mut home, bal_only), Ok(FRAME));
        assert_eq!(home.panel.settings.value("balance"), -6);
        assert_eq!(home.panel.settings.value("fader"), 0);
        assert_eq!(seed_stage_home(&mut home, bal_only), Ok(0));

        // Explicit fader edit is blocked in Balance-only mode (zero stage_intent, fader unchanged).
        home.apply(Act::Menu(crate::menu::Command::Delta("fader", 1)), 0, 0);
        let (r, sr) = (home.revision, home.sound_revision);
        let st = stage_snapshot(&mut home, r, sr).unwrap();
        assert_eq!(st.fader, 0);
        assert_eq!(st.intent, 0);

        // Explicit balance edit records STAGE_INTENT_BALANCE.
        home.apply(Act::Menu(crate::menu::Command::Delta("balance", 1)), 0, 0);
        let (r, sr) = (home.revision, home.sound_revision);
        let st = stage_snapshot(&mut home, r, sr).unwrap();
        assert_eq!(st.balance, -5);
        assert_eq!(st.intent, STAGE_INTENT_BALANCE);

        // Seed Standard + Rear=Full with out-of-range fader (FAD_OOR) & in-range balance (+4).
        let oor_fad = NativeStageSeed {
            balance: 4,
            fader: 0,
            flags: STAGE_UI_READY
                | STAGE_UI_EDITABLE
                | STAGE_UI_FADER_AVAIL
                | STAGE_UI_HAS_BALANCE
                | STAGE_UI_FAD_OOR,
            _pad: 0,
        };
        assert_eq!(seed_stage_home(&mut home, oor_fad), Ok(FRAME));
        assert_eq!(home.panel.settings.value("balance"), 4);
        // Fader delta rejected while FAD_OOR.
        home.apply(Act::Menu(crate::menu::Command::Delta("fader", -1)), 0, 0);
        let (r, sr) = (home.revision, home.sound_revision);
        assert_eq!(stage_snapshot(&mut home, r, sr).unwrap().intent, 0);

        // Explicit Center is allowed, clears OOR flags, and emits STAGE_INTENT_CENTER.
        home.apply(Act::Menu(crate::menu::Command::Tap("center")), 0, 0);
        let (r, sr) = (home.revision, home.sound_revision);
        let st_center = stage_snapshot(&mut home, r, sr).unwrap();
        assert_eq!(st_center.balance, 0);
        assert_eq!(st_center.fader, 0);
        assert_eq!(st_center.intent, STAGE_INTENT_CENTER);
        assert_eq!(home.panel.native_stage & STAGE_UI_FAD_OOR, 0);
        assert_ne!(home.panel.native_stage & STAGE_UI_HAS_FADER, 0);

        // Now fader edit is active and records STAGE_INTENT_FADER.
        home.apply(Act::Menu(crate::menu::Command::Delta("fader", -1)), 0, 0);
        let (r, sr) = (home.revision, home.sound_revision);
        let st_fad = stage_snapshot(&mut home, r, sr).unwrap();
        assert_eq!(st_fad.fader, -1);
        assert_eq!(st_fad.intent, STAGE_INTENT_FADER);

        // Profile reset_audio must NOT emit stage intent.
        home.apply(
            Act::Menu(crate::menu::Command::Confirm("reset_audio")),
            0,
            0,
        );
        let (r, sr) = (home.revision, home.sound_revision);
        let after_reset = stage_snapshot(&mut home, r, sr).unwrap();
        assert_eq!(after_reset.intent, 0);
        assert_eq!(after_reset.fader, st_fad.fader);

        // FFI lock & seed check.
        *APP.lock() = Some(Box::new(home));
        {
            let _guard = APP.lock();
            unsafe {
                assert_eq!(material_native_stage_seed(&bal_only, 4), BUSY);
            }
        }
        unsafe {
            assert_eq!(material_native_stage_seed(&bal_only, 4), FRAME);
            let (r, sr) = {
                let g = APP.lock();
                let h = g.as_ref().unwrap();
                (h.revision, h.sound_revision)
            };
            assert_eq!(material_native_stage(r, sr, &mut out, 4), 0);
        }
        assert_eq!(
            out,
            NativeStage {
                balance: -6,
                fader: st_fad.fader, // A balance-only seed preserves the fader.
                intent: 0,
                _pad: 0,
            }
        );
    }
}
