//! Decode a receiver artwork record without allocating a second surface.
use super::{with, INVALID, STALE, STATE};
use crate::artwork::{record, Cover, BYTES};

/// Publish a stock cover for the current USB track. Missing, unsupported,
/// changing or invalid records clear any previous cover for that track.
///
/// # Safety
/// A nonempty slot must be readable for `len` bytes during this call, outside
/// the private arena. The caller has exclusive access to the drawing surface.
#[no_mangle]
pub unsafe extern "C" fn material_native_cover(
    focus: u32,
    session: u32,
    item: u32,
    slot: *const u8,
    len: usize,
    event: u32,
) -> i32 {
    if len > record::SLOT || (slot.is_null() && len != 0) {
        return INVALID;
    }
    with(|home| {
        home.require(focus)?;
        let n = home.panel.now.ok_or(STALE)?;
        if n.session != session
            || home.session != session
            || n.item != item
            || n.state == 0
            || n.source != 4
            || home.panel.disc_view
        {
            return Err(STALE);
        }
        if len == 0 {
            return if home.panel.cover.is_some() {
                home.cover(focus, session, item, &[])
            } else {
                Ok(0)
            };
        }
        // This is our private, idle RGBA surface, never a stock display slot.
        // Reuse it for a stable snapshot and the block output. Every path
        // after the first write below must repaint the entire surface.
        home.forget_pixels();
        let frame = home.frame.as_mut().ok_or(STATE)?.p.pixels.data_mut();
        if frame.len() < len + BYTES {
            return Err(STATE);
        }
        let (snapshot, rest) = frame.split_at_mut(len);
        let blocks = &mut rest[..BYTES];
        // The provider can reuse its slot. Do not form a Rust slice over it.
        // SAFETY: each byte is within the caller's readable range.
        let read = |i| unsafe { core::ptr::read_volatile(slot.add(i)) };
        for (i, byte) in snapshot.iter_mut().enumerate() {
            *byte = read(i);
        }
        home.panel.cover = None;
        if record::cover(snapshot, event, blocks)
            && snapshot.iter().enumerate().all(|(i, &v)| v == read(i))
        {
            home.panel.cover = Cover::from_blocks(&n, blocks);
        }
        Ok(home.paint_cover(true))
    })
}
