//! The Google Material Symbols Rounded subset is rasterized with the same
//! lightweight software glyph renderer as the labels. No icon service or GPU.
use crate::draw::{Area, Canvas, Ink};
#[derive(Clone, Copy)]
pub enum Icon {
    Home,
    Eq,
    Sub,
    Display,
    Night,
    Day,
    Source(u8),
    Symbol(char),
    Edit,
    Check,
    Next,
    Previous,
    Back,
    Wireless,
    Offline,
    Plus,
    Minus,
    Undo,
    Bands,
    Quick,
    Reset,
    Contrast,
}
impl Icon {
    pub fn glyph(self) -> char {
        use Icon::*;
        match self {
            Symbol(ch) => ch,
            Home => '\u{e5c3}',
            Eq => '\u{e01d}',
            Sub => '\u{e32d}',
            Display => '\u{eb97}',
            Night => '\u{e51c}',
            Day => '\u{e518}',
            Edit => '\u{f097}',
            Check => '\u{e876}',
            Next => '\u{e5cc}',
            Previous => '\u{e5cb}',
            Back => '\u{e5c4}',
            Undo => '\u{e166}',
            Wireless => '\u{e63e}',
            Offline => '\u{e648}',
            Plus => '\u{e145}',
            Minus => '\u{e15b}',
            Bands => '\u{e1b8}',
            Quick => '\u{e429}',
            Reset => '\u{f053}',
            Contrast => '\u{eb37}',
            Source(id) => [
                '\u{e1c4}', '\u{e55d}', '\u{e1a7}', '\u{e03e}', '\u{e1e0}', '\u{f01f}',
            ][id as usize],
        }
    }
}
impl Canvas {
    pub fn icon(&mut self, i: Icon, x: i32, y: i32, size: i32, c: Ink) {
        let mut buf = [0; 4];
        self.paint_text(
            Area(x - size, y - size, size * 2, size * 2),
            i.glyph().encode_utf8(&mut buf),
            size,
            c,
            2,
            true,
        );
    }
}
