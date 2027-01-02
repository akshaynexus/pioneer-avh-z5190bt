//! Show the Bluetooth cover art that the Linux side sends in chunks.
use super::{with, Home, Reply, INVALID, STALE, STATE};
use crate::artwork::{chunks::CHUNK, jpeg, Cover, BYTES};

/// With `data`, store one chunk of image `generation`. With a null `data`,
/// show that image on the current Bluetooth track.
///
/// # Safety
/// A nonnull `data` must be readable for [`CHUNK`] bytes during this call,
/// outside the private arena. The caller has exclusive access to the drawing
/// surface.
#[no_mangle]
pub unsafe extern "C" fn material_bt_art(
    focus: u32,
    session: u32,
    item: u32,
    generation: u32,
    total: u32,
    index: u32,
    data: *const u8,
) -> i32 {
    with(|home| {
        home.require(focus)?;
        let generation = u16::try_from(generation).map_err(|_| INVALID)?;
        if !data.is_null() {
            let mut copy = [0; CHUNK];
            // SAFETY: the caller keeps CHUNK bytes readable for this call.
            unsafe { core::ptr::copy_nonoverlapping(data, copy.as_mut_ptr(), CHUNK) };
            return if home
                .bt_art
                .push(generation, total as usize, index as usize, &copy)
            {
                Ok(0)
            } else {
                Err(INVALID)
            };
        }
        home.bt_art_show(session, item, generation)
    })
}

impl Home {
    /// Show the complete image `generation` if `item` is still the Bluetooth
    /// track on screen.
    pub(in crate::home) fn bt_art_show(
        &mut self,
        session: u32,
        item: u32,
        generation: u16,
    ) -> Reply<i32> {
        let n = self.panel.now.ok_or(STALE)?;
        if n.session != session
            || self.session != session
            || n.item != item
            || n.state == 0
            || n.source != 2
            || self.panel.disc_view
        {
            return Err(STALE);
        }
        if self.bt_art.image(generation).is_none() {
            return Err(STALE);
        }
        // Decode into our private, idle surface, then repaint all of it.
        self.forget_pixels();
        let image = self.bt_art.image(generation).ok_or(STALE)?;
        let frame = self.frame.as_mut().ok_or(STATE)?.p.pixels.data_mut();
        let blocks = frame.get_mut(..BYTES).ok_or(STATE)?;
        self.panel.cover = None;
        if jpeg::cover(image, blocks) {
            self.panel.cover = Cover::from_blocks(&n, blocks);
        }
        Ok(self.paint_cover(true))
    }
}
