//! The artwork record Pioneer 8.11 keeps for its own USB and iPod screens.
//! Little-endian format and byte count at +8 and +12, payload after them.
use super::jpeg;

/// UI event announcing a record for the USB screen (`ui_ws_usb_audio.c`).
pub const USB_EVENT: u32 = 0x10f;
/// UI event announcing a record for the iPod artwork control.
pub const IPOD_EVENT: u32 = 0x1fc;
/// Size of one of the two stock slots.
pub const SLOT: usize = 0x4b010;

/// Decode the record announced by `event` into packed cover blocks.
/// PNG covers and unknown formats return `false`.
pub fn cover(slot: &[u8], event: u32, out: &mut [u8]) -> bool {
    let word = |at: usize| {
        slot.get(at..at + 4)
            .and_then(|b| <[u8; 4]>::try_from(b).ok())
            .map(u32::from_le_bytes)
    };
    let (Some(format), Some(length)) = (word(8), word(12)) else {
        return false;
    };
    let payload = |at: usize| {
        at.checked_add(length as usize)
            .filter(|&end| end <= SLOT)
            .and_then(|end| slot.get(at..end))
            .unwrap_or_default()
    };
    match (event, format) {
        (USB_EVENT, 1) => jpeg::cover(payload(0x10), out),
        (IPOD_EVENT, 4) => jpeg::cover(payload(0x21), out),
        (IPOD_EVENT, 2 | 3) => {
            // Raw RGB565 from iAP: big-endian dimensions ahead of the pixels.
            let side = |at: usize| {
                slot.get(at..at + 2)
                    .and_then(|b| <[u8; 2]>::try_from(b).ok())
                    .map_or(0, |b| usize::from(u16::from_be_bytes(b)))
            };
            let pixels = payload(0x21);
            jpeg::rgb565_cover(pixels, side(0x11), side(0x13), format == 3, out)
        }
        _ => false,
    }
}
