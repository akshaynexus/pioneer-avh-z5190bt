//! The loops that touch the most pixels. Each has a portable integer version.
//! The controller also links the assembly in `panel/port/avh811/pixels.S` and
//! uses its NEON loops once [`material_native_simd`] has approved them. Both
//! versions write identical pixels, see `tools/neon-check.sh`.

/// Values of R, B, G and padding in 8.8 fixed point.
pub(crate) type Wide = [u16; 4];

#[cfg(target_os = "none")]
mod arm {
    use core::sync::atomic::{AtomicBool, Ordering};

    core::arch::global_asm!(include_str!("../../port/avh811/pixels.S"), options(raw));

    extern "C" {
        pub fn avh_copy_up(to: *mut u32, from: *const u32, words: usize);
        pub fn avh_copy_down(to: *mut u32, from: *const u32, words: usize);
        fn avh_neon_probe() -> u32;
        pub fn avh_neon_span(to: *mut u32, n: usize, color: *const [i32; 6]);
        pub fn avh_neon_lerp(
            to: *mut u32,
            a: *const super::Wide,
            b: *const super::Wide,
            n: usize,
            f: u32,
        );
        pub fn avh_neon_blend(to: *mut u32, n: usize, rgb: u32, a: u32);
    }

    /// Off until the controller asks. User-mode test callers never do.
    #[export_name = "avh_neon_on"]
    static ON: AtomicBool = AtomicBool::new(false);

    #[inline(always)]
    pub fn on() -> bool {
        ON.load(Ordering::Relaxed)
    }

    /// Check once whether the NEON loops may run here. Returns 1 if so.
    /// # Safety
    /// Call from a privileged controller task, after the kernel has started.
    #[no_mangle]
    pub unsafe extern "C" fn material_native_simd() -> i32 {
        // SAFETY: the caller runs on the 8.11 controller in a privileged mode.
        let ok = unsafe { avh_neon_probe() } == 1;
        ON.store(ok, Ordering::Relaxed);
        i32::from(ok)
    }
}

/// The RGBA buffer as words. Every surface is at least word aligned.
pub(crate) fn words(buf: &mut [u8]) -> &mut [u32] {
    // SAFETY: every bit pattern is a valid u32 and the layouts match.
    let (pre, words, post) = unsafe { buf.align_to_mut::<u32>() };
    assert!(pre.is_empty() && post.is_empty());
    words
}

/// Move `n` pixels inside `px`, like `copy_within`.
pub(crate) fn copy(px: &mut [u32], from: usize, to: usize, n: usize) {
    #[cfg(target_os = "none")]
    {
        assert!(from.max(to) + n <= px.len());
        let base = px.as_mut_ptr();
        // SAFETY: both ranges are in bounds and the direction suits an overlap.
        unsafe {
            if to > from && to < from + n {
                arm::avh_copy_down(base.add(to), base.add(from), n);
            } else {
                arm::avh_copy_up(base.add(to), base.add(from), n);
            }
        }
    }
    #[cfg(not(target_os = "none"))]
    px.copy_within(from..from + n, to);
}

/// Split off the part that a NEON loop handles, if it may run.
#[cfg(target_os = "none")]
fn lanes(n: usize) -> usize {
    if arm::on() {
        n & !7
    } else {
        0
    }
}

/// Fill a horizontal gradient. `color` is 16.16 R, G, B at the first pixel
/// and `step` its change per pixel. Every value must stay within 0..=255.
pub(crate) fn span(dst: &mut [u32], color: [i32; 3], step: [i32; 3]) {
    let [mut r, mut g, mut b] = color.map(|c| (c + 32768) as u32);
    let [dr, dg, db] = step.map(|s| s as u32);
    #[cfg(target_os = "none")]
    let dst = {
        let (head, tail) = dst.split_at_mut(lanes(dst.len()));
        if !head.is_empty() {
            let c = [r, g, b, dr, dg, db].map(|v| v as i32);
            // SAFETY: head is writable and its length is a multiple of 8.
            unsafe { arm::avh_neon_span(head.as_mut_ptr(), head.len(), &c) };
            let n = head.len() as u32;
            r = r.wrapping_add(dr.wrapping_mul(n));
            g = g.wrapping_add(dg.wrapping_mul(n));
            b = b.wrapping_add(db.wrapping_mul(n));
        }
        tail
    };
    // The top byte of each value is zero, so three shifts build a pixel.
    let mut next = || {
        let px = 0xff00_0000 | (b & 0xff_0000) | ((g >> 16) << 8) | (r >> 16);
        r = r.wrapping_add(dr);
        g = g.wrapping_add(dg);
        b = b.wrapping_add(db);
        px
    };
    let (blocks, rest) = dst.as_chunks_mut::<4>();
    for px in blocks {
        *px = [next(), next(), next(), next()];
    }
    for px in rest {
        *px = next();
    }
}

/// Blend two rows, `f` / 256 of the way from `a` to `b`.
pub(crate) fn lerp(dst: &mut [u32], a: &[Wide], b: &[Wide], f: u32) {
    let (a, b) = (&a[..dst.len()], &b[..dst.len()]);
    #[cfg(target_os = "none")]
    let (dst, a, b) = {
        let n = lanes(dst.len());
        let (head, tail) = dst.split_at_mut(n);
        if n != 0 {
            // SAFETY: all three rows have n elements, a multiple of 8.
            unsafe { arm::avh_neon_lerp(head.as_mut_ptr(), a.as_ptr(), b.as_ptr(), n, f) };
        }
        (tail, &a[n..], &b[n..])
    };
    let e = 256 - f;
    for ((px, a), b) in dst.iter_mut().zip(a).zip(b) {
        let mix = |i: usize| u32::from(a[i]) * e + u32::from(b[i]) * f + 32768;
        *px = 0xff00_0000 | (mix(1) & 0xff_0000) | ((mix(2) >> 16) << 8) | (mix(0) >> 16);
    }
}

