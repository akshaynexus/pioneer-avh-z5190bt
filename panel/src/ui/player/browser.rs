//! Browse by changing the playing item. The stock list buffer can still
//! contain tuner rows after a switch (see tools/sources-check.rs). Only
//! update the labels when the receiver reports the current folder and track.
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
    fn pioneer_media_button(&mut self, r: Area, disc: bool) {
        let t = self.p.t;
        self.p.block(Area(r.0, r.cy() - 24, r.2, 48), 24, t.rail);
        // On disc the stock action returns to the source screen. The user
        // can open List there. Only USB sends a list request directly.
        self.p.label(
            r,
            if disc { "Pioneer disc" } else { "Pioneer list" },
            18,
            t.text,
        );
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
        self.pioneer_media_button(Area(620, 7, 184, 64), m.disc_view);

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
            if m.disc_view {
                "For the full list, open List on the Pioneer disc screen."
            } else {
                "Changing the folder or track changes playback."
            },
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
