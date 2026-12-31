//! Material Design 3 motion curves and lightweight transient animation state.
//! Zero heap allocations, zero soft-float transcendentals, and zero idle CPU
//! when settled. All easing tables are exact 33-point Q12 samples of M3
//! cubic-bezier tokens.

use crate::draw::Area;

/// Material Design 3 Emphasized Decelerate: `cubic-bezier(0.05, 0.7, 0.1, 1.0)`.
/// Snappy takeoff with a soft, prolonged settle for entering content & pills.
const EMPH_DECEL: [u16; 33] = [
    0, 1370, 2063, 2480, 2768, 2984, 3154, 3292, 3406, 3502, 3584, 3655, 3716, 3769, 3816, 3856,
    3892, 3924, 3951, 3976, 3997, 4015, 4032, 4045, 4057, 4067, 4075, 4082, 4087, 4091, 4094, 4095,
    4096,
];

/// Material Design 3 Emphasized Standard: `cubic-bezier(0.2, 0.0, 0.0, 1.0)`.
/// Expressive acceleration and soft settle for switches and state morphs.
const EMPH_STD: [u16; 33] = [
    0, 40, 199, 547, 1047, 1525, 1914, 2229, 2487, 2704, 2889, 3048, 3187, 3309, 3417, 3512, 3596,
    3670, 3736, 3795, 3846, 3892, 3931, 3966, 3996, 4021, 4042, 4059, 4073, 4083, 4090, 4095, 4096,
];

pub const NAV_MS: u32 = 240;
pub const PAGE_MS: u32 = 220;
const SETTINGS_MS: u32 = 245;
pub const RIPPLE_MS: u32 = 200;
pub const SWITCH_MS: u32 = 180;
pub const FOCUS_MS: u32 = 320;

/// Sample a 33-point Q12 LUT for `elapsed` in `0..=duration`, returning `0..=4096`.
#[inline]
fn sample_lut(lut: &[u16; 33], elapsed: u32, duration: u32) -> u32 {
    if duration == 0 || elapsed >= duration {
        return 4096;
    }
    // Map elapsed/duration into 0..(32 << 8) for exact linear interpolation.
    let scaled = ((u64::from(elapsed) * (32u64 << 8)) / u64::from(duration)) as u32;
    let idx = (scaled >> 8).min(31) as usize;
    let frac = scaled & 0xff;
    let a = u32::from(lut[idx]);
    let b = u32::from(lut[idx + 1]);
    a + (((b - a) * frac + 128) >> 8)
}

#[inline]
pub fn emphasized_decel(elapsed: u32, duration: u32) -> u32 {
    sample_lut(&EMPH_DECEL, elapsed, duration)
}

#[inline]
pub fn emphasized_std(elapsed: u32, duration: u32) -> u32 {
    sample_lut(&EMPH_STD, elapsed, duration)
}

/// Pure-value M3 animation state held inside `Panel` (never serialized).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Motion {
    pub now_ms: u32,
    pub nav_from: u8,
    pub nav_to: u8,
    pub nav_start: u32,
    pub nav_active: bool,
    pub page_dx: i16,
    pub page_dy: i16,
    pub page_start: u32,
    pub page_active: bool,
    pub settings_active: bool,
    pub ripple_area: Area,
    pub ripple_x: i16,
    pub ripple_y: i16,
    pub ripple_start: u32,
    pub ripple_active: bool,
    pub switch_x: i16,
    pub switch_y: i16,
    pub switch_to_on: bool,
    pub switch_start: u32,
    pub switch_active: bool,
    pub cover_radius: u8,
    cover_start: Option<u32>,
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            now_ms: 0,
            nav_from: 0,
            nav_to: 0,
            nav_start: 0,
            nav_active: false,
            page_dx: 0,
            page_dy: 0,
            page_start: 0,
            page_active: false,
            settings_active: false,
            ripple_area: Area(0, 0, 0, 0),
            ripple_x: 0,
            ripple_y: 0,
            ripple_start: 0,
            ripple_active: false,
            switch_x: -1,
            switch_y: -1,
            switch_to_on: false,
            switch_start: 0,
            switch_active: false,
            cover_radius: 0,
            cover_start: None,
        }
    }
}

