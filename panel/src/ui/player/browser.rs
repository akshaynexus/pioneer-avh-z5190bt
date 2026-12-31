//! Keep direct skip controls available when the list service has no data.
//! A list ticket identifies a complete receiver page, never just a row index.
use super::*;
use crate::bridge::{NativeTelemetry, AVH_PROJ_AA_CALL};

impl Panel {
    /// Slot four is shared. A Now report alone cannot identify the drive.
    pub(crate) fn media_front(&self) -> Option<u8> {
        let t = self.telemetry.as_ref()?;
        if !self.factory_home
            || self.settings.mixer.active_source() != 4
            || t.ext_mode != 0
            || t.carplay_raw > 3
            || t.aap_connected > 1
            || (t.carplay_raw == 1 && t.aap_connected == 1)
            || t.bt_hfp_state >= 2
            || t.proj_audio_focus & AVH_PROJ_AA_CALL != 0
        {
            return None;
        }
        match (self.disc_view, t.front_source) {
            (true, 6) if t.disc_active() => Some(6),
            (false, 16) if t.usb_dev_type <= 4 => Some(16),
            _ => None,
        }
    }

    pub(crate) fn can_browse_media(&self) -> bool {
        self.page == Page::Player
            && self.media_front().is_some()
            && self.telemetry.as_ref().is_some_and(|t| {
                !self.disc_view
                    || (matches!(t.disc_form, 2..=6 | 13 | 14)
                        && !matches!(t.disc_state, 0 | 2 | 10 | 13))
            })
            && self.now.as_ref().is_some_and(|n| {
                n.source == 4 && n.session != 0 && n.item != 0 && n.command(Next, 0).is_some()
            })
    }

    pub(crate) fn media_has_folders(&self) -> bool {
        !self.disc_view
            || self
                .telemetry
                .as_ref()
                .is_some_and(|t| matches!(t.disc_form, 3..=6 | 13))
    }
}

impl Frame {
    pub(super) fn file_page(&mut self, m: &Panel, page: &crate::bridge::MediaPage) {
        let t = self.p.t;
        let back = Area(108, 7, 64, 64);
        self.p.dot(back.cx(), back.cy(), 24., t.rail);
        self.p.icon(Icon::Back, back.cx(), back.cy(), 28, t.text);
        self.add(back, Act::FileBack);
        self.p.left(
            Area(188, 7, 242, 64),
            if m.disc_view {
                "Disc tracks"
            } else {
                "USB files"
            },
            28,
            t.text,
        );
        if page.status != 2 || m.update_source().is_err() {
            let (title, note) = match m.update_source() {
                Err(reason) => (
                    reason,
                    "The list will be available again when the receiver is ready.",
                ),
                Ok(_) if page.status == 1 => {
                    ("Reading the list…", "You can go back while the list loads.")
                }
                Ok(_) if page.status == 5 => (
                    "Playback changed",
                    "Refresh to see the current folder and track.",
                ),
                Ok(_) => (
                    "No file list available",
                    "You can still skip tracks from the player.",
                ),
            };
            self.p.label(Area(126, 180, 670, 48), title, 26, t.text);
            self.p.label(Area(126, 230, 670, 42), note, 18, t.hint);
            if page.status != 1 && m.update_source().is_ok() {
                let refresh = Area(350, 312, 220, 64);
                self.p.block(refresh, 32, t.shade);
                self.p.label(refresh, "Refresh", 20, t.on_shade);
                self.add(refresh, Act::MediaList);
            }
            return;
        }
        if page.parent != 0 {
            let r = Area(426, 7, 144, 64);
            self.p.block(Area(r.0, r.cy() - 24, r.2, 48), 24, t.rail);
            self.p.label(r, "Up a folder", 18, t.key);
            self.add(r, Act::FileUp(page.ticket));
        }
        let last = page.total.min(page.first + 3);
        self.p.label(
            Area(574, 7, 234, 64),
            &format!("{}–{last} of {}", page.first, page.total),
            18,
            t.hint,
        );
        for (index, row) in page.rows.iter().enumerate() {
            if row.kind == 0 {
                break;
            }
            let r = Area(116, 83 + 76 * index as i32, 688, 72);
            let active = row.current == 1;
            let color = if active { t.on_shade } else { t.text };
            self.p.block(r, 18, if active { t.shade } else { t.rail });
            let name = crate::bridge::cstr_clean(&row.name);
            let name = if name.is_empty() {
                if row.kind == 1 && row.folder == 0 {
                    "Folder".into()
                } else if row.kind == 1 {
                    format!("Folder {}", row.folder)
                } else {
                    format!("Track {}", row.number)
                }
            } else {
                short(name, 31)
            };
            if active {
                self.p.icon(Icon::Bands, 160, r.cy(), 26, color);
            } else {
                self.p.label(
                    Area(122, r.1, 76, r.3),
                    &format!("{}", page.first + index as u32),
                    17,
                    t.hint,
                );
            }
            self.p.left(Area(210, r.1, 475, r.3), &name, 21, color);
            if row.kind == 3 {
                self.p.label(
                    Area(697, r.1, 98, r.3),
                    if active { "Current" } else { "Play" },
                    17,
                    if active { color } else { t.key },
                );
                if !active {
                    self.add(r, Act::FilePlay(index as u8, page.ticket));
                }
            } else if row.folder != 0 {
                self.p.label(Area(697, r.1, 98, r.3), "Open", 17, t.key);
                self.add(r, Act::FilePlay(index as u8, page.ticket));
            } else {
                self.p.label(Area(697, r.1, 98, r.3), "Reading", 17, t.hint);
            }
        }
        for (dir, x, label, enabled) in [
            (-1, 116, "Previous", page.prev),
            (1, 468, "Next", page.next),
        ] {
            let r = Area(x, 402, 336, 62);
            if enabled == 1 {
                self.p.block(r, 31, t.shade);
                self.p.label(r, label, 19, t.on_shade);
                self.add(r, Act::FilePage(dir, page.ticket));
            } else {
                self.p.label(r, label, 19, t.edge);
            }
        }
    }

