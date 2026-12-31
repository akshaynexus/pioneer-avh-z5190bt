//! Fixed-size events from the Material display owner to the local receiver.
//! Both projection stacks advertise a centered 800 × 480 phone viewport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Touch { x: u16, y: u16, down: bool },
    Next,
    Previous,
    Toggle,
    Home,
    Back,
}
impl Input {
    pub fn packet(self) -> [u8; 5] {
        let (kind, x, y) = match self {
            Self::Touch { x, y, down } => (u8::from(down), x, y),
            Self::Next => (2, 0, 0),
            Self::Previous => (3, 0, 0),
            Self::Toggle => (4, 0, 0),
            Self::Home => (5, 0, 0),
            Self::Back => (6, 0, 0),
        };
        let [a, b] = x.to_le_bytes();
        let [c, d] = y.to_le_bytes();
        [kind, a, b, c, d]
    }
    pub fn decode([kind, a, b, c, d]: [u8; 5]) -> Option<Self> {
        let x = u16::from_le_bytes([a, b]);
        let y = u16::from_le_bytes([c, d]);
        Some(match (kind, x, y) {
            (0 | 1, 0..=799, 0..=479) => Self::Touch {
                x,
                y,
                down: kind == 1,
            },
            (2, 0, 0) => Self::Next,
            (3, 0, 0) => Self::Previous,
            (4, 0, 0) => Self::Toggle,
            (5, 0, 0) => Self::Home,
            (6, 0, 0) => Self::Back,
            _ => return None,
        })
    }
    pub fn command(self) -> String {
        match self {
            Self::Touch { x, y, down } => format!("touch {x} {y} {}", u8::from(down)),
            Self::Next => "key next".into(),
            Self::Previous => "key prev".into(),
            Self::Toggle => "key toggle".into(),
            Self::Home => "key home".into(),
            Self::Back => "key back".into(),
        }
    }
}

/// Keep the origin of a gesture. A press in a black bar must never enter
/// the phone. A drag leaving the image still needs a matching release.
#[derive(Default)]
pub struct Gesture {
    touching: bool,
    contact: Option<(u16, u16)>,
}
impl Gesture {
    pub fn sample(
        &mut self,
        point: Option<(i32, i32)>,
        down: bool,
        rejected: bool,
    ) -> Option<Input> {
        let was_down = std::mem::replace(&mut self.touching, down);
        if !down || rejected || point.is_none() {
            let (x, y) = self.contact.take()?;
            return Some(Input::Touch { x, y, down: false });
        }
        let (x, y) = point?;
        if !was_down && (!(20..820).contains(&x) || !(0..480).contains(&y))
            || was_down && self.contact.is_none()
        {
            return None;
        }
        let xy = ((x.clamp(20, 819) - 20) as u16, y.clamp(0, 479) as u16);
        if self.contact.replace(xy) == Some(xy) {
            return None;
        }
        Some(Input::Touch {
            x: xy.0,
            y: xy.1,
            down: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn letterbox_and_lost_contacts() {
        let mut g = Gesture::default();
        assert_eq!(g.sample(Some((19, 100)), true, false), None);
        assert_eq!(g.sample(Some((60, 100)), true, false), None);
        assert_eq!(g.sample(Some((60, 100)), false, false), None);
        for (x, y, down, expected) in [
            (20, 0, true, "touch 0 0 1"),
            (820, 479, true, "touch 799 479 1"),
            (839, 400, false, "touch 799 479 0"),
        ] {
            let event = g.sample(Some((x, y)), down, false).unwrap();
            assert_eq!(event.command(), expected);
            assert_eq!(Input::decode(event.packet()), Some(event));
        }
        assert!(g.sample(Some((404, 200)), true, false).is_some());
        assert_eq!(
            g.sample(None, true, true).unwrap().command(),
            "touch 384 200 0"
        );
        assert!(g.sample(Some((400, 300)), true, false).is_none());
        assert!(g.sample(None, false, false).is_none());
    }
    #[test]
    fn only_known_buttons_and_valid_coordinates() {
        for key in [
            Input::Next,
            Input::Previous,
            Input::Toggle,
            Input::Home,
            Input::Back,
        ] {
            assert_eq!(Input::decode(key.packet()), Some(key));
        }
        for raw in [
            [7, 0, 0, 0, 0],
            [2, 1, 0, 0, 0],
            [1, 32, 3, 0, 0],
            [0, 0, 0, 224, 1],
        ] {
            assert!(Input::decode(raw).is_none());
        }
    }
}