impl Motion {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn is_active(&self) -> bool {
        self.nav_active
            || self.page_active
            || self.ripple_active
            || self.switch_active
            || self.cover_radius != 0
    }

    // Cover callbacks don't carry the board clock. Start on the next refresh.
    pub fn focus_cover(&mut self) {
        self.cover_start = None;
        self.cover_radius = 7;
    }

    pub fn start_nav(&mut self, from: u8, to: u8, now_ms: u32) {
        self.now_ms = now_ms;
        if from == to {
            return;
        }
        self.nav_from = from.min(4);
        self.nav_to = to.min(4);
        self.nav_start = now_ms;
        self.nav_active = true;
        self.start_page_slide(0, if to > from { 24 } else { -24 }, now_ms);
        self.ripple_active = false;
        self.switch_active = false;
    }

    pub fn start_page_slide(&mut self, dx: i16, dy: i16, now_ms: u32) {
        self.settings_active = false;
        self.now_ms = now_ms;
        self.page_dx = dx;
        self.page_dy = dy;
        self.page_start = now_ms;
        self.page_active = dx != 0 || dy != 0;
    }

    /// Shared horizontal axis for descending into a setting and returning.
    /// The header leads the rows. Keep the rail and their touch targets fixed.
    pub fn start_settings(&mut self, back: bool, now_ms: u32) {
        self.reset();
        self.start_page_slide(if back { -36 } else { 36 }, 0, now_ms);
        self.settings_active = true;
    }

    fn page_duration(&self) -> u32 {
        if self.settings_active {
            SETTINGS_MS
        } else {
            PAGE_MS
        }
    }

    /// Content opacity in percent and remaining tile lift in pixels.
    pub fn settings_reveal(&self, row: usize) -> (u32, i32) {
        if !self.settings_active {
            return (100, 0);
        }
        let delay = row.min(5) as u32 * 10;
        let elapsed = self
            .now_ms
            .wrapping_sub(self.page_start)
            .saturating_sub(delay);
        // Rows also inherit the page fade, so a 50% floor keeps the
        // earliest row frame at 25% and avoids a black flash on slow LCDs.
        let opacity = 50 + ((50 * emphasized_std(elapsed, 142) + 2048) >> 12);
        let lift = (10 * (4096 - emphasized_std(elapsed, 190)) + 2048) >> 12;
        (opacity, lift as i32)
    }

    pub fn start_ripple(&mut self, area: Area, x: i32, y: i32, now_ms: u32) {
        self.now_ms = now_ms;
        if area.2 <= 8 || area.3 <= 8 {
            return;
        }
        self.ripple_area = area;
        self.ripple_x = x.clamp(area.0, area.0 + area.2) as i16;
        self.ripple_y = y.clamp(area.1, area.1 + area.3) as i16;
        self.ripple_start = now_ms;
        self.ripple_active = true;
    }

    pub fn start_switch(&mut self, x: i32, y: i32, to_on: bool, now_ms: u32) {
        self.now_ms = now_ms;
        self.switch_x = x.clamp(0, 840) as i16;
        self.switch_y = y.clamp(0, 480) as i16;
        self.switch_to_on = to_on;
        self.switch_start = now_ms;
        self.switch_active = true;
        self.ripple_active = false;
    }

