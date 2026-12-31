//! Selection is bound to both the playback session and the controller's
//! immutable four-row page. Never convert a touch coordinate to a file ID.
use super::*;
use crate::bridge::{
    MediaPage, AVH_ACT_LIST_BACK, AVH_ACT_LIST_PLAY, AVH_ACT_LIST_SCROLL, AVH_ACT_LIST_UP,
};

impl Home {
    pub(super) fn clear_file_requests(&mut self) {
        self.native_actions.retain(|a| {
            !matches!(
                a.0,
                AVH_ACT_MEDIA_LIST
                    | AVH_ACT_LIST_SCROLL
                    | AVH_ACT_LIST_PLAY
                    | AVH_ACT_LIST_BACK
                    | AVH_ACT_LIST_UP
            )
        });
    }

    pub(super) fn file_action(&mut self, act: Act) -> i32 {
        let Some(front) = self.panel.media_front() else {
            return 0;
        };
        if !self.panel.media_browser
            || !self.panel.can_browse_media()
            || !self
                .panel
                .now
                .as_ref()
                .is_some_and(|n| n.session == self.session)
        {
            return 0;
        }
        let source = (self.session as i32, i32::from(front));
        let current = self.panel.files.as_deref();
        if act == Act::FileBack {
            if current.is_some() {
                self.clear_file_requests();
                self.queue_native_action(AVH_ACT_LIST_BACK, source.0, source.1);
                self.panel.files = None;
                return self.paint();
            }
            return 0;
        }
        let request = match act {
            Act::MediaList => (AVH_ACT_MEDIA_LIST, source.0, source.1),
            Act::FileUp(ticket) => {
                if !current.is_some_and(|p| p.parent != 0 && p.accepts(ticket, self.session, front))
                {
                    return 0;
                }
                (AVH_ACT_LIST_UP, 0, ticket as i32)
            }
            Act::FilePage(dir, ticket) => {
                let Some(page) = current.filter(|p| p.accepts(ticket, self.session, front)) else {
                    return 0;
                };
                if !((dir == -1 && page.prev == 1) || (dir == 1 && page.next == 1)) {
                    return 0;
                }
                (AVH_ACT_LIST_SCROLL, i32::from(dir), ticket as i32)
            }
            Act::FilePlay(row, ticket) => {
                let Some(page) = current.filter(|p| p.accepts(ticket, self.session, front)) else {
                    return 0;
                };
                if !page
                    .rows
                    .get(usize::from(row))
                    .is_some_and(|r| r.folder != 0 && r.current == 0 && matches!(r.kind, 1 | 3))
                {
                    return 0;
                }
                (AVH_ACT_LIST_PLAY, i32::from(row), ticket as i32)
            }
            _ => return 0,
        };
        self.clear_file_requests();
        let status = if self.panel.update_source() == Ok(front) {
            self.queue_native_action(request.0, request.1, request.2);
            1
        } else {
            3
        };
        self.panel.files = Some(Arc::new(MediaPage {
            session: self.session,
            front,
            status,
            ..MediaPage::default()
        }));
        self.paint()
    }

    #[cfg(any(test, target_os = "none"))]
    pub(super) fn receive_files(&mut self, page: MediaPage) -> i32 {
        if !self.panel.media_browser
            || self.panel.files.is_none()
            || !self.panel.can_browse_media()
            || self.panel.media_front() != Some(page.front)
            || self.session != page.session
            || self.session == 0
        {
            return 0;
        }
        if self.panel.files.as_deref() == Some(&page) {
            return 0;
        }
        self.cancel();
        self.clear_file_requests();
        self.panel.files = match page.status {
            4 => None,
            2 if self.panel.update_source() == Ok(page.front) && page.valid_rows() => {
                Some(Arc::new(page))
            }
            _ => Some(Arc::new(MediaPage {
                front: page.front,
                session: page.session,
                status: match page.status {
                    1 | 5 => page.status,
                    _ => 3,
                },
                ..MediaPage::default()
            })),
        };
        self.paint()
    }
}

impl MediaPage {
    fn accepts(&self, ticket: u32, session: u32, front: u8) -> bool {
        self.status == 2
            && ticket != 0
            && self.ticket == ticket
            && self.session == session
            && self.front == front
            && self.valid_rows()
    }

    fn valid_rows(&self) -> bool {
        if self.ticket == 0
            || !(1..=9999).contains(&self.folder)
            || self.parent > 9999
            || self.parent == self.folder
            || (self.folder == 1 && self.parent != 0)
            || self.first == 0
            || self.first > self.total
            || self.total > 999_999
            || self.prev != u8::from(self.first > 1)
            || self.next != u8::from(self.first + 3 < self.total)
        {
            return false;
        }
        self.rows.iter().enumerate().all(|(i, row)| {
            if self.first + i as u32 > self.total {
                return row.kind == 0;
            }
            match row.kind {
                1 => {
                    row.number == 0
                        && row.current == 0
                        && row.folder != self.folder
                        && (row.folder == 0 || (2..=9999).contains(&row.folder))
                }
                3 => {
                    row.folder == self.folder
                        && (1..65535).contains(&row.number)
                        && row.current <= 1
                }
                _ => false,
            }
        })
    }
}
