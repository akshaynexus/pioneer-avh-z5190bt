//! Modern Android Auto / Material You Now Playing screen for Bluetooth, USB,
//! Disc, Radio and AUX sources. Playback, stations and capabilities are supplied
//! by the receiver; compact volume and large car-friendly transport controls fill
//! the 800x480 viewport cleanly without wasted bottom space.
use super::*;
use crate::{
    bridge::{AVH_MUTE_ATT, AVH_MUTE_MUTED},
    draw::Ink,
    media::{self, Transport::*},
    menu::Command,
};
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Transform};

pub(crate) const SEEK_LEFT: i32 = 372;
pub(crate) const SEEK_WIDTH: i32 = 440;

/// Map a touch X coordinate on the Media Deck seek bar (`SEEK_LEFT..=SEEK_LEFT+SEEK_WIDTH`)
/// into `Now::position`'s fixed `144..=784` (640 px) span.
pub(crate) fn map_seek_x(x: i32) -> i32 {
    144 + ((x - SEEK_LEFT).clamp(0, SEEK_WIDTH) * 640 + SEEK_WIDTH / 2) / SEEK_WIDTH
}

impl Panel {
    pub fn source_enabled(&self, id: u8) -> bool {
        match id {
            2 => self.settings.value("bt_audio") != 0,
            5 => self.settings.value("aux") != 0,
            _ => id < 6,
        }
    }
}

fn clock(ms: u32) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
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