/// Cover pixels with one translucent color, `a` / 255 opaque. Rounds like
/// `draw::blend_px` and keeps the alpha byte. `rgb` is a pixel word.
pub(crate) fn blend(dst: &mut [u32], rgb: u32, a: u32) {
    debug_assert!(a <= 255);
    #[cfg(target_os = "none")]
    let dst = {
        let (head, tail) = dst.split_at_mut(lanes(dst.len()));
        if !head.is_empty() {
            // SAFETY: head is writable and its length is a multiple of 8.
            unsafe { arm::avh_neon_blend(head.as_mut_ptr(), head.len(), rgb, a) };
        }
        tail
    };
    // Two channels per word. Each 16-bit half stays below 65536.
    const HALVES: u32 = 0x00ff_00ff;
    let inv = 255 - a;
    let rb = (rgb & HALVES) * a + 0x007f_007f;
    let g = ((rgb >> 8) & 255) * a + 127;
    for px in dst {
        let v = *px;
        let x = (v & HALVES) * inv + rb;
        let y = ((v >> 8) & 255) * inv + g;
        let x = ((x + 0x0001_0001 + ((x >> 8) & HALVES)) >> 8) & HALVES;
        let y = (y + 1 + (y >> 8)) & 0xff00;
        *px = (v & 0xff00_0000) | x | y;
    }
}

/// The portable loops under fixed names for `panel/tests/neon_harness.c`.
/// Nothing in the controller refers to them, so its link drops them.
#[cfg(target_os = "none")]
mod reference {
    use super::{blend, lerp, span, Wide};
    use core::slice::{from_raw_parts, from_raw_parts_mut};

    /// # Safety
    /// Like `avh_neon_span`, for any `n`, with NEON switched off.
    #[no_mangle]
    unsafe extern "C" fn avh_scalar_span(to: *mut u32, n: usize, c: *const [i32; 6]) {
        let [r, g, b, dr, dg, db] = unsafe { *c };
        let color = [r, g, b].map(|v| v - 32768);
        span(unsafe { from_raw_parts_mut(to, n) }, color, [dr, dg, db]);
    }
    /// # Safety
    /// Like `avh_neon_lerp`, for any `n`, with NEON switched off.
    #[no_mangle]
    unsafe extern "C" fn avh_scalar_lerp(
        to: *mut u32,
        a: *const Wide,
        b: *const Wide,
        n: usize,
        f: u32,
    ) {
        let row = |p| unsafe { from_raw_parts(p, n) };
        lerp(unsafe { from_raw_parts_mut(to, n) }, row(a), row(b), f);
    }
    /// # Safety
    /// Like `avh_neon_blend`, for any `n`, with NEON switched off.
    #[no_mangle]
    unsafe extern "C" fn avh_scalar_blend(to: *mut u32, n: usize, rgb: u32, a: u32) {
        blend(unsafe { from_raw_parts_mut(to, n) }, rgb, a);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(seed: &mut u32) -> u32 {
        *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        *seed ^ (*seed >> 16)
    }

    #[test]
    fn spans_match_the_per_channel_gradient() {
        let mut seed = 1;
        for n in (0..=40).chain([160]) {
            for _ in 0..40 {
                let from: [i32; 3] =
                    core::array::from_fn(|_| ((noise(&mut seed) & 255) << 16) as i32);
                let to: [i32; 3] =
                    core::array::from_fn(|_| ((noise(&mut seed) & 255) << 16) as i32);
                let step = core::array::from_fn(|c| (to[c] - from[c]) / 160);
                let mut got = vec![0; n];
                span(&mut got, from, step);
                let mut color = from;
                for px in got {
                    let want = color.map(|c| ((c + 32768) >> 16) as u8);
                    assert_eq!(px.to_le_bytes(), [want[0], want[1], want[2], 255]);
                    for c in 0..3 {
                        color[c] += step[c];
                    }
                }
            }
        }
    }

    #[test]
    fn blends_match_every_rounded_channel_value() {
        for a in 0..=255u32 {
            for c in [0, 1, 63, 127, 128, 200, 254, 255u32] {
                let mut px: Vec<u32> = (0..256).map(|v| v * 0x0101_0101).collect();
                let rgb = c | (255 - c) << 8 | (c ^ 85) << 16;
                blend(&mut px, rgb, a);
                for (v, px) in px.into_iter().enumerate() {
                    let mut want = [v as u8; 4];
                    let [r, g, b, _] = rgb.to_le_bytes();
                    super::super::blend_px(&mut want[..3], [r, g, b], a);
                    assert_eq!(px.to_le_bytes(), want, "{v} under {rgb:#x} at {a}");
                }
            }
        }
    }

    #[test]
    fn row_blends_match_bilinear_rounding() {
        let mut seed = 7;
        let mut row = |n| -> Vec<Wide> {
            (0..n)
                .map(|_| core::array::from_fn(|_| (noise(&mut seed) % 65281) as u16))
                .collect()
        };
        for n in [1, 7, 8, 31, 288] {
            let (a, b) = (row(n), row(n));
            for f in 0..256 {
                let mut got = vec![0; n];
                lerp(&mut got, &a, &b, f);
                for (px, (a, b)) in got.into_iter().zip(a.iter().zip(&b)) {
                    let mix = |i: usize| {
                        ((u32::from(a[i]) * (256 - f) + u32::from(b[i]) * f + 32768) >> 16) as u8
                    };
                    assert_eq!(px.to_le_bytes(), [mix(0), mix(2), mix(1), 255]);
                }
            }
        }
    }
}
