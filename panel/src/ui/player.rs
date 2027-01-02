//! Modern Android Auto / Material You Now Playing screen for Bluetooth, USB,
//! Disc, Radio and AUX sources. Playback, stations and capabilities are supplied
//! by the receiver. Physical volume events have a separate transient overlay.
use super::*;
use crate::{
    draw::Ink,
    media::{self, Transport::*},
    menu::Command,
};
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Transform};

mod browser;
#[cfg(test)]
mod tests;

pub(crate) const SEEK_LEFT: i32 = 436;
pub(crate) const SEEK_WIDTH: i32 = 368;
const PROGRESS_Y: i32 = 224;

// Keep the cover and all three transport buttons on a shared baseline.
// USB and Disc share slot 4 and reserve a row for folder navigation.
pub(crate) fn sleeve(native: bool, src: u8) -> Area {
    match (native, src) {
        (false, _) => Area(136, 104, 248, 248),
        (true, 4) => Area(128, 104, 264, 264),
        _ => Area(116, 108, 288, 288),
    }
}

/// Map a touch X coordinate on the Media Deck seek bar (`SEEK_LEFT..=SEEK_LEFT+SEEK_WIDTH`)
/// into `Now::position`'s fixed `144..=784` (640 px) span.
pub(crate) fn map_seek_x(x: i32) -> i32 {
    144 + ((x - SEEK_LEFT).clamp(0, SEEK_WIDTH) * 640 + SEEK_WIDTH / 2) / SEEK_WIDTH
}

/// How far the glow reaches around the pause button.
fn halo(position_ms: u32) -> i32 {
    [3, 4, 5, 6, 7, 6, 5, 4][(position_ms / 250) as usize & 7]
}

impl Panel {
    /// Whether the page shows a track with a cover, time and progress, without
    /// anything above it that could hide a change of the playback position.
    pub(crate) fn track_visible(&self) -> bool {
        let src = self.settings.mixer.active_source();
        self.page == Page::Player
            && self.factory_home
            && matches!(src, 2 | 4)
            && (src != 4 || self.media_front().is_some())
            && self
                .now
                .is_some_and(|n| n.state != 0 && n.source == u32::from(src))
            && !(self.media_browser && self.can_browse_media())
            && self.wallpaper.is_none()
            && self
                .telemetry
                .as_ref()
                .is_none_or(|t| t.call_key().is_none() && t.pair_key().is_none())
    }
    pub fn source_enabled(&self, id: u8) -> bool {
        match id {
            2 => self.settings.value("bt_audio") != 0,
            5 => self.settings.value("aux") != 0,
            _ => id < 6,
        }
    }
}

// Use the same integer circle for the scalloped sleeve and the moving
// highlight. No trigonometry or image buffers on the controller.
const ORBIT: [(i32, i32); 16] = [
    (68, 0),
    (63, 26),
    (48, 48),
    (26, 63),
    (0, 68),
    (-26, 63),
    (-48, 48),
    (-63, 26),
    (-68, 0),
    (-63, -26),
    (-48, -48),
    (-26, -63),
    (0, -68),
    (26, -63),
    (48, -48),
    (63, -26),
];

fn clock(ms: u32) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn radio_station(n: &Now, band: &str) -> String {
    let unit = if n.band == 3 { "kHz" } else { "MHz" };
    let name = if n.title().is_empty() {
        band
    } else {
        n.title()
    };
    if n.band != 3 && !n.artist().is_empty() {
        format!(
            "{}  ·  {}  ·  {unit}",
            short(name, 12),
            short(n.artist(), 16)
        )
    } else {
        format!("{}  ·  {unit}", short(name, 24))
    }
}

fn frequency(khz: u32) -> String {
    if khz == 0 {
        "—".into()
    } else if khz < 60000 {
        format!("{khz}")
    } else if khz.is_multiple_of(100) {
        format!("{}.{}", khz / 1000, khz / 100 % 10)
    } else {
        format!("{}.{:02}", khz / 1000, khz / 10 % 100)
    }
}

/// Avoid shrinking long names to illegible sizes on a seven inch panel.
fn short(s: &str, n: usize) -> String {
    if s.chars().count() > n {
        format!("{}…", s.chars().take(n - 1).collect::<String>())
    } else {
        s.into()
    }
}

fn repeat_label(code: u8) -> &'static str {
    match code {
        0 | 1 | 3 => "",
        2 => "Repeat 1",
        4 => "Repeat Folder",
        5 | 6 => "Repeat Track",
        8 => "Repeat File",
        _ => "Repeat",
    }
}

