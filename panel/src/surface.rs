//! Application surface for an authorized compositor over inherited pipes.
//! Suspension drops gestures immediately. The owner can switch to the reverse
//! camera or its native UI without this program retaining a display handle.
use crate::{menu, open, refresh, screen::Contact, Frame, Page, Panel, Result};
use avh_state::surface::{reply, Event};
use std::{io, path::Path};

pub mod boot;
mod mapped;
mod phone;
struct Session {
    panel: Panel,
    frame: Option<Frame>,
    input: Contact,
    active: bool,
    pressed: bool,
    minute: i16,
}
impl Session {
    fn new(panel: Panel) -> Self {
        Self {
            frame: Some(panel.render()),
            panel,
            input: Contact::surface(),
            active: false,
            pressed: false,
            minute: menu::minutes(),
        }
    }
    fn frame(&self) -> &Frame {
        self.frame.as_ref().expect("complete surface frame")
    }
    fn redraw(&mut self, preview: Option<(crate::Act, i32)>) {
        // The compositor has finished consuming the previous frame. Keep its
        // 840 × 480 pixel allocation resident across gestures and page changes.
        let pixels = self.frame.take().map(|old| old.p.pixels);
        self.frame = Some(self.panel.preview_into(pixels, preview));
    }
    fn cancel(&mut self) {
        self.input = Contact::surface();
        self.pressed = false;
    }
    fn event(&mut self, event: Event, path: &Path) -> Result<bool> {
        match event {
            Event::Suspend | Event::Close => {
                self.cancel();
                self.active = false;
                return Ok(false);
            }
            Event::Resume => {
                self.active = true;
                self.cancel();
            }
            _ if !self.active => return Ok(false),
            _ => (),
        }
        let mut dirty = event == Event::Resume;
        let before = self.panel.settings.clone();
        let preview = self.input.preview();
        let raw = self.panel.page == Page::Settings && self.panel.menu.calibrating();
        self.input.configure(&self.panel.settings, raw);
        let frame = self.frame.as_ref().expect("complete surface frame");
        match event {
            Event::Poll | Event::Resume => {
                dirty |= refresh(&mut self.panel, None)?;
                let minute = menu::minutes();
                if minute != self.minute {
                    self.minute = minute;
                    dirty |= self.panel.settings.schedule(minute);
                    dirty |= self.panel.clock_visible();
                }
            }
            Event::Down(x, y) if !self.pressed => {
                self.pressed = true;
                self.input.point(x, y, true, frame);
            }
            Event::Move(x, y) if self.pressed => {
                self.input.point(x, y, true, frame);
            }
            Event::Up(x, y) if self.pressed => {
                self.pressed = false;
                if let Some((act, x)) = self.input.point(x, y, false, frame) {
                    if let Some(change) = self.panel.apply_position(act, x, self.input.last_y()) {
                        if let Err(e) = refresh(&mut self.panel, Some(change)) {
                            eprintln!("Receiver unavailable. {e}");
                        }
                    }
                    dirty = true;
                }
            }
            _ => self.cancel(),
        }
        if before != self.panel.settings {
            self.panel.settings.save(path)?;
        }
        if dirty || self.input.preview() != preview {
            self.redraw(self.input.preview());
            Ok(true)
        } else {
            Ok(false)
        }
    }
}
pub fn run(path: &str) -> Result<()> {
    let mut session = Session::new(open(path)?);
    let (mut rx, mut tx) = (io::stdin().lock(), io::stdout().lock());
    while let Some(event) = Event::read(&mut rx)? {
        let changed = session.event(event, Path::new(path))?;
        reply(&mut tx, changed.then(|| session.frame().p.pixels.data()))?;
        if event == Event::Close {
            break;
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::Act;
    #[test]
    fn suspend_cancels_a_press_and_resume_requires_a_new_gesture() {
        let mut s = Session::new(Panel::default());
        let original = s.frame().p.pixels.data().as_ptr();
        let (x, y) = s.frame().center(Act::Show(Page::Eq)).unwrap();
        let (x, y) = (x as u16, y as u16);
        let file =
            std::env::temp_dir().join(format!("avh-surface-{}-settings.json", std::process::id()));
        assert!(!file.exists());
        assert!(!s.event(Event::Down(x, y), &file).unwrap());
        assert!(s.event(Event::Resume, &file).unwrap());
        s.event(Event::Down(x, y), &file).unwrap();
        s.event(Event::Suspend, &file).unwrap();
        assert!(!s.event(Event::Poll, &file).unwrap());
        assert!(s.event(Event::Resume, &file).unwrap());
        assert!(!s.event(Event::Up(x, y), &file).unwrap());
        assert_eq!(s.panel.page, Page::Home);
        s.event(Event::Down(x, y), &file).unwrap();
        assert!(s.event(Event::Up(x, y), &file).unwrap());
        assert_eq!(s.panel.page, Page::Eq);
        assert_eq!(original, s.frame().p.pixels.data().as_ptr());
        assert!(s.frame().p.pixels.data() == s.panel.render().p.pixels.data());
        assert!(!file.exists());
    }
}
