//! Application surface for an authorized compositor over inherited pipes.
//! Suspension drops gestures immediately. The owner can switch to the reverse
//! camera or its native UI without this program retaining a display handle.
use crate::{menu, open, refresh, screen::Contact, Frame, Page, Panel, Result};
use avh_state::surface::{reply, Event};
use std::{io, path::Path};

pub mod boot;
mod mapped;
mod phone;

use avh_panel::draw::Area;
use avh_panel::ui::Damage as Regions;

fn convert(rgba: &[u8], dst: &mut [u8], regions: Option<Regions>) -> io::Result<()> {
    use avh_state::{
        surface::{HEIGHT, WIDTH},
        uyvy,
    };
    let Some(regions) = regions else {
        return uyvy::convert(rgba, dst);
    };
    if rgba.len() != 2 * uyvy::SIZE || dst.len() != uyvy::SIZE {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    for &Area(x, y, w, h) in regions.areas() {
        if x < 0
            || y < 0
            || w <= 0
            || h <= 0
            || x % 2 != 0
            || w % 4 != 0
            || x > WIDTH as i32 - w
            || y > HEIGHT as i32 - h
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        for row in y..y + h {
            let from = row as usize * WIDTH as usize + x as usize;
            let to = from + w as usize;
            uyvy::convert_span(&rgba[4 * from..4 * to], &mut dst[2 * from..2 * to])?;
        }
    }
    Ok(())
}
struct Session {
    panel: Panel,
    frame: Option<Frame>,
    regions: Option<Regions>,
    input: Contact,
    active: bool,
    pressed: bool,
    minute: i16,
}
impl Session {
    fn new(panel: Panel) -> Self {
        Self {
            frame: Some(panel.render()),
            regions: None,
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
        self.regions = None;
        let pixels = self.frame.take().map(|old| old.p.pixels);
        self.frame = Some(self.panel.preview_into(pixels, preview));
    }
    fn drag(&mut self, previous: Option<(crate::Act, i32)>, next: Option<(crate::Act, i32)>) {
        if let (Some((prev, _)), Some((act, x))) = (previous, next) {
            if prev == act {
                self.regions = self
                    .frame
                    .as_mut()
                    .and_then(|frame| frame.repaint_slider(&self.panel, act, x));
                if self.regions.is_some() {
                    return;
                }
            }
        }
        self.redraw(next);
    }
    fn update(
        &mut self,
        previous: Option<(crate::Act, i32)>,
        next: Option<(crate::Act, i32)>,
        press: Option<Area>,
        dirty: bool,
    ) -> bool {
        let old = self.panel.pressed_area;
        self.panel.pressed_area = press;
        if !dirty
            && old.is_none()
            && previous.is_none()
            && next.is_none()
            && !self.panel.motion.is_active()
            && !self.panel.vol_hud_active
        {
            if let Some(area) = press {
                self.regions = Some(
                    self.frame
                        .as_mut()
                        .expect("complete frame")
                        .press_control(area),
                );
                return true;
            }
        }
        if dirty || old != press {
            self.redraw(next);
        } else if next != previous {
            self.drag(previous, next);
        } else {
            return false;
        }
        true
    }
    fn cancel(&mut self) {
        self.panel.pressed_area = None;
        self.regions = None;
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
        let before = matches!(event, Event::Up(..) | Event::Resume | Event::Poll)
            .then(|| self.panel.settings.clone());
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
            _ => {
                dirty |= self.panel.pressed_area.is_some();
                self.cancel();
            }
        }
        if before.is_some_and(|v| v != self.panel.settings) {
            self.panel.settings.save(path)?;
        }
        let press = if event == Event::Poll {
            self.panel.pressed_area
        } else {
            self.input.pressed_control(self.frame())
        };
        Ok(self.update(preview, self.input.preview(), press, dirty))
    }
}
pub fn run(path: &str) -> Result<()> {
    use std::os::fd::AsFd;
    let mut session = Session::new(open(path)?);
    let mut rx = io::stdin().lock();
    // The inherited pipe carries length-prefixed pixels. A line writer
    // scans an entire frame for newline bytes before every binary reply.
    let mut tx = std::fs::File::from(io::stdout().as_fd().try_clone_to_owned()?);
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
    fn moving_a_slider_matches_a_complete_render_and_only_touches_its_regions() {
        use crate::Knob;
        use avh_state::uyvy;
        let mut spans = vec![(0, 3), (4, 8), (9, 12)];
        spans.extend((0..13).map(|i| (i, i)));
        let mut yuv = vec![0; uyvy::SIZE];
        let mut reference = vec![0; uyvy::SIZE];
        for (a, b) in spans {
            let mut model = Panel {
                page: Page::Eq,
                fine: a == b,
                band: a,
                ..Default::default()
            };
            model.settings.contrast = a % 2 == 0;
            model.settings.mixer.change(2, 2, 1);
            model.settings.mixer.change(9, 9, -1);
            let act = Act::Slide(Knob::Equalize(a, b));
            let mut frame = model.preview(Some((act, 468)));
            convert(frame.p.pixels.data(), &mut yuv, None).unwrap();
            for x in [297, 325, 353, 583, 611, 640, 469, 326, 468] {
                let before = frame.p.pixels.data().to_vec();
                let rects = frame.repaint_slider(&model, act, x).expect("dirty regions");
                let expected = model.preview(Some((act, x)));
                assert_eq!(frame.hits, expected.hits);
                let pix = frame.p.pixels.data();
                let want = expected.p.pixels.data();
                for (i, (old, new)) in before
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(pix.as_chunks::<4>().0)
                    .enumerate()
                {
                    if old != new {
                        assert!(
                            rects
                                .areas()
                                .iter()
                                .any(|a| a.has((i % 840) as i32, (i / 840) as i32)),
                            "unreported pixel at {},{} for bands {a}..{b}, x={x}",
                            i % 840,
                            i / 840
                        );
                    }
                }
                if let Some(i) = pix.iter().zip(want).position(|(u, v)| u != v) {
                    panic!(
                        "bands {a}..{b}, x={x} differs at {},{}",
                        i / 4 % 840,
                        i / 4 / 840
                    );
                }
                convert(pix, &mut yuv, Some(rects)).unwrap();
                uyvy::convert(want, &mut reference).unwrap();
                assert!(yuv == reference, "regions missed pixels at {a}..{b}, x={x}");
            }
        }
    }
    #[test]
    fn damage_must_be_in_bounds_and_start_on_a_chroma_pair() {
        use avh_state::uyvy;
        let mut yuv = vec![0; uyvy::SIZE];
        let rgba = vec![1; uyvy::SIZE * 2];
        for area in [
            Area(-2, 0, 8, 1),
            Area(0, -1, 8, 1),
            Area(1, 0, 4, 1),
            Area(0, 0, 3, 1),
            Area(838, 0, 4, 1),
            Area(0, 479, 4, 2),
            Area(0, 0, i32::MAX, 1),
        ] {
            assert!(convert(&rgba, &mut yuv, Some(Regions::Control(area))).is_err());
        }
        assert!(yuv.iter().all(|&v| v == 0));
    }
    #[test]
    fn button_feedback_matches_full_paint_and_clears_on_cancel_or_drag_away() {
        let mut s = Session::new(Panel::default());
        let file =
            std::env::temp_dir().join(format!("avh-press-{}-settings.json", std::process::id()));
        s.event(Event::Resume, &file).unwrap();
        let (x, y) = s.frame().center(Act::Show(Page::Eq)).unwrap();
        let (x, y) = (x as u16, y as u16);
        for end in [Event::Cancel, Event::Move(700, 460)] {
            let mut yuv = vec![0; avh_state::uyvy::SIZE];
            let mut reference = yuv.clone();
            convert(s.frame().p.pixels.data(), &mut yuv, None).unwrap();
            assert!(s.event(Event::Down(x, y), &file).unwrap());
            assert!(matches!(s.regions, Some(Regions::Control(_))));
            assert!(s.panel.pressed_area.is_some());
            let expected = s.panel.render();
            assert!(s.frame().p.pixels.data() == expected.p.pixels.data());
            assert_eq!(s.frame().hits, expected.hits);
            convert(s.frame().p.pixels.data(), &mut yuv, s.regions).unwrap();
            convert(expected.p.pixels.data(), &mut reference, None).unwrap();
            assert!(reference == yuv);
            s.event(Event::Poll, &file).unwrap();
            assert!(s.panel.pressed_area.is_some());
            assert!(s.event(end, &file).unwrap());
            assert!(s.panel.pressed_area.is_none());
            assert!(s.frame().p.pixels.data() == s.panel.render().p.pixels.data());
            assert!(!s.event(Event::Up(x, y), &file).unwrap());
            assert_eq!(s.panel.page, Page::Home);
        }
        assert!(!file.exists());
    }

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
