//! Full-panel tests use the real settings catalog and menu, which the
//! standalone sound harness does not include.
use super::native_sound::{
    seed_home, seed_stage_home, snapshot, stage_snapshot, NativeSoundSeed, NativeStageSeed,
    SEED_EQ_ONLY, SEED_HAS_CUTOFF, SEED_HAS_EQ, SEED_HAS_SLOPE, SEED_HAS_SUB_EN,
};
use crate::home::{
    Home, FRAME, INTENT_EQ_BULK, INTENT_SUB_CUTOFF, INTENT_SUB_SLOPE, STAGE_INTENT_BALANCE,
};
use crate::menu::{
    Command, STAGE_UI_EDITABLE, STAGE_UI_FADER_AVAIL, STAGE_UI_FAD_OOR, STAGE_UI_HAS_BALANCE,
    STAGE_UI_HAS_FADER, STAGE_UI_READY,
};
use crate::ui::Act;

const NOW: u32 = 29_974_208;

fn open_native() -> Home {
    let mut home = Home::start(&[], NOW, Some(false)).unwrap();
    home.panel.factory_home = true;
    home.acquire().unwrap();
    home
}

#[test]
fn native_stage_survives_sound_load_and_resets() {
    let live = NativeStageSeed {
        balance: -4,
        fader: 6,
        flags: STAGE_UI_READY
            | STAGE_UI_EDITABLE
            | STAGE_UI_HAS_BALANCE
            | STAGE_UI_FADER_AVAIL
            | STAGE_UI_HAS_FADER,
        _pad: 0,
    };
    for action in ["load_audio", "reset_audio", "reset_all"] {
        let mut h = open_native();
        h.panel.settings.save_sound();
        seed_stage_home(&mut h, live).unwrap();
        h.panel.settings.mixer.change(0, 0, 1);
        h.panel.settings.mixer.set_trim(-6);
        h.apply(Act::Menu(Command::Confirm(action)), 0, 0);
        let (r, sr) = (h.revision, h.sound_revision);
        let stage = stage_snapshot(&mut h, r, sr).unwrap();
        assert_eq!(
            (stage.balance, stage.fader, stage.intent),
            (-4, 6, 0),
            "{action}"
        );
        assert_eq!(h.panel.native_stage, live.flags);
        assert_eq!(h.panel.settings.mixer.gain(0), 0);
        assert_eq!(h.panel.settings.mixer.trim(), 0);
        assert_ne!(h.sound_intent.flags & INTENT_EQ_BULK, 0);
        h.apply(Act::Menu(Command::Delta("balance", 1)), 0, 0);
        assert_eq!(h.panel.settings.value("balance"), -3);
        assert_eq!(h.stage_intent, STAGE_INTENT_BALANCE);

        let locked = NativeStageSeed {
            flags: STAGE_UI_READY | STAGE_UI_HAS_BALANCE | STAGE_UI_FADER_AVAIL | STAGE_UI_FAD_OOR,
            ..live
        };
        seed_stage_home(&mut h, locked).unwrap();
        h.apply(Act::Menu(Command::Confirm(action)), 0, 0);
        assert_eq!(h.panel.native_stage, locked.flags);
        assert_eq!(h.panel.settings.value("balance"), -4);
        assert_eq!(h.stage_intent, 0);
    }
}

// A subwoofer seed with an unlisted slope (e.g. -18 dB/oct) omits SEED_HAS_SLOPE.
const UNLISTED: NativeSoundSeed = NativeSoundSeed {
    gains: [0; 13],
    flags: SEED_HAS_SUB_EN | SEED_HAS_CUTOFF,
    eq_slot: 0,
    sub_enabled: 1,
    cutoff: 5,
    lp_order: 0,
    reversed: 0,
    sub_db: 0,
    observe: 0,
};

fn slope_label(h: &Home) -> alloc::string::String {
    let row = avh_state::catalog::item("lp_order").unwrap();
    h.panel
        .menu_readout(row, h.panel.settings.value("lp_order"))
}

