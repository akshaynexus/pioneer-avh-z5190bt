//! Preference record exchange for `panel/port/avh811/prefs.h`.
//! Included from `panel/src/home/abi.rs` for `#[cfg(any(test, target_os = "none"))]`.
use super::{token, with, Home, INVALID};
use avh_state::prefs::LEN;
use core::{ptr, slice};

/// Apply a stored record, if one was read, and state whether changes are
/// kept. No hardware action follows: the record holds only Material's own
/// appearance, layout, touch and clock choices.
pub(super) fn restore(home: &mut Home, record: Option<&[u8]>, kept: bool) -> i32 {
    let mut changed = home.panel.prefs_kept != kept;
    home.panel.prefs_kept = kept;
    if let Some(record) = record {
        let before = home.panel.settings.clone();
        home.panel.settings.restore_preferences(record);
        changed |= before != home.panel.settings;
    }
    if !changed {
        return 0;
    }
    home.revision = token();
    home.paint()
}

/// Copy the current preference record.
///
/// # Safety
/// `out` must be writable for `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn material_native_prefs(out: *mut u8, len: usize) -> i32 {
    if out.is_null() || len != LEN {
        return INVALID;
    }
    with(|home| {
        let record = home.panel.settings.preferences();
        // SAFETY: the caller provides `LEN` writable bytes for this call.
        unsafe { ptr::copy_nonoverlapping(record.as_ptr(), out, LEN) };
        Ok(0)
    })
}

/// # Safety
/// `record` must be null with zero length, or readable for `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn material_native_prefs_restore(
    record: *const u8,
    len: usize,
    kept: u32,
) -> i32 {
    if kept > 1 || record.is_null() != (len == 0) || (len != 0 && len != LEN) {
        return INVALID;
    }
    // SAFETY: the caller owns the immutable record until return.
    let record = (len != 0).then(|| unsafe { slice::from_raw_parts(record, len) });
    with(|home| Ok(restore(home, record, kept != 0)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::home::FRAME;
    use avh_state::Settings;

    #[test]
    fn a_stored_record_repaints_once_and_sends_nothing() {
        let mut home = Home::start(&[], 900_000, None).unwrap();
        home.panel.factory_home = true;
        home.acquire().unwrap();
        assert!(home.panel.session_only());
        let mut old = Settings::default();
        old.pin("eq");
        old.contrast = true;
        old.mixer.swap_sources(0, 3);
        let record = old.preferences();
        let (revision, sound) = (home.revision, home.sound_revision);

        assert_eq!(restore(&mut home, Some(&record), true), FRAME);
        assert!(home.panel.prefs_kept && !home.panel.session_only());
        assert_eq!(home.panel.settings, old);
        assert_ne!(home.revision, revision);
        assert_eq!(home.sound_revision, sound);
        assert!(home.native_actions.is_empty());
        assert_eq!(restore(&mut home, Some(&record), true), 0);

        // A damaged record leaves the session settings alone.
        let mut damaged = record;
        damaged[20] ^= 1;
        assert_eq!(restore(&mut home, Some(&damaged), true), 0);
        assert_eq!(home.panel.settings, old);
        assert_eq!(restore(&mut home, None, false), FRAME);
        assert!(home.panel.session_only());
    }
}