fn fill_triangle(p: &mut Canvas, pts: [(f32, f32); 3], ink: Ink) {
    // The path rasterizer does not know about the strip limit.
    if pts.iter().all(|pt| pt.1 >= p.bottom as f32) {
        return;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(pts[0].0, pts[0].1);
    pb.line_to(pts[1].0, pts[1].1);
    pb.line_to(pts[2].0, pts[2].1);
    pb.close();
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba8(
            (ink >> 16) as u8,
            (ink >> 8) as u8,
            ink as u8,
            255,
        ));
        p.pixels.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

impl Frame {
    fn draw_play_icon(&mut self, cx: i32, cy: i32, size: i32, ink: Ink) {
        let half = size as f32 * 0.5;
        let x0 = cx as f32 - half * 0.65;
        let x1 = cx as f32 + half * 0.92;
        fill_triangle(
            &mut self.p,
            [
                (x0, cy as f32 - half),
                (x1, cy as f32),
                (x0, cy as f32 + half),
            ],
            ink,
        );
    }

    fn draw_pause_icon(&mut self, cx: i32, cy: i32, ink: Ink) {
        self.p.block(Area(cx - 13, cy - 17, 10, 34), 3, ink);
        self.p.block(Area(cx + 3, cy - 17, 10, 34), 3, ink);
    }

    fn draw_skip_icon(&mut self, cx: i32, cy: i32, next: bool, ink: Ink) {
        if next {
            fill_triangle(
                &mut self.p,
                [
                    ((cx - 14) as f32, (cy - 14) as f32),
                    ((cx + 7) as f32, cy as f32),
                    ((cx - 14) as f32, (cy + 14) as f32),
                ],
                ink,
            );
            self.p.block(Area(cx + 9, cy - 14, 5, 28), 2, ink);
        } else {
            self.p.block(Area(cx - 14, cy - 14, 5, 28), 2, ink);
            fill_triangle(
                &mut self.p,
                [
                    ((cx + 14) as f32, (cy - 14) as f32),
                    ((cx - 7) as f32, cy as f32),
                    ((cx + 14) as f32, (cy + 14) as f32),
                ],
                ink,
            );
        }
    }

    fn draw_shuffle_icon(&mut self, cx: i32, cy: i32, ink: Ink) {
        self.p.guide_line(
            &[
                (cx - 9, cy - 5),
                (cx - 3, cy - 5),
                (cx + 3, cy + 5),
                (cx + 9, cy + 5),
            ],
            2.,
            ink,
        );
        self.p.guide_line(
            &[
                (cx - 9, cy + 5),
                (cx - 3, cy + 5),
                (cx + 3, cy - 5),
                (cx + 9, cy - 5),
            ],
            2.,
            ink,
        );
        self.p.guide_line(
            &[(cx + 6, cy - 8), (cx + 9, cy - 5), (cx + 6, cy - 2)],
            2.,
            ink,
        );
        self.p.guide_line(
            &[(cx + 6, cy + 2), (cx + 9, cy + 5), (cx + 6, cy + 8)],
            2.,
            ink,
        );
    }

    fn draw_repeat_icon(&mut self, cx: i32, cy: i32, ink: Ink) {
        self.p
            .guide_line(&[(cx - 9, cy), (cx - 9, cy - 6), (cx + 9, cy - 6)], 2., ink);
        self.p.guide_line(
            &[(cx + 6, cy - 9), (cx + 9, cy - 6), (cx + 6, cy - 3)],
            2.,
            ink,
        );
        self.p
            .guide_line(&[(cx + 9, cy), (cx + 9, cy + 6), (cx - 9, cy + 6)], 2., ink);
        self.p.guide_line(
            &[(cx - 6, cy + 3), (cx - 9, cy + 6), (cx - 6, cy + 9)],
            2.,
            ink,
        );
    }

    /// A single square record illustration leaves the space beneath it free
    /// for USB folder navigation or the separate desktop monitor.
    fn record(&mut self, src: u8, tick: Option<u32>, centered: bool) {
        let square = Area(
            if matches!(src, 2 | 4) { 144 } else { 116 },
            if self.native && centered { 158 } else { 102 },
            232,
            232,
        );
        self.record_in(src, tick, square);
    }

    fn record_in(&mut self, src: u8, tick: Option<u32>, square: Area) {
        let t = self.p.t;
        let (bg, mid, ring, accent) = (t.rail, t.track, t.shade, t.key);
        let (cx, cy) = (square.cx(), square.cy());
        self.p.block(square, 30, bg);

        let (sleeve, vinyl, label) = if t.night {
            (ring, tint(bg, t.canvas, 54), accent)
        } else {
            (mid, accent, bg)
        };
        for &(x, y) in ORBIT.iter().step_by(2) {
            self.p.dot(cx + x, cy + y, 36., sleeve);
        }
        self.p.dot(cx, cy, 82., vinyl);
        self.p.dot(cx, cy, 69., tint(label, vinyl, 22));
        self.p.dot(cx, cy, 67., vinyl);
        if let Some(phase) = tick {
            let (x, y) = ORBIT[phase as usize % ORBIT.len()];
            self.p.dot(cx + x, cy + y, 4., label);
        }
        self.p.dot(cx, cy, 34., label);
        let icon = if src == 6 {
            Icon::Symbol('\u{e019}')
        } else {
            Icon::Source(src.min(5))
        };
        self.p.icon(icon, cx, cy, 40, vinyl);
    }

    /// The desktop audio monitor is independent of the receiver's master volume.
    fn monitor_controls(&mut self, m: &Panel) {
        let t = self.p.t;
        self.p.block(Area(112, 380, 244, 88), 22, t.rail);
        let muted = m.settings.value("monitor_mute") != 0;
        let level = m.settings.value("monitor_db");
        self.p.icon(
            Icon::Symbol('\u{e050}'),
            132,
            397,
            17,
            if muted { t.hint } else { t.key },
        );
        let readout = if muted {
            "Muted".into()
        } else {
            format!("{level} dB")
        };
        self.p.left(
            Area(146, 385, 108, 24),
            &readout,
            15,
            if muted { t.key } else { t.text },
        );

        self.p.block(Area(258, 394, 86, 6), 3, t.track);
        if !muted {
            let fill = (86 * i32::from(level + 60) + 30) / 60;
            if fill > 0 {
                self.p.block(Area(258, 394, fill, 6), 3, t.key);
            }
        }

        for (delta, bx, icon) in [(-1, 118, Icon::Minus), (1, 278, Icon::Plus)] {
            let r = Area(bx, 410, 72, 56);
            let enabled = (-60..=0).contains(&(level + delta));
            self.p.block(Area(r.0, r.1 + 4, r.2, 48), 18, t.canvas);
            self.p.icon(
                icon,
                r.cx(),
                r.cy(),
                24,
                if enabled { t.key } else { t.edge },
            );
            if enabled {
                self.add(r, Act::Level(delta));
            }
        }

        let mute_r = Area(196, 410, 76, 56);
        self.p.block(
            Area(mute_r.0, mute_r.1 + 4, mute_r.2, 48),
            18,
            if muted { t.shade } else { t.canvas },
        );
        self.p.label(
            mute_r,
            if muted { "Unmute" } else { "Mute" },
            14,
            if muted { t.on_shade } else { t.key },
        );
        self.add(mute_r, Act::Menu(Command::Tap("monitor_mute")));
    }

    pub(super) fn player(&mut self, m: &Panel) {
        let t = self.p.t;
        let src = m.settings.mixer.active_source();
        // Slot 4 alone cannot tell us which device owns the report. During
        // a switch, never offer the previous device's controls or metadata.
        let disc_active = m.factory_home && src == 4 && m.disc_view;
        let route_matches = !m.factory_home || src != 4 || m.media_front().is_some();
        let live = m
            .now
            .as_ref()
            .filter(|v| route_matches && v.state != 0 && v.source == u32::from(src));
        if m.media_browser && m.can_browse_media() {
            if let (Some(n), Some(tel)) = (live, m.telemetry.as_ref()) {
                if let Some(page) = m.files.as_deref() {
                    self.file_page(m, page);
                } else {
                    self.media_browser(m, n, tel);
                }
                return;
            }
        }
        let (heading, options, page) = if disc_active {
            ("Disc", "DVD settings", "dvd")
        } else {
            match src {
                2 if m.factory_home => ("Bluetooth audio", "Devices", "paired"),
                2 => ("Bluetooth audio", "Devices", "bluetooth"),
                3 if m.radio_pty_active() => ("Radio", "Resume", "stations"),
                3 => ("Radio", "Tuner", "stations"),
                4 => ("USB audio", "Playback", "volume"),
                _ => ("AUX", "Input", "input"),
            }
        };
        // Only actions have a container. The source name is the page heading.
        let back = Area(108, 7, 64, 64);
        self.p.dot(back.cx(), back.cy(), 24., t.rail);
        self.p.icon(Icon::Back, back.cx(), back.cy(), 28, t.text);
        self.add(back, Act::Show(Page::Home));
        let source_icon = if disc_active {
            Icon::Symbol('\u{e019}')
        } else {
            Icon::Source(src.min(5))
        };
        self.p.icon(source_icon, 196, back.cy(), 28, t.key);
        let phone = m
            .telemetry
            .as_ref()
            .filter(|_| m.factory_home && src == 2)
            .and_then(|t| t.phone_level());
        if let Some((ticket, level)) = phone {
            let percent = (u16::from(level) * 100 + 63) / 127;
            self.p.label(
                Area(274, 7, 132, 64),
                &format!("Phone {percent}%"),
                18,
                t.text,
            );
            for (x, label, step, enabled) in [(218, "−", -1, level > 0), (406, "+", 1, level < 127)]
            {
                let r = Area(x, 7, 56, 64);
                self.p.dot(r.cx(), r.cy(), 24., t.rail);
                self.p
                    .label(r, label, 26, if enabled { t.key } else { t.hint });
                if enabled {
                    self.add(r, Act::PhoneVolume(step, ticket));
                }
            }
        } else {
            self.p.left(Area(218, 7, 244, 64), heading, 22, t.text);
        }

        if m.factory_home {
            let r = Area(474, 7, 146, 64);
            self.p.block(Area(r.0, 15, r.2, 48), 24, t.rail);
            self.p.icon(Icon::Back, 508, r.cy(), 22, t.hint);
            self.p.block(Area(498, 31, 2, 16), 1, t.hint);
            self.p.left(Area(528, 7, 86, 64), "Pioneer", 18, t.text);
            let radio_overlay = src == 3
                && m.telemetry
                    .as_ref()
                    .is_some_and(|t| t.front_source == 2 && t.ext_mode != 0);
            self.add(
                r,
                if !disc_active && live.is_some_and(|n| n.caps != 0 || radio_overlay) {
                    Act::OpenPioneerSource
                } else {
                    Act::Pioneer
                },
            );
        }

        let opt_r = Area(638, 7, 166, 64);
        self.p.block(Area(opt_r.0, 15, opt_r.2, 48), 24, t.rail);
        if src == 2 && !disc_active {
            self.p
                .icon(Icon::Symbol('\u{e32c}'), 679, opt_r.cy(), 22, t.hint);
            self.p.left(Area(699, 7, 100, 64), options, 18, t.text);
        } else {
            self.p.label(opt_r, options, 18, t.text);
        }
        self.add(opt_r, Act::OpenSourceSetting(page));

        if src == 3 && self.radio_pty_player(m) {
            return;
        }

        let slot = (0..6).find(|&i| m.settings.mixer.source_at(i) as u8 == src);
        if disc_active {
            if let Some(n) = live {
                self.track(m, src, n);
            } else {
                self.disc_status(m);
            }
        } else {
            match (src, live) {
                (3, Some(n))
                    if m.factory_home
                        && (n.caps == 0
                            || (n.caps & media::STORE_PRESET != 0 && m.live_radio().is_none())) =>
                {
                    self.native_tuner(n, slot)
                }
                (2 | 4, Some(n)) if m.factory_home && n.caps == 0 => {
                    self.native_track(m, src, n, slot)
                }
                (3, Some(n)) => self.tuner(n),
                (2 | 4, Some(n)) => self.track(m, src, n),
                _ => {
                    let pending =
                        m.factory_home && m.now.as_ref().is_none_or(|n| n.source != u32::from(src));
                    let (title, note) = match (src, live) {
                        (5, Some(_)) => {
                            ("AUX connected", "Control playback on the connected device.")
                        }
                        _ if pending => ("Opening source", "Waiting for the source to respond."),
                        (2, _) if m.factory_home => {
                            ("No phone connected", "Choose a phone in Devices.")
                        }
                        (2, _) => (
                            "Waiting for Bluetooth",
                            "Choose a paired device to start playback.",
                        ),
                        (3, _) => ("Radio unavailable", "Waiting for a tuner signal."),
                        (4, _) if m.factory_home => (
                            "USB audio unavailable",
                            "Connect a USB drive not used by Android Auto.",
                        ),
                        (4, _) => (
                            "Waiting for USB audio",
                            "Connect a compatible storage device.",
                        ),
                        _ => (
                            "No AUX signal",
                            "Check the cable and the AUX input setting.",
                        ),
                    };
                    if matches!(src, 2 | 4) {
                        self.record_in(src, None, sleeve(self.native, src));
                    } else {
                        self.record(src, None, false);
                    }
                    self.p
                        .left(Area(SEEK_LEFT, 144, SEEK_WIDTH, 44), title, 30, t.text);
                    self.p.note(Area(SEEK_LEFT, 192, SEEK_WIDTH, 40), note, 18);
                    if self.native {
                        self.retry_source(slot);
                    }
                }
            }
        }

        if !m.factory_home {
            self.monitor_controls(m);
        }
    }

    fn retry_source(&mut self, slot: Option<usize>) {
        if let Some(i) = slot {
            let t = self.p.t;
            let r = Area(SEEK_LEFT, 260, 196, 80);
            self.p.block(Area(r.0, r.cy() - 32, r.2, 64), 32, t.shade);
            self.p.label(r, "Try again", 19, t.on_shade);
            self.add(r, Act::Source(i));
        }
    }

    /// Folder navigation stays beneath the illustration, leaving transport
    /// and playback modes in the same positions on USB and Disc.
    fn folder_browse_bar(&mut self, m: &Panel) {
        if !m.can_browse_media() {
            return;
        }
        let t = self.p.t;
        let folder = m
            .telemetry
            .as_ref()
            .map_or("", |tel| tel.media_folder_str());
        let folders = m.media_has_folders();
        let caption = match (folder, folders) {
            ("", true) => "Folders",
            ("", false) => "Tracks",
            _ => folder,
        };
        self.p.text(
            Area(128, 368, 264, 32),
            &short(caption, 22),
            17,
            t.hint,
            false,
            true,
        );
        if folders {
            for (r, icon, step) in [
                (Area(120, 392, 64, 76), Icon::Previous, -1),
                (Area(336, 392, 64, 76), Icon::Next, 1),
            ] {
                self.p.dot(r.cx(), r.cy(), 28., t.rail);
                self.p.icon(icon, r.cx(), r.cy(), 28, t.text);
                self.add(r, Act::FolderStep(step));
            }
        }
        let browse = if folders {
            Area(196, 392, 128, 76)
        } else {
            Area(128, 392, 264, 76)
        };
        self.p
            .block(Area(browse.0, browse.cy() - 28, browse.2, 56), 28, t.rail);
        self.p.label(browse, "Browse", 17, t.text);
        self.add(browse, Act::BrowseMedia(true));
    }

    fn draw_progress(&mut self, n: &Now, ambient: bool) {
        let t = self.p.t;
        if n.duration_ms == 0 {
            // Unknown duration can also mean a file without timing metadata.
            if n.position_ms != 0 {
                self.p.note(
                    Area(SEEK_LEFT, PROGRESS_Y - 16, SEEK_WIDTH, 32),
                    &format!("{} elapsed", clock(n.position_ms)),
                    18,
                );
            }
            return;
        }

        let end = SEEK_LEFT + SEEK_WIDTH;
        let elapsed =
            (u64::from(n.position_ms) * SEEK_WIDTH as u64 / u64::from(n.duration_ms)) as i32;
        let marker = SEEK_LEFT + elapsed;
        let seekable = n.command(Seek, 144).is_some();
        let gap = if seekable { 9 } else { 3 };
        let rest = marker + gap;
        if rest < end {
            let track = if ambient {
                tint(t.text, t.track, 32)
            } else {
                t.track
            };
            self.p
                .block(Area(rest, PROGRESS_Y - 3, end - rest, 6), 3, track);
        }
        let width = elapsed - gap;
        if n.state == media::PLAYING && width >= 16 && !t.contrast {
            // Reuse the integer EQ renderer for a stationary wave. Only its
            // endpoint advances with playback. A paused track stays flat.
            let right = SEEK_LEFT + width;
            let mut x = SEEK_LEFT;
            let mut y = PROGRESS_Y - 5;
            while x < right {
                let next = (x + 20).min(right);
                let target = 2 * (PROGRESS_Y - 1) - y;
                let next_y = y + (target - y) * (next - x) / 20;
                self.p.response(&[(x, y), (next, next_y)]);
                self.p.response(&[(x, y + 2), (next, next_y + 2)]);
                x = next;
                y = next_y;
            }
        } else if width > 0 {
            self.p
                .block(Area(SEEK_LEFT, PROGRESS_Y - 3, width, 6), 3, t.key);
        }
        // Only show a thumb when this source accepts a seek request.
        if seekable {
            self.p
                .block(Area(marker - 3, PROGRESS_Y - 17, 6, 34), 3, t.key);
            self.add(
                Area(SEEK_LEFT, PROGRESS_Y - 38, SEEK_WIDTH, 76),
                Act::Media(Seek),
            );
        }
        self.p.text(
            Area(SEEK_LEFT, PROGRESS_Y + 13, 120, 28),
            &clock(n.position_ms),
            17,
            t.text,
            false,
            false,
        );
        // The embedded Roboto digits have tabular advances.
        let duration = clock(n.duration_ms);
        let width = duration.len() as i32 * 10 - if n.duration_ms >= 3_600_000 { 10 } else { 5 };
        self.p
            .note(Area(end - width, PROGRESS_Y + 13, width, 28), &duration, 17);
    }

    fn draw_primary_transport(&mut self, n: &Now) {
        let cover = sleeve(self.native, n.source as u8);
        let center = cover.1 + cover.3 - 38;
        let t = self.p.t;
        for (x, control) in [(476, Previous), (764, Next)] {
            if n.command(control, 0).is_some() {
                let r = Area(x - 44, center - 44, 88, 88);
                self.p.dot(x, r.cy(), 38., tint(t.shade, t.rail, 55));
                self.draw_skip_icon(x, r.cy(), control == Next, t.text);
                self.add(r, Act::Media(control));
            }
        }

        self.draw_play_button(n);
    }

    /// The button pulses with the playback position.
    fn draw_play_button(&mut self, n: &Now) {
        let t = self.p.t;
        let cover = sleeve(self.native, n.source as u8);
        let center = cover.1 + cover.3 - 38;
        let playing = n.state == media::PLAYING;
        let toggle = if playing { Pause } else { Play };
        if n.command(toggle, 0).is_none() {
            return;
        }
        let primary = Area(556, center - 38, 128, 76);
        if playing {
            let pad = halo(n.position_ms);
            self.p.block(
                Area(
                    primary.0 - pad,
                    primary.1 - pad,
                    primary.2 + 2 * pad,
                    primary.3 + 2 * pad,
                ),
                26 + pad,
                tint(t.key, t.canvas, 16),
            );
        }
        self.p.block(primary, if playing { 26 } else { 38 }, t.key);
        if playing {
            self.draw_pause_icon(primary.cx(), primary.cy(), t.on_key);
        } else {
            self.draw_play_icon(primary.cx(), primary.cy(), 38, t.on_key);
        }
        self.add(Area(548, center - 44, 144, 88), Act::Media(toggle));
    }

    fn draw_modes(&mut self, n: &Now, repeat: &str) {
        let t = self.p.t;
        let pair = n.caps & (media::SHUFFLE | media::REPEAT) == media::SHUFFLE | media::REPEAT;
        for (offset, control, mode) in [(-70, Shuffle, media::SHUFFLE), (70, Repeat, media::REPEAT)]
        {
            let x = if pair { 620 + offset } else { 620 };
            if n.command(control, 0).is_none() {
                continue;
            }
            let active = n.modes & mode != 0;
            let hit = Area(x - 69, 406, 138, 62);
            let chip = Area(x - 64, 418, 128, 40);
            let (bg, fg, corner) = if active {
                (t.shade, t.on_shade, 12)
            } else {
                (t.rail, t.hint, 20)
            };
            self.p.block(chip, corner, bg);
            let label = match control {
                Shuffle => "Shuffle",
                _ if active && !repeat.is_empty() => repeat,
                _ => "Repeat",
            };
            // Center the 20 px icon, 9 px gap and variable-length label together.
            let pt = if label.len() > 8 { 13 } else { 16 };
            let width = crate::draw::atlas_width(1, pt, label).unwrap_or(90.0);
            let text_w = (libm::ceilf(width) as i32).min(90);
            let icon_x = x - (text_w + 9) / 2;
            if control == Shuffle {
                self.draw_shuffle_icon(icon_x, chip.cy(), fg);
            } else {
                self.draw_repeat_icon(icon_x, chip.cy(), fg);
            }
            self.p
                .left(Area(icon_x + 19, chip.1, text_w, chip.3), label, pt, fg);
            self.add(hit, Act::Media(control));
        }
    }

    /// Clear an area of the player down to its background.
    fn restore_player(&mut self, m: &Panel, area: Area) {
        match m.current_cover().filter(|_| !self.p.t.contrast) {
            Some(cover) => cover.background(&mut self.p, area),
            None => self.p.block(area, 0, self.p.t.canvas),
        }
    }

    /// Only the playback position of the visible track changed from `old`.
    /// Redraw what depends on it and return the area. The pixels and hit areas
    /// match a complete render.
    pub(crate) fn repaint_progress(&mut self, m: &Panel, n: &Now, old: u32) -> Dirty {
        let mut drawn = Dirty::default();
        let hits = self.hits.len();
        let cover = m.current_cover().is_some();
        let sleeve = sleeve(self.native, n.source as u8);
        let playing = n.state == media::PLAYING;
        let (phase, was) = (n.position_ms / 250, old / 250);
        if playing && !cover && phase % 16 != was % 16 {
            self.p.block(sleeve, 0, self.p.t.canvas);
            let src = if m.disc_view { 6 } else { n.source as u8 };
            self.record_in(src, Some(phase), sleeve);
            // Only the highlight on the record moved.
            for phase in [phase, was] {
                let (x, y) = ORBIT[phase as usize % ORBIT.len()];
                drawn.add(Area(sleeve.cx() + x - 5, sleeve.cy() + y - 5, 11, 11));
            }
        }
        let band = Area(SEEK_LEFT - 8, PROGRESS_Y - 19, SEEK_WIDTH + 16, 62);
        self.restore_player(m, band);
        self.draw_progress(n, cover && !self.p.t.contrast);
        drawn.add(band);
        if playing && halo(n.position_ms) != halo(old) && n.command(Pause, 0).is_some() {
            let center = sleeve.1 + sleeve.3 - 38;
            let glow = Area(548, center - 46, 144, 92);
            self.restore_player(m, glow);
            self.draw_play_button(n);
            drawn.add(glow);
        }
        // Their targets did not move and are already in the list.
        self.hits.truncate(hits);
        drawn
    }

    /// Redraw only new artwork as it resolves. Returns its area.
    pub(crate) fn repaint_cover(&mut self, m: &Panel) -> Option<Area> {
        let cover = m.current_cover()?;
        let area = sleeve(self.native, m.settings.mixer.active_source());
        cover.draw(&mut self.p, area, m.motion.cover_veil);
        Some(area)
    }

    fn track_identity(&mut self, m: &Panel, src: u8, n: &Now) {
        let t = self.p.t;
        let disc = m.telemetry.as_ref().filter(|_| src == 4 && m.disc_view);
        let state = match (n.state, disc) {
            (media::PLAYING, Some(tel)) if tel.disc_state == 13 => tel.disc_state_label(),
            (media::PLAYING, _) => "Playing",
            (media::PAUSED, _) => "Paused",
            (_, Some(tel)) => tel.disc_state_label(),
            _ => "Ready",
        };
        // Anchor the type to the sleeve, even before an image arrives.
        let sleeve = sleeve(m.factory_home, src);
        if let Some(cover) = m.current_cover() {
            cover.draw(&mut self.p, sleeve, m.motion.cover_veil);
        } else {
            self.record_in(
                if disc.is_some() { 6 } else { src },
                (n.state == media::PLAYING).then_some(n.position_ms / 250),
                sleeve,
            );
        }
        let title = if n.title().is_empty() {
            if let Some(tel) = disc {
                tel.disc_form_label()
            } else if src == 2 {
                "Bluetooth audio"
            } else {
                "USB audio"
            }
        } else {
            n.title()
        };
        let subtitle = if n.artist().is_empty() {
            state
        } else {
            n.artist()
        };
        let y = sleeve.1;
        self.p.left(
            Area(SEEK_LEFT, y - 9, SEEK_WIDTH, 44),
            &short(title, 22),
            34,
            t.text,
        );
        self.p.text(
            Area(SEEK_LEFT, y + 34, SEEK_WIDTH, 32),
            &short(subtitle, 30),
            22,
            t.key,
            false,
            false,
        );
        let detail = if let Some(tel) = disc {
            match (n.title().is_empty(), n.artist().is_empty()) {
                (false, false) => format!("{} · {state}", tel.disc_form_label()),
                (false, true) => tel.disc_form_label().into(),
                (true, false) => state.into(),
                (true, true) => String::new(),
            }
        } else if src == 2 && !n.title().is_empty() {
            short(&m.bt_album, 36)
        } else {
            String::new()
        };
        if !detail.is_empty() {
            self.p.text(
                Area(SEEK_LEFT, y + 68, SEEK_WIDTH, 26),
                &detail,
                17,
                t.hint,
                false,
                false,
            );
        }
        self.draw_progress(n, m.current_cover().is_some() && !t.contrast);
    }

    fn track(&mut self, m: &Panel, src: u8, n: &Now) {
        self.track_identity(m, src, n);
        let repeat = if src == 4 && self.native {
            self.folder_browse_bar(m);
            m.telemetry
                .as_ref()
                .map_or("", |tel| repeat_label(tel.media_repeat))
        } else {
            ""
        };
        self.draw_primary_transport(n);
        self.draw_modes(n, repeat);
    }

    fn native_track(&mut self, m: &Panel, src: u8, n: &Now, slot: Option<usize>) {
        self.track_identity(m, src, n);
        self.retry_source(slot);
        let note = if src == 2 {
            "Control playback on the connected device."
        } else {
            "Playback controls are unavailable for this item."
        };
        self.p.note(Area(SEEK_LEFT, 363, SEEK_WIDTH, 40), note, 18);
    }

    fn disc_status(&mut self, m: &Panel) {
        let t = self.p.t;
        let (title, state) = m
            .telemetry
            .as_ref()
            .map_or(("Disc", "Waiting for disc status"), |tel| {
                (tel.disc_form_label(), tel.disc_state_label())
            });
        self.record(6, None, false);
        self.p.left(Area(380, 122, 424, 52), title, 36, t.text);
        self.p
            .text(Area(380, 174, 424, 38), state, 24, t.key, false, false);
        if m.telemetry
            .as_ref()
            .is_some_and(|tel| tel.disc_avail != 0 && tel.front_source != 6)
        {
            let r = Area(380, 260, 196, 80);
            self.p.block(Area(r.0, r.cy() - 32, r.2, 64), 32, t.key);
            self.p.label(r, "Play disc", 19, t.on_key);
            self.add(r, Act::DiscOpen);
        }
    }

    fn native_tuner(&mut self, n: &Now, slot: Option<usize>) {
        let t = self.p.t;
        let band = ["FM1", "FM2", "FM3", "AM"][n.band as usize];
        let station = radio_station(n, band);
        let freq = frequency(n.khz);
        self.record(3, None, n.caps != 0);

        self.p
            .text(Area(372, 92, 440, 32), &station, 19, t.hint, false, false);
        self.p.left(Area(372, 130, 440, 78), &freq, 62, t.text);
        self.p.note(
            Area(372, 218, 440, 30),
            "Waiting for the receiver to enable tuning.",
            16,
        );
        self.retry_source(slot);
    }

    /// The review shows the exact six entries a scan can replace. None of
    /// these cells are actionable while the confirmation is open.
    pub(crate) fn radio_preset_summary(&mut self, n: &Now) {
        let t = self.p.t;
        for (slot, &khz) in n.presets.iter().enumerate() {
            let x = 132 + slot as i32 * 112;
            self.p.block(Area(x, 226, 102, 76), 16, t.rail);
            self.p
                .label(Area(x, 232, 102, 24), &format!("P{}", slot + 1), 15, t.hint);
            let value = if khz == 0 {
                "Empty".into()
            } else {
                frequency(khz)
            };
            self.p.label(Area(x, 257, 102, 36), &value, 19, t.text);
        }
    }

    fn tuner(&mut self, n: &Now) {
        let t = self.p.t;
        let band = ["FM1", "FM2", "FM3", "AM"][n.band as usize];
        if n.command(CancelBestStations, 0).is_some() {
            self.record(3, None, false);
            self.p.left(
                Area(390, 146, 412, 54),
                &format!("Scanning {band}"),
                34,
                t.text,
            );
            self.p.note(
                Area(390, 204, 412, 36),
                "Saving the strongest stations.",
                18,
            );
            self.p
                .note(Area(390, 244, 412, 36), "Open Tuner to stop the scan.", 18);
            return;
        }
        let station = radio_station(n, band);
        let freq = frequency(n.khz);
        let writable = n.command(Store(0), 0).is_some();
        self.record(3, None, n.caps != 0 && !writable);
        if writable {
            self.p.label(
                Area(108, 340, 248, 36),
                "Hold a preset 2 s to save",
                17,
                t.key,
            );
            if self.native {
                self.p
                    .label(Area(108, 376, 248, 32), "Tap to tune", 17, t.hint);
            }
        }

        // Station + large frequency + big Step - / Step + buttons (y = 84..190)
        self.p.label(Area(372, 84, 440, 26), &station, 18, t.hint);
        self.p.label(Area(456, 110, 272, 84), &freq, 60, t.text);

        for (bx, icon, control) in [(372, Icon::Minus, Down), (736, Icon::Plus, Up)] {
            if n.command(control, 0).is_some() {
                let r = Area(bx, 114, 76, 76);
                self.p.dot(r.cx(), r.cy(), 34., t.rail);
                self.p.icon(icon, r.cx(), r.cy(), 32, t.key);
                self.add(r, Act::Media(control));
            }
        }

        // Big Seek - / Band / Seek + row (y = 204..284)
        for (bx, w, label, control) in [
            (372, 138, "Seek -", ScanDown),
            (523, 138, band, Band),
            (674, 138, "Seek +", ScanUp),
        ] {
            if n.command(control, 0).is_some() {
                let r = Area(bx, 204, w, 80);
                let active = control == Band;
                self.p.block(
                    Area(r.0, r.cy() - 34, r.2, 68),
                    26,
                    if active { t.shade } else { t.rail },
                );
                self.p
                    .label(r, label, 20, if active { t.on_shade } else { t.key });
                self.add(r, Act::Media(control));
            }
        }

        // Generous 3x2 Preset Grid filling y = 298..468 with zero wasted space
        for (slot, &khz) in n.presets.iter().enumerate() {
            let col = (slot % 3) as i32;
            let row = (slot / 3) as i32;
            let x = 372 + col * 151;
            let y = 298 + row * 92;
            let r = Area(x, y, 138, 78);
            let active = khz == n.khz && khz != 0;
            let ink = if active { t.on_shade } else { t.text };
            self.p.block(r, 20, if active { t.shade } else { t.rail });
            self.p.label(
                Area(x, y + 8, 138, 22),
                &format!("P{}", slot + 1),
                14,
                if active { t.on_shade } else { t.hint },
            );
            if khz == 0 && writable {
                self.p.label(Area(x, y + 32, 138, 38), "Empty", 18, t.hint);
            } else {
                self.p
                    .label(Area(x, y + 32, 138, 38), &frequency(khz), 22, ink);
            }
            let control = Recall(slot as u8);
            if writable || n.command(control, 0).is_some() {
                self.add(r, Act::Media(control));
            }
        }
    }
}
