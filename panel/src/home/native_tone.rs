//! Session-only stock tone readback for the cooperative receiver controller.
use super::{token, with, Home, Reply, INVALID, STALE, STATE};
use crate::home::BLOCK_STAGE;
use core::mem::size_of;

const FIELDS: [&str; 4] = ["boost", "loudness", "leveler", "retriever"];
const ALL: u8 = 0x0f;
const _: () = assert!(ALL & BLOCK_STAGE == 0);

/// Wire order matches struct avh_tone. An unavailable field has value zero.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NativeTone {
    pub boost: u8,
    pub loudness: u8,
    pub leveler: u8,
    pub retriever: u8,
    pub valid: u8,
    pub editable: u8,
    pub intent: u8,
    pub reserved: u8,
}
const _: () = assert!(size_of::<NativeTone>() == 8);

impl NativeTone {
    fn values(self) -> [u8; 4] {
        [self.boost, self.loudness, self.leveler, self.retriever]
    }

    fn valid_seed(self) -> bool {
        self.valid & !ALL == 0
            && self.editable & !self.valid == 0
            && self.intent == 0
            && self.reserved == 0
            && self.values().into_iter().enumerate().all(|(i, value)| {
                value <= [6, 3, 2, 2][i] && (value == 0 || self.valid & (1 << i) != 0)
            })
    }
}

fn snapshot(home: &Home, revision: u32, sound_revision: u32) -> Reply<NativeTone> {
    if !home.panel.factory_home || home.focus == 0 {
        return Err(STATE);
    }
    if revision != home.revision || sound_revision != home.sound_revision {
        return Err(STALE);
    }
    let valid = home.panel.native_tone_valid;
    let editable = home.panel.native_tone_editable & valid;
    let mut values = [0; 4];
    for (i, id) in FIELDS.iter().enumerate() {
        if valid & (1 << i) != 0 {
            values[i] = home.panel.settings.value(id) as u8;
        }
    }
    let [boost, loudness, leveler, retriever] = values;
    Ok(NativeTone {
        boost,
        loudness,
        leveler,
        retriever,
        valid,
        editable,
        // Sound and stage readbacks can advance the revision outside apply().
        intent: if home.tone_edit_revision == sound_revision {
            home.tone_intent & editable
        } else {
            0
        },
        reserved: 0,
    })
}

fn seed_home(home: &mut Home, seed: NativeTone) -> Reply<i32> {
    if !home.panel.factory_home || home.focus == 0 {
        return Err(STATE);
    }
    if home.pressed.is_some() || home.touch.preview().is_some() {
        // Keep the hit map stable. Even a later unlock before UP must not
        // restore eligibility to this contact. The owner retries at idle.
        home.blocked_sound_edits |= home.panel.native_tone_editable & !seed.editable;
        // Task 31 reports loss of the common gate with an empty held seed.
        // Stage can be editable even when no tone fields were available.
        if seed.editable == 0 {
            home.blocked_sound_edits |= BLOCK_STAGE;
        }
        return Err(STATE);
    }
    home.tone_intent = 0;
    let panel = &mut home.panel;
    let mut changed =
        panel.native_tone_valid != seed.valid || panel.native_tone_editable != seed.editable;
    for (i, (id, value)) in FIELDS.iter().zip(seed.values()).enumerate() {
        if seed.valid & (1 << i) != 0 && panel.settings.value(id) != i16::from(value) {
            panel.settings.set(id, i16::from(value));
            changed = true;
        }
    }
    if !changed {
        return Ok(0);
    }
    panel.native_tone_valid = seed.valid;
    panel.native_tone_editable = seed.editable;
    home.revision = token();
    home.sound_revision = token();
    Ok(home.paint())
}

/// Read a consistent snapshot. Errors leave the caller's buffer untouched.
///
/// # Safety
/// The controller supplies an exclusive, writable eight-byte destination.
#[no_mangle]
pub unsafe extern "C" fn material_native_tone(
    revision: u32,
    sound_revision: u32,
    dst: *mut NativeTone,
    bytes: usize,
) -> i32 {
    if dst.is_null() || bytes != size_of::<NativeTone>() || revision == 0 || sound_revision == 0 {
        return INVALID;
    }
    with(|home| {
        let tone = snapshot(home, revision, sound_revision)?;
        // SAFETY: NativeTone is byte-aligned and the owner supplies eight writable bytes.
        unsafe { dst.write(tone) };
        Ok(0)
    })
}