/// Deterministic FNV-1a hash for dynamic Material You album art palette selection.
fn art_hash(src: u8, title: &str, artist: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5 ^ u32::from(src);
    for b in title.bytes().chain(artist.bytes()) {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// Material You tonal quartet `[card_bg, layer_mid, disc_ring, accent_fg]`.
fn album_palette(
    src: u8,
    title: &str,
    artist: &str,
    night: bool,
    contrast: bool,
    t: Theme,
) -> [Ink; 4] {
    if contrast {
        return [t.rail, t.shade, t.key, t.text];
    }
    let idx = if title.is_empty() && artist.is_empty() {
        match src {
            2 => 1, // Indigo Dusk for Bluetooth
            3 => 2, // Warm Amber for Radio
            4 => 0, // Deep Teal for USB
            6 => 4, // Plum Night for Disc
            _ => 5, // Forest Sage for AUX
        }
    } else {
        (art_hash(src, title, artist) as usize) % 6
    };
    const DARK: [[Ink; 4]; 6] = [
        [0x0e3b3a, 0x175a56, 0x267e78, 0x8ee8de], // Deep Teal
        [0x19284c, 0x253e75, 0x3b60ad, 0xb2ccff], // Indigo Dusk
        [0x42280d, 0x693f14, 0x9c6020, 0xffd599], // Warm Amber
        [0x47172b, 0x702444, 0xa63966, 0xffb8d0], // Rose Velvet
        [0x2e1c4a, 0x492d75, 0x7048ad, 0xdbc2ff], // Plum Night
        [0x163824, 0x225738, 0x368256, 0xa4e8c0], // Forest Sage
    ];
    const LIGHT: [[Ink; 4]; 6] = [
        [0xd2f0ec, 0xa9e0d9, 0x167870, 0x00332e], // Deep Teal
        [0xdce6ff, 0xb5cbff, 0x2b50a3, 0x0d1f4d], // Indigo Dusk
        [0xffebd1, 0xffd49e, 0x96540d, 0x3b1f00], // Warm Amber
        [0xffe0eb, 0xffbad2, 0x9c2856, 0x420820], // Rose Velvet
        [0xede0ff, 0xd4baff, 0x60389e, 0x250a4d], // Plum Night
        [0xd9f5e4, 0xb0e3c4, 0x217042, 0x0a331b], // Forest Sage
    ];
    if night {
        DARK[idx]
    } else {
        LIGHT[idx]
    }
}

fn fill_triangle(p: &mut Canvas, pts: [(f32, f32); 3], ink: Ink) {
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
        self.p.block(Area(cx - 11, cy - 14, 8, 28), 3, ink);
        self.p.block(Area(cx + 3, cy - 14, 8, 28), 3, ink);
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
                (cx - 12, cy - 6),
                (cx - 4, cy - 6),
                (cx + 4, cy + 6),
                (cx + 12, cy + 6),
            ],
            2.6,
            ink,
        );
        self.p.guide_line(
            &[
                (cx - 12, cy + 6),
                (cx - 4, cy + 6),
                (cx + 4, cy - 6),
                (cx + 12, cy - 6),
            ],
            2.6,
            ink,
        );
        self.p.guide_line(
            &[(cx + 8, cy - 10), (cx + 12, cy - 6), (cx + 8, cy - 2)],
            2.4,
            ink,
        );
        self.p.guide_line(
            &[(cx + 8, cy + 2), (cx + 12, cy + 6), (cx + 8, cy + 10)],
            2.4,
            ink,
        );
    }

    fn draw_repeat_icon(&mut self, cx: i32, cy: i32, ink: Ink) {
        self.p.guide_line(
            &[(cx - 11, cy), (cx - 11, cy - 7), (cx + 11, cy - 7)],
            2.6,
            ink,
        );
        self.p.guide_line(
            &[(cx + 7, cy - 11), (cx + 11, cy - 7), (cx + 7, cy - 3)],
            2.4,
            ink,
        );
        self.p.guide_line(
            &[(cx + 11, cy), (cx + 11, cy + 7), (cx - 11, cy + 7)],
            2.6,
            ink,
        );
        self.p.guide_line(
            &[(cx - 7, cy + 3), (cx - 11, cy + 7), (cx - 7, cy + 11)],
            2.4,
            ink,
        );
    }

    /// Expanded 244x284 Material You Dynamic Album Art Card on the left column
    /// (`x = 112..356, y = 84..368`). `phase_tick` advances at 4 Hz (`position_ms / 250`).
    fn draw_album_art(
        &mut self,
        src: u8,
        title: &str,
        artist: &str,
        chip: &str,
        playing: bool,
        phase_tick: u32,
    ) {
        // 16-angle integer (dx, dy) lookup table at radius 50 px along the vinyl groove
        // (zero soft-float sinf/cosf).
        const VINYL_ORBIT: [(i32, i32); 16] = [
            (50, 0),
            (46, 19),
            (35, 35),
            (19, 46),
            (0, 50),
            (-19, 46),
            (-35, 35),
            (-46, 19),
            (-50, 0),
            (-46, -19),
            (-35, -35),
            (-19, -46),
            (0, -50),
            (19, -46),
            (35, -35),
            (46, -19),
        ];
        // Smooth 16-step 4-bar audio visualizer with varied wave harmonics (4 Hz = 4.0 s cycle).
        const EQ_WAVE: [[i32; 4]; 16] = [
            [12, 22, 16, 26],
            [16, 27, 21, 22],
            [21, 30, 26, 17],
            [26, 28, 31, 13],
            [29, 23, 28, 11],
            [27, 17, 23, 15],
            [22, 13, 17, 21],
            [16, 11, 13, 27],
            [11, 14, 15, 31],
            [10, 20, 21, 28],
            [14, 26, 27, 23],
            [20, 31, 30, 18],
            [25, 29, 26, 14],
            [28, 24, 20, 12],
            [23, 18, 14, 18],
            [17, 15, 12, 24],
        ];
        let t = self.p.t;
        let [bg, mid, ring, accent] = album_palette(src, title, artist, t.night, t.contrast, t);
        let card = Area(112, 84, 244, 284);

        // Layered rounded card + inner tonal cover art frame
        self.p.block(card, 28, bg);
        self.p.block(Area(124, 96, 220, 212), 22, mid);

        // Concentric vinyl / disc artwork
        let (cx, cy) = (234, 202);
        self.p.dot(cx, cy, 68., ring);
        self.p.dot(cx, cy, 56., tint(bg, ring, 74));
        self.p.dot(cx, cy, 52., ring);
        if playing {
            // Subtle orbiting vinyl specular highlight gliding along the groove at 4 Hz.
            let idx = (phase_tick as usize) & 15;
            let (ox, oy) = VINYL_ORBIT[idx];
            let (tx, ty) = VINYL_ORBIT[(idx + 15) & 15];
            self.p
                .dot(cx + tx, cy + ty, 3.5, tint(accent, ring, 38));
            self.p
                .dot(cx - ox, cy - oy, 3.0, tint(accent, ring, 32));
            self.p
                .dot(cx + ox, cy + oy, 6.5, tint(accent, ring, 48));
            self.p.dot(
                cx + ox,
                cy + oy,
                3.5,
                if t.contrast {
                    accent
                } else {
                    tint(accent, 0xffffff, 72)
                },
            );
        }
        self.p.dot(cx, cy, 38., tint(bg, ring, 55));
        self.p.dot(cx, cy, 29., accent);
        let icon = if src == 6 {
            Icon::Symbol('\u{e019}')
        } else {
            Icon::Source(src.min(5))
        };
        self.p.icon(icon, cx, cy, 30, bg);

        // Smooth 4 Hz live equalizer bars in top-right corner of cover art
        let base_h: [i32; 4] = if playing {
            EQ_WAVE[(phase_tick as usize) & 15]
        } else {
            [7, 10, 8, 6]
        };
        let bar_ink = if playing {
            accent
        } else {
            tint(accent, mid, 45)
        };
        for (i, h) in base_h.into_iter().enumerate() {
            let bx = 296 + i as i32 * 9;
            let by = 140 - h;
            self.p.block(Area(bx, by, 5, h), 2, bar_ink);
        }

        // Source & playback status chip anchored cleanly at card bottom
        let chip_r = Area(126, 320, 216, 36);
        self.p.block(chip_r, 18, tint(bg, t.canvas, 78));
        self.p.label(chip_r, &short(chip, 24), 15, accent);
    }

    /// Compact volume pod tucked under the Album Art Card on the left column
    /// (`x = 112..356, y = 380..468`) so the entire right deck (`x = 372..812, y = 84..468`)
    /// is free for big car-friendly media & radio controls.
    fn compact_volume_pod(&mut self, m: &Panel) {
        let t = self.p.t;
        self.p.block(Area(112, 380, 244, 88), 22, t.rail);

        if m.factory_home {
            let is_muted = m.mute_mode == AVH_MUTE_MUTED;
            let is_att = m.mute_mode == AVH_MUTE_ATT;
            self.p.icon(
                Icon::Symbol('\u{e050}'),
                132,
                397,
                17,
                if is_muted { t.hint } else { t.key },
            );
            let readout = if is_muted {
                "Muted".into()
            } else if is_att {
                match m.master_vol {
                    Some(v) => format!("{v} · ATT"),
                    None => "ATT".into(),
                }
            } else if let Some(v) = m.master_vol {
                format!("Vol {v}")
            } else {
                "Vol --".into()
            };
            self.p.left(
                Area(146, 385, 108, 24),
                &readout,
                15,
                if is_muted || is_att { t.key } else { t.text },
            );

            // Sleek inline mini volume bar
            self.p.block(Area(258, 394, 86, 6), 3, t.track);
            if !is_muted {
                if let Some(v) = m.master_vol {
                    let fill = (86 * i32::from(v.min(40)) + 20) / 40;
                    if fill > 0 {
                        self.p.block(Area(258, 394, fill, 6), 3, t.key);
                    }
                }
            }

            // Minus (`118..190`) and Plus (`278..350`)
            for (delta, bx, icon) in [(-1i8, 118, Icon::Minus), (1i8, 278, Icon::Plus)] {
                let r = Area(bx, 410, 72, 56);
                let enabled = !matches!((delta, m.master_vol), (-1, Some(0)) | (1, Some(40)));
                self.p.block(
                    Area(r.0, r.1 + 4, r.2, 48),
                    18,
                    if enabled {
                        t.canvas
                    } else {
                        tint(t.canvas, t.rail, 50)
                    },
                );
                self.p
                    .icon(icon, r.cx(), r.cy(), 24, if enabled { t.key } else { t.edge });
                if enabled {
                    self.add(r, Act::MasterVol(delta));
                }
            }

            // Mute / ATT toggle (`196..272`)
            let mute_r = Area(196, 410, 76, 56);
            let active = is_muted || is_att;
            self.p.block(
                Area(mute_r.0, mute_r.1 + 4, mute_r.2, 48),
                18,
                if active { t.shade } else { t.canvas },
            );
            self.p.label(
                mute_r,
                if is_muted {
                    "Unmute"
                } else if is_att {
                    "ATT"
                } else {
                    "Mute"
                },
                14,
                if active { t.on_shade } else { t.key },
            );
            self.add(mute_r, Act::MasterMute);
        } else {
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
                self.p
                    .icon(icon, r.cx(), r.cy(), 24, if enabled { t.key } else { t.edge });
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
    }

    /// Subtle Material You audio status pill for right-column bottom when no
    /// Shuffle/Repeat or Folder/Browse controls occupy that slot.
    fn draw_audio_chip(&mut self, m: &Panel, extra: &str, r: Area) {
        let t = self.p.t;
        let dolby_on =
            m.settings.value("dolby_enable") != 0 && m.settings.value("dolby_profile") != 0;
        let label = if !extra.is_empty() {
            extra.to_string()
        } else if dolby_on {
            let prof = match m.settings.value("dolby_profile") {
                1 => "Dynamic",
                2 => "Movie",
                3 => "Music",
                4 => "Voice",
                _ => "Custom",
            };
            format!("Dolby Atmos · {prof}")
        } else {
            "Material You Audio".into()
        };
        self.p.block(r, 24, t.rail);
        self.p.label(
            r,
            &short(&label, 38),
            16,
            if dolby_on { t.key } else { t.hint },
        );
    }

    pub(super) fn player(&mut self, m: &Panel) {
        let t = self.p.t;
        let src = m.settings.mixer.active_source();
        let live = m
            .now
            .as_ref()
            .filter(|v| v.state != 0 && v.source == u32::from(src));
        let disc_active = m.factory_home
            && (m.disc_view
                || (live.is_none()
                    && m.telemetry
                        .as_ref()
                        .is_some_and(|tel| tel.front_source == 6)));
        let (heading, options, page) = if disc_active {
            ("Disc", "DVD settings", "dvd")
        } else {
            match src {
                2 => ("Bluetooth", "Devices", "bluetooth"),
                3 => ("Radio", "Tuner", "stations"),
                4 => ("USB audio", "Playback", "volume"),
                _ => ("AUX", "Input", "input"),
            }
        };
        let interactive_native =
            m.factory_home && (disc_active || live.is_some_and(|n| n.caps != 0));

        // ── Top Bar (y = 8..70) ──────────────────────────────────────────────
        self.p.dot(134, 39, 22., t.rail);
        self.p.icon(Icon::Back, 134, 39, 24, t.key);
        self.add(Area(104, 8, 60, 62), Act::Show(Page::Home));

        // Source pill
        let pill_r = Area(174, 15, 286, 48);
        self.p.block(pill_r, 24, t.rail);
        self.p.icon(
            if disc_active {
                Icon::Symbol('\u{e019}')
            } else {
                Icon::Source(src.min(5))
            },
            pill_r.0 + 24,
            pill_r.cy(),
            22,
            t.key,
        );
        self.p.left(
            Area(pill_r.0 + 46, pill_r.1, pill_r.2 - 56, pill_r.3),
            heading,
            20,
            t.text,
        );

        // Pioneer button on top bar whenever in native factory_home
        if m.factory_home {
            let r = Area(474, 8, 146, 62);
            self.p.block(Area(r.0, r.cy() - 24, r.2, 48), 24, t.shade);
            self.p.icon(Icon::Back, r.0 + 24, r.cy(), 22, t.on_shade);
            self.p.label(
                Area(r.0 + 38, r.1, r.2 - 46, r.3),
                "Pioneer",
                17,
                t.on_shade,
            );
            self.add(
                r,
                if interactive_native && !disc_active {
                    Act::OpenPioneerSource
                } else {
                    Act::Pioneer
                },
            );
        }

        let opt_r = Area(630, 8, 182, 62);
        self.p
            .block(Area(opt_r.0, opt_r.cy() - 24, opt_r.2, 48), 24, t.rail);
        self.p.label(opt_r, options, 17, t.key);
        self.add(opt_r, Act::OpenSourceSetting(page));

        // ── Full-Height Split Media Deck (y = 84..468) ───────────────────────
        let slot = (0..6).find(|&i| m.settings.mixer.source_at(i) as u8 == src);
        if disc_active {
            self.native_disc(m);
        } else {
            match (src, live) {
                (3, Some(n)) if m.factory_home && n.caps == 0 => self.native_tuner(m, n, slot),
                (2 | 4, Some(n)) if m.factory_home && n.caps == 0 => {
                    self.native_track(m, src, n, slot)
                }
                (5, Some(_)) if m.factory_home => {
                    self.draw_album_art(5, "AUX", "Line Input", "AUX · Active", true, 1);
                    self.p
                        .left(Area(372, 108, 440, 42), "AUX active on Pioneer", 27, t.text);
                    self.p.note(
                        Area(372, 158, 440, 36),
                        "Control playback on the connected device or Pioneer.",
                        17,
                    );
                    self.native_deck_actions("Open AUX", slot, 276);
                    self.draw_audio_chip(m, "Line input · Pioneer", Area(372, 404, 440, 56));
                }
                (3, Some(n)) => self.tuner(n),
                (4, Some(n)) if m.factory_home => self.native_usb_track(m, n),
                (2 | 4, Some(n)) => self.track(m, src, n),
                _ => {
                    if m.factory_home && live.is_none() {
                        let reported_unavailable = m
                            .now
                            .as_ref()
                            .is_some_and(|v| v.state == 0 && v.source == u32::from(src));
                        let (title, note, chip) = if reported_unavailable {
                            match src {
                                2 => (
                                    "Bluetooth unavailable",
                                    "Connect a phone or enable BT audio in Pioneer.",
                                    "Bluetooth · Offline",
                                ),
                                3 => (
                                    "Radio unavailable",
                                    "Tuner is unavailable or locked out right now.",
                                    "Radio · Offline",
                                ),
                                4 => (
                                    "USB audio unavailable",
                                    "Connect a USB drive not used by Android Auto.",
                                    "USB · Offline",
                                ),
                                _ => (
                                    "AUX unavailable",
                                    "Check the AUX cable or enable AUX in Pioneer.",
                                    "AUX · Offline",
                                ),
                            }
                        } else {
                            (
                                "Waiting for Pioneer",
                                "Opening source if available, or tap Pioneer below.",
                                "Connecting…",
                            )
                        };
                        self.draw_album_art(src, title, "", chip, false, 0);
                        self.p.left(Area(372, 108, 440, 42), title, 27, t.text);
                        self.p.note(Area(372, 158, 440, 36), note, 17);
                        self.native_deck_actions("Try again", slot, 276);
                        self.draw_audio_chip(m, "", Area(372, 404, 440, 56));
                    } else {
                        let (title, note, chip) = match (src, live) {
                            (5, Some(_)) => (
                                "Line input active",
                                "Use the connected device to control playback.",
                                "AUX · Active",
                            ),
                            (5, _) => (
                                "No AUX signal",
                                "Check the cable and volume on the source device.",
                                "AUX · Idle",
                            ),
                            (2, _) => (
                                "Waiting for Bluetooth",
                                "Choose a paired device to start playback.",
                                "Bluetooth · Ready",
                            ),
                            (3, _) => (
                                "Tuner unavailable",
                                "Stations appear when the radio reports a signal.",
                                "Radio · Idle",
                            ),
                            _ => (
                                "Waiting for USB audio",
                                "Connect a compatible storage device to play.",
                                "USB · Ready",
                            ),
                        };
                        self.draw_album_art(
                            src,
                            title,
                            "",
                            chip,
                            src == 5 && live.is_some(),
                            0,
                        );
                        self.p.left(Area(372, 140, 440, 44), title, 28, t.text);
                        self.p.note(Area(372, 192, 440, 38), note, 18);
                        self.draw_audio_chip(m, "", Area(372, 404, 440, 56));
                    }
                }
            }
        }

        // ── Compact Volume Pod tucked under Album Art (x=112..356, y=380..468)
        self.compact_volume_pod(m);
    }

    fn native_deck_actions(&mut self, retry_label: &str, slot: Option<usize>, y: i32) {
        let t = self.p.t;
        if let Some(i) = slot {
            let open_r = Area(372, y, 212, 84);
            self.p
                .block(Area(open_r.0, open_r.cy() - 34, open_r.2, 68), 30, t.key);
            self.p.label(open_r, retry_label, 19, t.on_key);
            self.add(open_r, Act::Source(i));

            let pio_r = Area(600, y, 212, 84);
            self.p
                .block(Area(pio_r.0, pio_r.cy() - 34, pio_r.2, 68), 30, t.shade);
            self.p
                .icon(Icon::Back, pio_r.0 + 28, pio_r.cy(), 22, t.on_shade);
            self.p.label(
                Area(pio_r.0 + 42, pio_r.1, pio_r.2 - 50, pio_r.3),
                "Open Pioneer",
                17,
                t.on_shade,
            );
            self.add(pio_r, Act::Pioneer);
        } else {
            let pio_r = Area(372, y, 268, 84);
            self.p
                .block(Area(pio_r.0, pio_r.cy() - 34, pio_r.2, 68), 30, t.shade);
            self.p
                .icon(Icon::Back, pio_r.0 + 32, pio_r.cy(), 22, t.on_shade);
            self.p.label(
                Area(pio_r.0 + 46, pio_r.1, pio_r.2 - 56, pio_r.3),
                "Return to Pioneer",
                18,
                t.on_shade,
            );
            self.add(pio_r, Act::Pioneer);
        }
    }

    fn folder_browse_bar(&mut self, y: i32, h: i32) {
        let t = self.p.t;
        let vis_h = (h - 8).max(48);
        let rad = (vis_h / 2).min(26);
        for (r, label, act, shaded) in [
            (Area(372, y, 134, h), "Folder -", Act::FolderStep(-1), false),
            (
                Area(518, y, 148, h),
                "Browse / List",
                Act::MediaList,
                true,
            ),
            (Area(678, y, 134, h), "Folder +", Act::FolderStep(1), false),
        ] {
            self.p.block(
                Area(r.0, r.cy() - vis_h / 2, r.2, vis_h),
                rad,
                if shaded { t.shade } else { t.rail },
            );
            self.p
                .label(r, label, 16, if shaded { t.on_shade } else { t.key });
            self.add(r, act);
        }
    }

    fn media_meta_line(m: &Panel, modes: u32) -> String {
        let mut parts: Vec<String> = Vec::new();
        if let Some(tel) = &m.telemetry {
            let folder = tel.media_folder_str();
            if !folder.is_empty() {
                parts.push(short(folder, 22));
            }
            let rpt = repeat_label(tel.media_repeat);
            if !rpt.is_empty() {
                parts.push(rpt.into());
            } else if modes & media::REPEAT != 0 {
                parts.push("Repeat".into());
            }
            if tel.media_shuffle == 2 || modes & media::SHUFFLE != 0 {
                parts.push("Shuffle".into());
            }
        } else {
            if modes & media::REPEAT != 0 {
                parts.push("Repeat".into());
            }
            if modes & media::SHUFFLE != 0 {
                parts.push("Shuffle".into());
            }
        }
        parts.join("  ·  ")
    }

    fn draw_seek_bar(&mut self, n: &Now) {
        let t = self.p.t;
        if n.duration_ms != 0 {
            let fill =
                (SEEK_WIDTH as u64 * u64::from(n.position_ms) / u64::from(n.duration_ms)) as i32;
            let bar_y = 196;
            self.p
                .block(Area(SEEK_LEFT, bar_y, SEEK_WIDTH, 10), 5, t.track);
            if fill > 0 {
                self.p.block(Area(SEEK_LEFT, bar_y, fill, 10), 5, t.key);
            }
            let knob_x = SEEK_LEFT + fill;
            let seekable = n.command(Seek, 144).is_some();
            if seekable {
                self.p
                    .dot(knob_x, bar_y + 5, 16., tint(t.key, t.canvas, 28));
                self.p.dot(knob_x, bar_y + 5, 10., t.key);
                self.add(Area(SEEK_LEFT, 170, SEEK_WIDTH, 62), Act::Media(Seek));
            } else {
                self.p.dot(knob_x, bar_y + 5, 7., t.key);
            }
            self.p
                .note(Area(SEEK_LEFT, 222, 120, 24), &clock(n.position_ms), 16);
            self.p.text(
                Area(SEEK_LEFT + SEEK_WIDTH - 120, 222, 120, 24),
                &clock(n.duration_ms),
                16,
                t.hint,
                false,
                true,
            );
        } else {
            let pill = Area(SEEK_LEFT, 184, 156, 36);
            self.p.block(pill, 18, t.rail);
            self.p.dot(pill.0 + 18, pill.cy(), 5., t.key);
            self.p.left(
                Area(pill.0 + 32, pill.1, pill.2 - 40, pill.3),
                "Live audio",
                15,
                t.key,
            );
        }
    }

    /// Big primary media transport row (`Previous`, huge `Play/Pause` pill FAB, `Next`)
    /// spanning the full right column (`x = 372..812`).
    fn draw_primary_transport(&mut self, n: &Now, y: i32, h: i32) {
        let t = self.p.t;
        let play = n.state == media::PLAYING;
        let side_h = (h - 8).max(64);
        let fab_h = (h - 4).max(70);

        // Previous (`372..486`)
        if n.command(Previous, 0).is_some() {
            let r = Area(372, y, 114, h);
            self.p
                .block(Area(r.0, r.cy() - side_h / 2, r.2, side_h), 32, t.rail);
            self.draw_skip_icon(r.cx(), r.cy(), false, t.text);
            self.add(r, Act::Media(Previous));
        }

        // Play / Pause HUGE pill FAB (`500..684`)
        let toggle = if play { Pause } else { Play };
        let fab = Area(500, y, 184, h);
        if n.command(toggle, 0).is_some() {
            if play {
                // Subtle tonal outer halo ring around the active Pause FAB so the deck breathes.
                let grow = [0i32, 1, 2, 3, 2, 1, 0, 1][((n.position_ms / 250) as usize) & 7];
                let halo_w = fab.2 + 4 + grow * 2;
                let halo_h = (fab_h + 4 + grow * 2).min(h + 2);
                let halo_r = Area(
                    fab.cx() - halo_w / 2,
                    fab.cy() - halo_h / 2,
                    halo_w,
                    halo_h,
                );
                let blend = if t.contrast {
                    28
                } else {
                    18 + (grow as u32) * 4
                };
                self.p
                    .block(halo_r, halo_h / 2, tint(t.key, t.canvas, blend));
            }
            self.p
                .block(Area(fab.0, fab.cy() - fab_h / 2, fab.2, fab_h), 36, t.key);
            if play {
                self.draw_pause_icon(fab.0 + 48, fab.cy(), t.on_key);
                self.p.left(
                    Area(fab.0 + 74, fab.1, 96, fab.3),
                    "Pause",
                    24,
                    t.on_key,
                );
            } else {
                self.draw_play_icon(fab.0 + 56, fab.cy(), 28, t.on_key);
                self.p.left(
                    Area(fab.0 + 84, fab.1, 86, fab.3),
                    "Play",
                    24,
                    t.on_key,
                );
            }
            self.add(fab, Act::Media(toggle));
        } else {
            self.p
                .block(Area(fab.0, fab.cy() - side_h / 2, fab.2, side_h), 32, t.rail);
            self.p.label(
                fab,
                if play {
                    "Playing"
                } else if n.state == media::PAUSED {
                    "Paused"
                } else {
                    "Ready"
                },
                20,
                t.hint,
            );
        }

        // Next (`698..812`)
        if n.command(Next, 0).is_some() {
            let r = Area(698, y, 114, h);
            self.p
                .block(Area(r.0, r.cy() - side_h / 2, r.2, side_h), 32, t.rail);
            self.draw_skip_icon(r.cx(), r.cy(), true, t.text);
            self.add(r, Act::Media(Next));
        }
    }

    /// Generous Shuffle & Repeat toggle pills (`x = 372..584` and `x = 600..812`).
    fn draw_mode_pills(&mut self, n: &Now, y: i32, h: i32) {
        let t = self.p.t;
        let vis_h = (h - 8).max(48);
        let rad = (vis_h / 2).min(26);

        if n.command(Shuffle, 0).is_some() {
            let on = n.modes & media::SHUFFLE != 0;
            let r = Area(372, y, 212, h);
            let fg = if on { t.on_shade } else { t.text };
            self.p.block(
                Area(r.0, r.cy() - vis_h / 2, r.2, vis_h),
                rad,
                if on { t.shade } else { t.rail },
            );
            self.draw_shuffle_icon(r.0 + 62, r.cy(), if on { t.on_shade } else { t.hint });
            self.p
                .left(Area(r.0 + 88, r.1, r.2 - 100, r.3), "Shuffle", 18, fg);
            self.add(r, Act::Media(Shuffle));
        }

        if n.command(Repeat, 0).is_some() {
            let on = n.modes & media::REPEAT != 0;
            let r = Area(600, y, 212, h);
            let fg = if on { t.on_shade } else { t.text };
            self.p.block(
                Area(r.0, r.cy() - vis_h / 2, r.2, vis_h),
                rad,
                if on { t.shade } else { t.rail },
            );
            self.draw_repeat_icon(r.0 + 62, r.cy(), if on { t.on_shade } else { t.hint });
            self.p
                .left(Area(r.0 + 88, r.1, r.2 - 100, r.3), "Repeat", 18, fg);
            self.add(r, Act::Media(Repeat));
        }
    }

    fn track(&mut self, m: &Panel, src: u8, n: &Now) {
        let t = self.p.t;
        let play = n.state == media::PLAYING;
        let fallback = if src == 2 {
            "Bluetooth audio"
        } else {
            "USB audio"
        };
        let title = if n.title().is_empty() {
            fallback
        } else {
            n.title()
        };
        let caption = if !n.artist().is_empty() {
            n.artist()
        } else if play {
            "Playing"
        } else if n.state == media::PAUSED {
            "Paused"
        } else {
            "Ready"
        };
        let chip = format!(
            "{} · {}",
            if src == 2 { "Bluetooth" } else { "USB" },
            if play {
                "Playing"
            } else if n.state == media::PAUSED {
                "Paused"
            } else {
                "Ready"
            }
        );
        self.draw_album_art(src, title, caption, &chip, play, n.position_ms / 250);

        self.p
            .left(Area(372, 84, 440, 42), &short(title, 26), 28, t.text);
        self.p.text(
            Area(372, 130, 440, 32),
            &short(caption, 36),
            19,
            t.hint,
            false,
            false,
        );
        self.draw_seek_bar(n);
        self.draw_primary_transport(n, 262, 100);

        let has_modes = n.command(Shuffle, 0).is_some() || n.command(Repeat, 0).is_some();
        if has_modes {
            self.draw_mode_pills(n, 396, 72);
        } else {
            let meta = Self::media_meta_line(m, n.modes);
            self.draw_audio_chip(m, &meta, Area(372, 404, 440, 56));
        }
    }

    fn native_usb_track(&mut self, m: &Panel, n: &Now) {
        let t = self.p.t;
        let play = n.state == media::PLAYING;
        let title = if n.title().is_empty() {
            "USB audio"
        } else {
            n.title()
        };
        let artist = if !n.artist().is_empty() {
            short(n.artist(), 34)
        } else if play {
            "Playing".into()
        } else if n.state == media::PAUSED {
            "Paused".into()
        } else {
            "Ready".into()
        };
        let meta = Self::media_meta_line(m, n.modes);
        let subtitle = if meta.is_empty() {
            artist.clone()
        } else {
            format!("{artist}  ·  {meta}")
        };
        let chip = if play {
            "USB · Playing"
        } else if n.state == media::PAUSED {
            "USB · Paused"
        } else {
            "USB · Audio"
        };
        self.draw_album_art(4, title, &artist, chip, play, n.position_ms / 250);

        self.p
            .left(Area(372, 84, 440, 42), &short(title, 26), 28, t.text);
        self.p.text(
            Area(372, 130, 440, 32),
            &short(&subtitle, 40),
            18,
            t.hint,
            false,
            false,
        );
        self.draw_seek_bar(n);

        let has_modes = n.command(Shuffle, 0).is_some() || n.command(Repeat, 0).is_some();
        if has_modes {
            self.draw_primary_transport(n, 246, 84);
            self.draw_mode_pills(n, 338, 58);
            self.folder_browse_bar(404, 64);
        } else {
            self.draw_primary_transport(n, 262, 100);
            self.folder_browse_bar(396, 72);
        }
    }

    fn native_track(&mut self, m: &Panel, src: u8, n: &Now, slot: Option<usize>) {
        let t = self.p.t;
        let play = n.state == media::PLAYING;
        let state_text = if play {
            "Playing on Pioneer"
        } else if n.state == media::PAUSED {
            "Paused on Pioneer"
        } else {
            "Ready on Pioneer"
        };
        let fallback_title = if src == 2 {
            "Bluetooth audio"
        } else {
            "USB audio"
        };
        let title = if n.title().is_empty() {
            fallback_title
        } else {
            n.title()
        };
        let subtitle = if !n.artist().is_empty() {
            short(n.artist(), 36)
        } else {
            state_text.into()
        };
        let chip = format!(
            "{} · {}",
            if src == 2 { "Bluetooth" } else { "USB" },
            if play { "Playing" } else { "Pioneer" }
        );
        self.draw_album_art(src, title, &subtitle, &chip, play, n.position_ms / 250);

        self.p
            .left(Area(372, 92, 440, 42), &short(title, 26), 28, t.text);
        self.p.text(
            Area(372, 138, 440, 34),
            &subtitle,
            19,
            t.hint,
            false,
            false,
        );
        if src == 4 && m.telemetry.is_some() {
            let meta = Self::media_meta_line(m, n.modes);
            if !meta.is_empty() {
                self.p
                    .left(Area(372, 182, 440, 30), &short(&meta, 38), 16, t.key);
            }
            self.native_deck_actions("Open Pioneer", slot, 270);
            self.folder_browse_bar(396, 72);
        } else {
            let note = if !n.artist().is_empty() {
                format!("{state_text} · Control in Pioneer")
            } else {
                "Read-only status · Control playback in Pioneer".into()
            };
            self.p.note(Area(372, 184, 440, 34), &note, 16);
            self.native_deck_actions("Open Pioneer", slot, 276);
            self.draw_audio_chip(m, "", Area(372, 404, 440, 56));
        }
    }

    fn native_disc(&mut self, m: &Panel) {
        let t = self.p.t;
        let (title, status, meta, playing, can_open, chip) = match &m.telemetry {
            Some(tel) => {
                let folder = tel.media_folder_str();
                let form = tel.disc_form_label();
                let title = if !folder.is_empty() {
                    short(folder, 26)
                } else {
                    form.into()
                };
                let status = format!("{form}  ·  {}", tel.disc_state_label());
                let meta = Self::media_meta_line(m, 0);
                let chip = format!("{form} · {}", tel.disc_state_label());
                (
                    title,
                    status,
                    meta,
                    tel.front_source == 6,
                    tel.disc_avail != 0 && tel.front_source != 6,
                    chip,
                )
            }
            None => (
                "Disc".into(),
                "Waiting for disc telemetry".into(),
                String::new(),
                false,
                false,
                "Audio CD".into(),
            ),
        };
        self.draw_album_art(6, &title, &status, &chip, playing, 2);

        self.p.left(Area(372, 92, 440, 42), &title, 28, t.text);
        self.p
            .text(Area(372, 138, 440, 34), &status, 19, t.hint, false, false);
        if !meta.is_empty() {
            self.p
                .left(Area(372, 178, 440, 30), &short(&meta, 38), 16, t.key);
        }

        if can_open {
            let play_r = Area(372, 270, 212, 84);
            self.p
                .block(Area(play_r.0, play_r.cy() - 34, play_r.2, 68), 30, t.key);
            self.p.label(play_r, "Play Disc", 19, t.on_key);
            self.add(play_r, Act::DiscOpen);

            let pio_r = Area(600, 270, 212, 84);
            self.p
                .block(Area(pio_r.0, pio_r.cy() - 34, pio_r.2, 68), 30, t.shade);
            self.p
                .icon(Icon::Back, pio_r.0 + 28, pio_r.cy(), 22, t.on_shade);
            self.p.label(
                Area(pio_r.0 + 42, pio_r.1, pio_r.2 - 50, pio_r.3),
                "Open Pioneer",
                17,
                t.on_shade,
            );
            self.add(pio_r, Act::Pioneer);
        } else {
            let label = if playing {
                "Disc playing on Pioneer"
            } else {
                "Open Disc in Pioneer"
            };
            self.p.note(Area(372, 220, 440, 28), label, 16);
            let pio_r = Area(372, 270, 268, 84);
            self.p
                .block(Area(pio_r.0, pio_r.cy() - 34, pio_r.2, 68), 30, t.shade);
            self.p
                .icon(Icon::Back, pio_r.0 + 32, pio_r.cy(), 22, t.on_shade);
            self.p.label(
                Area(pio_r.0 + 46, pio_r.1, pio_r.2 - 56, pio_r.3),
                "Return to Pioneer",
                18,
                t.on_shade,
            );
            self.add(pio_r, Act::Pioneer);
        }
        self.folder_browse_bar(396, 72);
    }

    fn native_tuner(&mut self, m: &Panel, n: &Now, slot: Option<usize>) {
        let t = self.p.t;
        let band = ["FM1", "FM2", "FM3", "AM"][n.band as usize];
        let unit = if n.band == 3 { "kHz" } else { "MHz" };
        let station = if n.title().is_empty() {
            format!("{band}  ·  {unit}")
        } else {
            format!("{}  ·  {unit}", short(n.title(), 24))
        };
        let freq = frequency(n.khz);
        let chip = format!("{band} · {freq} {unit}");
        let tick = if n.position_ms != 0 {
            n.position_ms / 250
        } else {
            1
        };
        self.draw_album_art(3, n.title(), &freq, &chip, n.state == media::PLAYING, tick);

        self.p
            .text(Area(372, 92, 440, 32), &station, 19, t.hint, false, false);
        self.p.left(Area(372, 130, 440, 78), &freq, 62, t.text);
        self.p.note(
            Area(372, 218, 440, 30),
            "Read-only tuner status · Control tuning in Pioneer",
            16,
        );
        self.native_deck_actions("Open Radio", slot, 276);
        self.draw_audio_chip(m, "", Area(372, 404, 440, 56));
    }

    fn tuner(&mut self, n: &Now) {
        let t = self.p.t;
        let band = ["FM1", "FM2", "FM3", "AM"][n.band as usize];
        let unit = if n.band == 3 { "kHz" } else { "MHz" };
        let station = if n.title().is_empty() {
            format!("{band}  ·  {unit}")
        } else {
            format!("{}  ·  {unit}", short(n.title(), 24))
        };
        let freq = frequency(n.khz);
        let chip = format!("{band} · {freq} {unit}");
        let tick = if n.position_ms != 0 {
            n.position_ms / 250
        } else {
            1
        };
        self.draw_album_art(3, n.title(), &freq, &chip, n.state == media::PLAYING, tick);

        // Station + large frequency + big Step - / Step + buttons (y = 84..190)
        self.p
            .label(Area(372, 84, 440, 26), &station, 18, t.hint);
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
            self.p
                .block(r, 20, if active { t.shade } else { t.rail });
            self.p.label(
                Area(x, y + 8, 138, 22),
                &format!("P{}", slot + 1),
                14,
                if active { t.on_shade } else { t.hint },
            );
            self.p
                .label(Area(x, y + 32, 138, 38), &frequency(khz), 22, ink);
            let control = Recall(slot as u8);
            if n.command(control, 0).is_some() {
                self.add(r, Act::Media(control));
            }
        }
    }
}
