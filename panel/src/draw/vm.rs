//! Synchronous SDL board raster device. The guest owns layout, input, hit
//! testing, animation state, colors and the only RGBA surface. The emulator
//! executes the same Rust pixel loops against that surface at host speed.
//! Requests are fixed-width integers. No host pointer enters guest memory.
use super::*;

pub(super) const BLOCK: i32 = 1;
pub(super) const DOT: i32 = 2;
pub(super) const TEXT: i32 = 3;
pub(super) const RIPPLE: i32 = 4;
pub(super) const LAYER: i32 = 5;
pub(super) const CURVE: i32 = 6;
pub(super) const SHIFT: i32 = 7;

#[cfg(target_os = "none")]
pub(super) fn send(op: i32, area: Area, color: Ink, args: [i32; 4], text: &str) -> bool {
    extern "C" {
        fn avh_vm_draw(command: *const i32);
    }
    if text.len() > 1024 {
        return false;
    }
    let Area(x, y, w, h) = area;
    let cmd = [
        op,
        x,
        y,
        w,
        h,
        color as i32,
        args[0],
        args[1],
        args[2],
        args[3],
        text.as_ptr() as i32,
        text.len() as i32,
    ];
    // SAFETY: the board consumes the command and text before returning.
    unsafe { avh_vm_draw(cmd.as_ptr()) };
    true
}

#[cfg(not(target_os = "none"))]
impl Surface for &mut [u8] {
    fn data_mut(&mut self) -> &mut [u8] {
        self
    }
}

/// # Safety
/// The synchronous VM callback owns one complete, exclusive 840x480 RGBA
/// plane and supplies a separate 12-word packet and 1024-byte text buffer.
#[cfg(not(target_os = "none"))]
#[no_mangle]
pub unsafe extern "C" fn avh_vm_raster(
    pixels: *mut u8,
    cmd: *const [i32; 12],
    data: *const [u8; 1024],
) -> i32 {
    // SAFETY: fixed-size disjoint buffers supplied by the emulator.
    let buf = unsafe { core::slice::from_raw_parts_mut(pixels, 840 * 480 * 4) };
    let [op, x, y, w, h, c, a, b, d, e, _, len] = unsafe { *cmd };
    if ![x, y, w, h, a, b, d, e]
        .iter()
        .all(|v| (-4096..=4096).contains(v))
        || !(0..=1024).contains(&len)
    {
        return -1;
    }
    let mut p = Canvas {
        pixels: buf,
        fonts: [font(0), font(1), font(2)],
        t: Theme::new(true, false),
        bottom: H as i32,
    };
    let r = Area(x, y, w, h);
    let c = c as Ink;
    match op {
        BLOCK => p.block(r, a, c),
        DOT if (0..=4096).contains(&a) => p.dot(x, y, a as f32 / 16., c),
        TEXT if (1..=128).contains(&a) && (0..=2).contains(&b) && w > 0 && h > 0 => {
            // SAFETY: length was bounded before indexing the host buffer.
            let bytes = unsafe { &*data };
            let Ok(label) = core::str::from_utf8(&bytes[..len as usize]) else {
                return -1;
            };
            p.paint_text(r, label, a, c, b as usize, d != 0);
        }
        RIPPLE if (0..=255).contains(&e) => p.ripple(r, (h / 2).min(24), (a, b), d, c, e as u32),
        LAYER if (0..=255).contains(&b) && (0..=255).contains(&d) => {
            p.state_layer(r, a, c, b as u32, d as u32)
        }
        CURVE
            if (0..840).contains(&x)
                && (x..840).contains(&w)
                && ((a == 0 && b == 0) || (a >= x && a < b && b <= w + 1))
                && (0..480).contains(&y)
                && (0..480).contains(&h) =>
        {
            p.t.key = c;
            p.response_in(&[(x, y), (w, h)], if b == 0 { x..w + 1 } else { a..b });
        }
        SHIFT if (0..840).contains(&w) && (w..=840).contains(&h) => {
            p.shift_content(x, y, c, w as usize, h as usize);
        }
        _ => return -1,
    }
    0
}

#[cfg(all(test, not(target_os = "none")))]
#[test]
fn vm_packets_match_software_pixels_and_reject_invalid_text() {
    let theme = Theme::new(true, false);
    let mut expected = Canvas::new(theme);
    let mut actual = vec![0; 840 * 480 * 4];
    let mut text = [0u8; 1024];
    text[..4].copy_from_slice(b"Gain");
    let key = theme.key as i32;
    let mut send = |cmd: [i32; 12]| {
        // SAFETY: all three buffers live through this call and are disjoint.
        unsafe { avh_vm_raster(actual.as_mut_ptr(), &cmd, &text) }
    };
    assert_eq!(
        send([BLOCK, 0, 0, 840, 480, theme.canvas as i32, 0, 0, 0, 0, 0, 0]),
        0
    );
    expected.dot(128, 141, 18., theme.key);
    assert_eq!(send([DOT, 128, 141, 0, 0, key, 288, 0, 0, 0, 0, 0]), 0);
    expected.response(&[(128, 141), (182, 95)]);
    assert_eq!(send([CURVE, 128, 141, 182, 95, key, 0, 0, 0, 0, 0, 0]), 0);
    expected.response_in(&[(182, 95), (236, 141)], 199..215);
    assert_eq!(
        send([CURVE, 182, 95, 236, 141, key, 199, 215, 0, 0, 0, 0]),
        0
    );
    assert_eq!(
        send([CURVE, 182, 95, 236, 141, key, 215, 199, 0, 0, 0, 0]),
        -1
    );
    let r = Area(200, 320, 116, 48);
    expected.text(r, "Gain", 19, theme.key, false, true);
    assert_eq!(send([TEXT, 200, 320, 116, 48, key, 19, 0, 1, 0, 0, 4]), 0);
    expected.ripple(r, 24, (212, 333), 26, theme.key, 40);
    assert_eq!(
        send([RIPPLE, 200, 320, 116, 48, key, 212, 333, 26, 40, 0, 0]),
        0
    );
    expected.state_layer(r, 16, theme.key, 36, 120);
    assert_eq!(
        send([LAYER, 200, 320, 116, 48, key, 16, 36, 120, 0, 0, 0]),
        0
    );
    expected.shift_content(-14, 0, theme.canvas, 96, 820);
    assert_eq!(
        send([
            SHIFT,
            -14,
            0,
            96,
            820,
            theme.canvas as i32,
            0,
            0,
            0,
            0,
            0,
            0
        ]),
        0
    );
    assert_eq!(send([TEXT, 0, 0, 40, 40, key, 14, 0, 0, 0, 0, 1025]), -1);
    assert_eq!(send([TEXT, 0, 0, 40, 40, key, 14, 3, 0, 0, 0, 4]), -1);
    assert!(expected.pixels.data() == actual);
}