    /// Advance animation clock. Returns:
    /// - `0`: already idle (no repaint needed)
    /// - `1`: still animating (repaint on the next refresh)
    /// - `2`: just finished settling (repaint final resting frame, then go idle)
    pub fn advance(&mut self, now_ms: u32) -> i32 {
        if !self.is_active() {
            self.now_ms = now_ms;
            return 0;
        }
        self.now_ms = now_ms;
        if self.cover_radius != 0 {
            let elapsed = now_ms.wrapping_sub(*self.cover_start.get_or_insert(now_ms));
            let t = 4096 - emphasized_std(elapsed, FOCUS_MS);
            self.cover_radius = ((7 * t + 2048) >> 12) as u8;
        }
        if self.nav_active && now_ms.wrapping_sub(self.nav_start) >= NAV_MS {
            self.nav_active = false;
        }
        if self.page_active && now_ms.wrapping_sub(self.page_start) >= self.page_duration() {
            self.page_active = false;
            self.settings_active = false;
        }
        if self.ripple_active && now_ms.wrapping_sub(self.ripple_start) >= RIPPLE_MS {
            self.ripple_active = false;
        }
        if self.switch_active && now_ms.wrapping_sub(self.switch_start) >= SWITCH_MS {
            self.switch_active = false;
        }
        if self.is_active() {
            1
        } else {
            2
        }
    }

    /// Cross-fade the two active destinations in place so the indicator
    /// never sweeps through intervening icons or labels on long jumps.
    pub fn nav_emphasis(&self, slot: u8, current: u8) -> u32 {
        if !self.nav_active {
            return if slot == current { 100 } else { 0 };
        }
        if slot != self.nav_from && slot != self.nav_to {
            return 0;
        }
        let elapsed = self.now_ms.wrapping_sub(self.nav_start);
        let progress = (emphasized_std(elapsed, NAV_MS) * 100 + 2048) >> 12;
        if slot == self.nav_to {
            progress
        } else {
            100 - progress
        }
    }

    /// Returns `(dx, dy)` content slide offset in pixels (0, 0 at rest).
    pub fn content_offset(&self) -> (i32, i32) {
        if !self.page_active {
            return (0, 0);
        }
        let elapsed = self.now_ms.wrapping_sub(self.page_start);
        // Spread the movement across multiple refreshes even on a slow first frame.
        let p = emphasized_std(elapsed, self.page_duration()) as i32;
        let rem = 4096 - p;
        let dx = (i32::from(self.page_dx) * rem + 2048) >> 12;
        let dy = (i32::from(self.page_dy) * rem + 2048) >> 12;
        (dx, dy)
    }

    /// Returns `(clip_area, cx, cy, radius_px, alpha_0_255)` for active M3 ripple.
    pub fn ripple(&self) -> Option<(Area, i32, i32, i32, u32)> {
        if !self.ripple_active {
            return None;
        }
        let elapsed = self.now_ms.wrapping_sub(self.ripple_start);
        if elapsed >= RIPPLE_MS {
            return None;
        }
        let p = emphasized_decel(elapsed, RIPPLE_MS);
        let r = self.ripple_area;
        let cx = i32::from(self.ripple_x);
        let cy = i32::from(self.ripple_y);
        let max_dx = (cx - r.0).max(r.0 + r.2 - cx);
        let max_dy = (cy - r.1).max(r.1 + r.3 - cy);
        // Fast octagonal upper-bound for corner distance (zero sqrt/float).
        let (hi, lo) = if max_dx >= max_dy {
            (max_dx, max_dy)
        } else {
            (max_dy, max_dx)
        };
        let max_rad = (hi + ((lo * 13) >> 5)).max(24);
        let radius = 14 + (((max_rad - 14) as u32 * p + 2048) >> 12) as i32;
        // Fade smoothly from ~26% (66/255) down to 0% as the wave finishes.
        let fade = 4096 - ((elapsed * 4096) / RIPPLE_MS).min(4096);
        let alpha = (66 * fade + 2048) >> 12;
        if alpha == 0 {
            return None;
        }
        Some((r, cx, cy, radius, alpha))
    }

    /// Returns `0..=4096` (`0` = OFF, `4096` = ON) for the switch at `row_y`.
    pub fn switch_pos(&self, row_y: i32, is_on: bool) -> u32 {
        if !self.switch_active || (row_y - i32::from(self.switch_y)).abs() > 28 {
            return if is_on { 4096 } else { 0 };
        }
        let elapsed = self.now_ms.wrapping_sub(self.switch_start);
        let p = emphasized_std(elapsed, SWITCH_MS);
        if self.switch_to_on {
            p
        } else {
            4096 - p
        }
    }
}