    fn media_list_button(&mut self, r: Area, disc: bool) {
        let t = self.p.t;
        self.p.block(Area(r.0, r.cy() - 24, r.2, 48), 24, t.rail);
        self.p
            .label(r, if disc { "Track list" } else { "Files" }, 18, t.text);
        self.add(r, Act::MediaList);
    }

    pub(super) fn media_browser(&mut self, m: &Panel, n: &Now, tel: &NativeTelemetry) {
        let t = self.p.t;
        let back = Area(108, 7, 64, 64);
        self.p.dot(back.cx(), back.cy(), 24., t.rail);
        self.p.icon(Icon::Back, back.cx(), back.cy(), 28, t.text);
        self.add(back, Act::BrowseMedia(false));
        self.p.left(
            Area(188, 7, 378, 64),
            if m.disc_view {
                "Browse disc"
            } else {
                "Browse USB"
            },
            28,
            t.text,
        );
        self.media_list_button(Area(620, 7, 184, 64), m.disc_view);

        let folder = tel.media_folder_str();
        let folders = m.media_has_folders();
        self.p.block(Area(116, 84, 688, 114), 28, t.rail);
        self.p.label(
            Area(230, 95, 460, 32),
            if folders {
                "Folder"
            } else {
                tel.disc_form_label()
            },
            18,
            t.key,
        );
        let name = match (folder, folders) {
            ("", true) => "Folder name unavailable",
            ("", false) => "Album name unavailable",
            _ => folder,
        };
        self.p
            .label(Area(230, 128, 460, 48), &short(name, 32), 24, t.text);

        self.p.block(Area(116, 210, 688, 150), 28, t.rail);
        self.p.label(Area(230, 220, 460, 32), "Track", 18, t.key);
        let title = if n.title().is_empty() {
            "Track name unavailable"
        } else {
            n.title()
        };
        self.p
            .label(Area(230, 254, 460, 46), &short(title, 30), 28, t.text);
        self.p
            .label(Area(230, 303, 460, 34), &short(n.artist(), 38), 19, t.hint);

        for (x, step, icon, action) in [
            (172, -1, Icon::Previous, Previous),
            (748, 1, Icon::Next, Next),
        ] {
            if folders {
                self.p.dot(x, 141, 32., t.shade);
                self.p.icon(icon, x, 141, 32, t.on_shade);
                self.add(Area(x - 48, 93, 96, 96), Act::FolderStep(step));
            }
            self.p.dot(x, 285, 32., t.shade);
            self.draw_skip_icon(x, 285, step > 0, t.on_shade);
            self.add(Area(x - 48, 237, 96, 96), Act::Media(action));
        }

        let (state, toggle) = match n.state {
            media::PLAYING => ("Playing", Pause),
            media::PAUSED => ("Paused", Play),
            _ => ("Ready", Play),
        };
        let status = if n.duration_ms != 0 {
            format!(
                "{state}   {} / {}",
                clock(n.position_ms),
                clock(n.duration_ms)
            )
        } else {
            state.into()
        };
        self.p.left(Area(132, 374, 466, 38), &status, 22, t.text);
        self.p.note(
            Area(132, 414, 466, 36),
            "The arrows change what is playing.",
            17,
        );
        if n.command(toggle, 0).is_some() {
            let r = Area(620, 378, 184, 80);
            self.p.block(Area(r.0, 386, r.2, 64), 32, t.key);
            self.p.label(
                r,
                if toggle == Pause { "Pause" } else { "Play" },
                22,
                t.on_key,
            );
            self.add(r, Act::Media(toggle));
        }
    }
}