#[test]
fn native_slope_readback_is_scoped_to_subwoofer_and_focus() {
    let mut h = open_native();
    seed_home(&mut h, UNLISTED).unwrap();
    assert_eq!(slope_label(&h), "Unknown or unlisted");
    let supported = NativeSoundSeed {
        flags: UNLISTED.flags | SEED_HAS_SLOPE,
        lp_order: 1,
        ..UNLISTED
    };
    // A real readback of 24 equals the catalog default but must repaint.
    assert_eq!(seed_home(&mut h, supported), Ok(FRAME));
    assert_eq!(slope_label(&h), "24 dB/oct");
    assert_eq!(seed_home(&mut h, supported), Ok(0));
    let eq = NativeSoundSeed {
        flags: SEED_EQ_ONLY | SEED_HAS_EQ,
        gains: [2; 13],
        ..UNLISTED
    };
    assert_eq!(seed_home(&mut h, eq), Ok(FRAME));
    assert_eq!(slope_label(&h), "24 dB/oct");
    assert_eq!(seed_home(&mut h, UNLISTED), Ok(FRAME));
    assert_eq!(slope_label(&h), "Unknown or unlisted");
    assert_eq!(h.sound_intent.flags, 0);
    seed_home(
        &mut h,
        NativeSoundSeed {
            lp_order: 0,
            ..supported
        },
    )
    .unwrap();
    assert_eq!(slope_label(&h), "12 dB/oct");
    h.release(h.focus).unwrap();
    h.acquire().unwrap();
    assert_eq!(slope_label(&h), "Unknown or unlisted");
}

#[test]
fn native_slope_bulk_edits_cannot_replace_unlisted_values() {
    for action in ["load_audio", "reset_audio", "reset_all"] {
        let mut h = open_native();
        h.panel.settings.mixer.set_sub(1);
        h.panel.settings.save_sound();
        // A previous grant can leave a non-default value in storage.
        h.panel.settings.set("lp_order", 0);
        seed_home(&mut h, UNLISTED).unwrap();
        h.panel.settings.mixer.set_cutoff(2);
        h.apply(Act::Menu(Command::Confirm(action)), 0, 0);
        let (r, sr) = (h.revision, h.sound_revision);
        let snap = snapshot(&mut h, r, sr).unwrap();
        assert_eq!(snap.lp_order, 0, "{action}");
        assert_eq!(snap.intent & INTENT_SUB_SLOPE, 0);
        assert_ne!(snap.intent & INTENT_SUB_CUTOFF, 0);
        assert_eq!(snap.cutoff, 5);
        assert_eq!(slope_label(&h), "Unknown or unlisted");
    }
}

#[test]
fn native_profile_applies_slope_only_when_both_values_are_known() {
    let mut h = open_native();
    seed_home(&mut h, UNLISTED).unwrap();
    h.apply(Act::Menu(Command::Tap("save_audio")), 0, 0);
    let mut supported = NativeSoundSeed {
        flags: SEED_HAS_SLOPE,
        ..UNLISTED
    };
    seed_home(&mut h, supported).unwrap();
    h.panel.settings.mixer.set_cutoff(2);
    h.apply(Act::Menu(Command::Confirm("load_audio")), 0, 0);
    assert_eq!(slope_label(&h), "12 dB/oct");
    assert_eq!(h.sound_intent.flags & INTENT_SUB_SLOPE, 0);

    // Replacing the session copy after readback allows a supported slope to load.
    h.apply(Act::Menu(Command::Confirm("save_audio")), 0, 0);
    supported.lp_order = 1;
    seed_home(&mut h, supported).unwrap();
    h.apply(Act::Menu(Command::Confirm("load_audio")), 0, 0);
    assert_eq!(slope_label(&h), "12 dB/oct");
    assert_ne!(h.sound_intent.flags & INTENT_SUB_SLOPE, 0);
}