/// Import normalized readback without generating outgoing commands.
///
/// # Safety
/// The controller supplies eight initialized, readable bytes for the call.
#[no_mangle]
pub unsafe extern "C" fn material_native_tone_seed(src: *const NativeTone, bytes: usize) -> i32 {
    if src.is_null() || bytes != size_of::<NativeTone>() {
        return INVALID;
    }
    // SAFETY: NativeTone is byte-aligned and every byte pattern can be read.
    let seed = unsafe { src.read() };
    if !seed.valid_seed() {
        return INVALID;
    }
    with(|home| seed_home(home, seed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        home::{Input, FRAME, SOUND},
        menu::{Command, View},
        ui::Act,
    };
    use core::ptr;

    const LIVE: NativeTone = NativeTone {
        boost: 0,
        loudness: 0,
        leveler: 0,
        retriever: 0,
        valid: ALL,
        editable: ALL,
        intent: 0,
        reserved: 0,
    };

    fn opened() -> Home {
        let mut home = Home::start(&[], 29_974_208, None).unwrap();
        home.panel.factory_home = true;
        home.acquire().unwrap();
        home.input(home.focus, Input::Settings, 0).unwrap();
        home.apply(Act::Menu(Command::Open(View::Leaf("tone"))), 0, 0);
        home
    }

    fn read(home: &Home) -> NativeTone {
        snapshot(home, home.revision, home.sound_revision).unwrap()
    }

    #[test]
    fn tone_wire_guards() {
        let max = NativeTone {
            boost: 6,
            loudness: 3,
            leveler: 2,
            retriever: 2,
            ..LIVE
        };
        assert!(max.valid_seed());
        assert!(NativeTone::default().valid_seed());
        // Invalid arguments fail before taking the shared application lock.
        let mut out = max;
        unsafe {
            assert_eq!(material_native_tone(1, 1, ptr::null_mut(), 8), INVALID);
            assert_eq!(material_native_tone(1, 1, &mut out, 7), INVALID);
            assert_eq!(material_native_tone(0, 1, &mut out, 8), INVALID);
            assert_eq!(material_native_tone(1, 0, &mut out, 8), INVALID);
            assert_eq!(material_native_tone_seed(ptr::null(), 8), INVALID);
            assert_eq!(material_native_tone_seed(&max, 9), INVALID);
            for bad in [
                NativeTone { boost: 7, ..LIVE },
                NativeTone {
                    loudness: 4,
                    ..LIVE
                },
                NativeTone { leveler: 3, ..LIVE },
                NativeTone {
                    retriever: 3,
                    ..LIVE
                },
                NativeTone {
                    valid: 16,
                    editable: 0,
                    ..LIVE
                },
                NativeTone { valid: 7, ..LIVE },
                NativeTone {
                    valid: 7,
                    editable: 0,
                    ..max
                },
                NativeTone { intent: 1, ..LIVE },
                NativeTone {
                    reserved: 1,
                    ..LIVE
                },
            ] {
                assert_eq!(material_native_tone_seed(&bad, 8), INVALID);
            }
        }
        assert_eq!(out, max);
    }

    #[test]
    fn tone_partial_readback_is_silent_and_focus_scoped() {
        let mut home = opened();
        assert_eq!(read(&home), NativeTone::default());
        let (rev, sr) = (home.revision, home.sound_revision);
        let full = NativeTone {
            boost: 3,
            loudness: 2,
            leveler: 1,
            retriever: 2,
            ..LIVE
        };
        assert_eq!(seed_home(&mut home, full), Ok(FRAME));
        assert_eq!(snapshot(&home, rev, home.sound_revision), Err(STALE));
        assert_eq!(snapshot(&home, home.revision, sr), Err(STALE));
        assert_eq!(read(&home), full);
        let rev = home.sound_revision;
        assert_eq!(seed_home(&mut home, full), Ok(0));
        assert_eq!(home.sound_revision, rev);
        let partial = NativeTone {
            valid: 5,
            editable: 4,
            boost: 4,
            leveler: 1,
            ..LIVE
        };
        assert_eq!(seed_home(&mut home, partial), Ok(FRAME));
        assert_eq!(read(&home), partial);
        assert_eq!(home.panel.settings.value("loudness"), 2);
        assert_eq!(home.panel.settings.value("retriever"), 2);
        for cmd in [Command::Delta("boost", 1), Command::Choose("loudness", 1)] {
            assert_eq!(home.apply(Act::Menu(cmd), 0, 0) & SOUND, 0);
            assert_eq!(read(&home), partial);
        }
        home.release(home.focus).unwrap();
        assert_eq!(seed_home(&mut home, full), Err(STATE));
        assert_eq!(
            snapshot(&home, home.revision, home.sound_revision),
            Err(STATE)
        );
        home.acquire().unwrap();
        assert_eq!(read(&home), NativeTone::default());
        home.panel.factory_home = false;
        assert_eq!(seed_home(&mut home, full), Err(STATE));
        assert_eq!(
            snapshot(&home, home.revision, home.sound_revision),
            Err(STATE)
        );
    }

    #[test]
    fn tone_intent_only_for_the_changed_control_and_its_revision() {
        let mut home = opened();
        seed_home(&mut home, LIVE).unwrap();
        for (id, bit, value) in [("loudness", 2, 3), ("leveler", 4, 1), ("retriever", 8, 2)] {
            for expected in [bit, 0] {
                home.apply(Act::Menu(Command::Tap(id)), 0, 0);
                assert_eq!(read(&home).intent, 0);
                let flags = home.apply(Act::Menu(Command::Choose(id, value)), 0, 0);
                assert_eq!(flags & SOUND != 0, expected != 0);
                assert_eq!(read(&home).intent, expected);
            }
        }
        home.apply(Act::Menu(Command::Delta("boost", 1)), 0, 0);
        assert_eq!(read(&home).intent, 1);
        home.sound_revision = token();
        assert_eq!(read(&home).intent, 0);
        home.apply(Act::Menu(Command::Slide("boost")), 672, 0);
        assert_eq!((read(&home).boost, read(&home).intent), (6, 1));
        let echoed = NativeTone {
            intent: 0,
            ..read(&home)
        };
        assert_eq!(seed_home(&mut home, echoed), Ok(0));
        assert_eq!(read(&home), echoed);
        for act in [
            Act::Menu(Command::Delta("boost", 1)),
            Act::Menu(Command::Delta("preamp", -1)),
            Act::Preset(1),
            Act::Undo,
            Act::Flat,
            Act::Menu(Command::Confirm("load_audio")),
            Act::Menu(Command::Confirm("reset_audio")),
            Act::Menu(Command::Confirm("reset_all")),
        ] {
            home.apply(act, 0, 0);
            assert_eq!(read(&home).intent, 0, "{act:?}");
        }
    }

    #[test]
    fn stage_lock_without_tone_fields_precedes_all_local_edits() {
        use super::super::native_sound::{seed_stage_home, NativeStageSeed};
        use crate::menu::{
            STAGE_UI_EDITABLE, STAGE_UI_FADER_AVAIL, STAGE_UI_HAS_BALANCE, STAGE_UI_HAS_FADER,
            STAGE_UI_READY,
        };
        let mut home = opened();
        let focus = home.focus;
        assert_eq!(read(&home).editable, 0);
        home.apply(Act::Menu(Command::Open(View::Leaf("stage"))), 0, 0);
        home.panel.settings.set("seat", 1);
        home.panel.settings.set("space", 2);
        let live = NativeStageSeed {
            balance: -4,
            fader: 6,
            flags: STAGE_UI_READY
                | STAGE_UI_EDITABLE
                | STAGE_UI_FADER_AVAIL
                | STAGE_UI_HAS_BALANCE
                | STAGE_UI_HAS_FADER,
            _pad: 0,
        };
        seed_stage_home(&mut home, live).unwrap();
        let before = home.panel.settings.clone();
        let revisions = (home.revision, home.sound_revision);
        let point = |h: &Home, cmd| {
            let (x, y) = h.frame.as_ref().unwrap().center(Act::Menu(cmd)).unwrap();
            (x as u16, y as u16)
        };
        for cmd in [
            Command::Delta("balance", 1),
            Command::Slide("balance"),
            Command::Delta("fader", -1),
            Command::Slide("fader"),
            Command::Tap("center"),
        ] {
            let (x, y) = point(&home, cmd);
            home.input(focus, Input::Down(x, y), 100).unwrap();
            assert_eq!(seed_home(&mut home, NativeTone::default()), Err(STATE));
            assert_eq!(seed_home(&mut home, LIVE), Err(STATE));
            assert_eq!(home.blocked_sound_edits, BLOCK_STAGE);
            assert_eq!(home.input(focus, Input::Up(x, y), 160).unwrap() & SOUND, 0);
            assert_eq!(home.blocked_sound_edits, 0);
            assert!(home.panel.settings == before, "blocked {cmd:?}");
            assert_eq!((home.revision, home.sound_revision), revisions);
            assert_eq!(home.stage_intent, 0);
            assert_eq!(home.panel.native_stage, live.flags);
        }
        let (x, y) = point(&home, Command::Delta("balance", 1));
        home.input(focus, Input::Down(x, y), 200).unwrap();
        assert_eq!(seed_home(&mut home, NativeTone::default()), Err(STATE));
        home.input(focus, Input::Cancel, 220).unwrap();
        assert_eq!(home.blocked_sound_edits, 0);
        home.input(focus, Input::Down(x, y), 300).unwrap();
        home.input(focus, Input::Up(x, y), 360).unwrap();
        assert_eq!(home.panel.settings.value("balance"), -3);

        // Center must still reset both axes and local effects on a fresh tap.
        let (x, y) = point(&home, Command::Tap("center"));
        home.input(focus, Input::Down(x, y), 400).unwrap();
        home.input(focus, Input::Up(x, y), 460).unwrap();
        for id in ["balance", "fader", "seat", "space"] {
            assert_eq!(home.panel.settings.value(id), 0);
        }

        let (x, y) = point(&home, Command::Tap("seat"));
        home.input(focus, Input::Down(x, y), 500).unwrap();
        assert_eq!(seed_home(&mut home, NativeTone::default()), Err(STATE));
        home.input(focus, Input::Up(x, y), 560).unwrap();
        assert_eq!(home.panel.menu.current(), Some(View::Choices("seat")));
    }

    #[test]
    fn tone_lock_then_unlock_does_not_revive_a_press() {
        let mut home = opened();
        seed_home(&mut home, LIVE).unwrap();
        let focus = home.focus;
        for act in [
            Act::Menu(Command::Slide("boost")),
            Act::Menu(Command::Choose("loudness", 2)),
        ] {
            if matches!(act, Act::Menu(Command::Choose(..))) {
                home.apply(Act::Menu(Command::Tap("loudness")), 0, 0);
            }
            let (x, y) = home.frame.as_ref().unwrap().center(act).unwrap();
            let (x, y) = (x as u16, y as u16);
            home.input(focus, Input::Down(x, y), 100).unwrap();
            assert_eq!(
                seed_home(
                    &mut home,
                    NativeTone {
                        editable: 0,
                        ..LIVE
                    }
                ),
                Err(STATE)
            );
            assert_eq!(seed_home(&mut home, LIVE), Err(STATE));
            assert_eq!(home.input(focus, Input::Up(x, y), 120).unwrap() & SOUND, 0);
            assert_eq!(read(&home), LIVE);
            assert!(home.touch.preview().is_none());
        }
        // A new contact after the lock has cleared is allowed.
        let (x, y) = home
            .frame
            .as_ref()
            .unwrap()
            .center(Act::Menu(Command::Choose("loudness", 2)))
            .unwrap();
        home.input(focus, Input::Down(x as u16, y as u16), 500)
            .unwrap();
        home.input(focus, Input::Up(x as u16, y as u16), 550)
            .unwrap();
        assert_eq!((read(&home).loudness, read(&home).intent), (2, 2));
    }
}
