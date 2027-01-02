//! Streaming JPEG thumbnail decoder for the covers Pioneer keeps in RAM.
//!
//! The input is untrusted tag data and the receiver build aborts on panic or
//! overflow, so every offset is checked and all file-derived arithmetic wraps
//! inside bounded ranges. The inverse DCT runs at 1/8 to full size, whichever
//! first covers the 224 px thumbnail, so only one MCU row is ever held.
//! Progressive files stop after their first interleaved DC scan (1/8 size).
//! Anything else unsupported returns `false` and the player keeps its record.
use super::{SIDE, STRIDE};
use alloc::{boxed::Box, vec, vec::Vec};

const MAX_DIMENSION: usize = 1600;
const MAX_PLANES: usize = 24 * 1024;

/// round(4096 * cos(k * pi / 16)) for k in 0..32.
const COS: [i32; 32] = [
    4096, 4017, 3784, 3406, 2896, 2276, 1567, 799, 0, -799, -1567, -2276, -2896, -3406, -3784,
    -4017, -4096, -4017, -3784, -3406, -2896, -2276, -1567, -799, 0, 799, 1567, 2276, 2896, 3406,
    3784, 4017,
];
const ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

#[derive(Clone, Copy)]
struct Huffman {
    count: [u16; 17],
    symbols: [u8; 256],
    total: u16,
}
impl Huffman {
    const EMPTY: Self = Self {
        count: [0; 17],
        symbols: [0; 256],
        total: 0,
    };
}

#[derive(Clone, Copy, Default)]
struct Component {
    id: u8,
    h: usize,
    v: usize,
    quant: usize,
    dc: usize,
    ac: usize,
    stride: usize,
    base: usize,
}

struct State {
    quant: [[u16; 64]; 4],
    quant_set: u8,
    dc: [Huffman; 4],
    ac: [Huffman; 4],
    components: [Component; 3],
    count: usize,
    width: usize,
    height: usize,
    restart: usize,
    progressive: bool,
    frame: bool,
}

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    acc: u32,
    left: u32,
    /// Zero bytes synthesized past a marker or the end of the buffer.
    padded: u32,
}
impl Bits<'_> {
    fn bit(&mut self) -> u32 {
        if self.left == 0 {
            let mut byte = 0;
            match self.data.get(self.pos) {
                Some(&0xff) if self.data.get(self.pos.wrapping_add(1)) == Some(&0) => {
                    byte = 0xff;
                    self.pos = self.pos.wrapping_add(2);
                }
                Some(&0xff) | None => self.padded = self.padded.saturating_add(1),
                Some(&value) => {
                    byte = value;
                    self.pos = self.pos.wrapping_add(1);
                }
            }
            self.acc = u32::from(byte);
            self.left = 8;
        }
        self.left -= 1;
        (self.acc >> self.left) & 1
    }
    fn receive(&mut self, size: u32) -> i32 {
        let mut value = 0u32;
        for _ in 0..size.min(16) {
            value = (value << 1) | self.bit();
        }
        if size == 0 || size > 16 {
            0
        } else if value < (1 << (size - 1)) {
            (value as i32).wrapping_sub((1 << size) - 1)
        } else {
            value as i32
        }
    }
    fn symbol(&mut self, table: &Huffman) -> Option<u8> {
        let (mut code, mut first, mut index) = (0u32, 0u32, 0u32);
        for length in 1..=16 {
            code |= self.bit();
            let count = u32::from(*table.count.get(length)?);
            if code.wrapping_sub(first) < count {
                return table
                    .symbols
                    .get(index.wrapping_add(code.wrapping_sub(first)) as usize)
                    .copied();
            }
            index = index.wrapping_add(count);
            first = first.wrapping_add(count) << 1;
            code <<= 1;
        }
        None
    }
    /// Consume the expected restart marker between MCU intervals.
    fn restart(&mut self) -> bool {
        self.left = 0;
        while self.data.get(self.pos) == Some(&0xff)
            && self.data.get(self.pos.wrapping_add(1)) == Some(&0xff)
        {
            self.pos = self.pos.wrapping_add(1);
        }
        let marker = self.data.get(self.pos..self.pos.wrapping_add(2));
        let ok = matches!(marker, Some([0xff, 0xd0..=0xd7]));
        self.pos = self.pos.wrapping_add(2);
        ok
    }
}

fn be16(data: &[u8], at: usize) -> Option<usize> {
    let pair = data.get(at..at.checked_add(2)?)?;
    Some(usize::from(*pair.first()?) << 8 | usize::from(*pair.get(1)?))
}

impl State {
    fn quant_tables(&mut self, mut segment: &[u8]) -> Option<()> {
        while let Some((&head, rest)) = segment.split_first() {
            let wide = match head >> 4 {
                0 => false,
                1 => true,
                _ => return None,
            };
            let slot = usize::from(head & 15);
            let table = self.quant.get_mut(slot)?;
            let size = if wide { 128 } else { 64 };
            let values = rest.get(..size)?;
            for (i, out) in table.iter_mut().enumerate() {
                *out = if wide {
                    be16(values, i * 2)? as u16
                } else {
                    u16::from(*values.get(i)?)
                };
            }
            self.quant_set |= 1 << slot;
            segment = rest.get(size..)?;
        }
        Some(())
    }
    fn huffman_tables(&mut self, mut segment: &[u8]) -> Option<()> {
        while let Some((&head, rest)) = segment.split_first() {
            let slot = usize::from(head & 15);
            let table = match head >> 4 {
                0 => self.dc.get_mut(slot)?,
                1 => self.ac.get_mut(slot)?,
                _ => return None,
            };
            let counts = rest.get(..16)?;
            let mut total = 0usize;
            let mut space = 1u32;
            for (i, &n) in counts.iter().enumerate() {
                *table.count.get_mut(i + 1)? = u16::from(n);
                total += usize::from(n);
                space = (space * 2).checked_sub(u32::from(n))?;
            }
            let symbols = rest.get(16..16 + total)?;
            table.symbols.get_mut(..total)?.copy_from_slice(symbols);
            table.total = total as u16;
            segment = rest.get(16 + total..)?;
        }
        Some(())
    }
    fn start_of_frame(&mut self, segment: &[u8], progressive: bool) -> Option<()> {
        if self.frame || *segment.first()? != 8 {
            return None;
        }
        self.height = be16(segment, 1)?;
        self.width = be16(segment, 3)?;
        self.count = usize::from(*segment.get(5)?);
        if !matches!(self.count, 1 | 3)
            || !(1..=MAX_DIMENSION).contains(&self.width)
            || !(1..=MAX_DIMENSION).contains(&self.height)
        {
            return None;
        }
        for i in 0..self.count {
            let spec = segment.get(6 + i * 3..9 + i * 3)?;
            let sampling = *spec.get(1)?;
            let c = self.components.get_mut(i)?;
            c.id = *spec.first()?;
            c.h = usize::from(sampling >> 4);
            c.v = usize::from(sampling & 15);
            c.quant = usize::from(*spec.get(2)?);
            if !(1..=2).contains(&c.h) || !(1..=2).contains(&c.v) || c.quant > 3 {
                return None;
            }
        }
        // A single component is never interleaved: one block per MCU.
        if self.count == 1 {
            self.components[0].h = 1;
            self.components[0].v = 1;
        }
        self.progressive = progressive;
        self.frame = true;
        Some(())
    }
    /// Parse the scan header and return the successive approximation shift.
    fn start_of_scan(&mut self, segment: &[u8]) -> Option<u32> {
        if !self.frame || usize::from(*segment.first()?) != self.count {
            return None;
        }
        for i in 0..self.count {
            let spec = segment.get(1 + i * 2..3 + i * 2)?;
            let c = self.components.get_mut(i)?;
            if c.id != *spec.first()? {
                return None;
            }
            c.dc = usize::from(*spec.get(1)? >> 4);
            c.ac = usize::from(*spec.get(1)? & 15);
            if self.quant_set & (1 << c.quant) == 0
                || self.dc.get(c.dc)?.total == 0
                || (!self.progressive && self.ac.get(c.ac)?.total == 0)
            {
                return None;
            }
        }
        let tail = segment.get(1 + self.count * 2..4 + self.count * 2)?;
        let (start, end, approx) = (*tail.first()?, *tail.get(1)?, *tail.get(2)?);
        if self.progressive {
            (start == 0 && end == 0 && approx >> 4 == 0 && approx & 15 <= 13)
                .then_some(u32::from(approx & 15))
        } else {
            (start == 0 && end == 63 && approx == 0).then_some(0)
        }
    }
}

/// One block: entropy decode, dequantize and an `n`×`n` inverse DCT.
#[allow(clippy::too_many_arguments)]
fn block(
    bits: &mut Bits,
    state: &State,
    component: &Component,
    predictor: &mut i32,
    shift: u32,
    n: usize,
    out: &mut [u8],
    at: usize,
) -> Option<()> {
    let quant = state.quant.get(component.quant)?;
    let size = bits.symbol(state.dc.get(component.dc)?)?;
    if size > 15 {
        return None;
    }
    *predictor = predictor
        .wrapping_add(bits.receive(u32::from(size)))
        .clamp(-32768, 32767);
    let clamp = |v: i32| v.clamp(-32768, 32767);
    let mut coefficients = [0i32; 64];
    coefficients[0] = clamp((*predictor << shift).wrapping_mul(i32::from(quant[0])));
    if !state.progressive {
        let table = state.ac.get(component.ac)?;
        let mut k = 1;
        while k < 64 {
            let symbol = bits.symbol(table)?;
            let (run, size) = (usize::from(symbol >> 4), u32::from(symbol & 15));
            if size == 0 {
                if run != 15 {
                    break;
                }
                k += 16;
                continue;
            }
            k += run;
            let value = bits.receive(size);
            let position = usize::from(*ZIGZAG.get(k)?);
            if position % 8 < n && position / 8 < n {
                *coefficients.get_mut(position)? =
                    clamp(value.wrapping_mul(i32::from(*quant.get(k)?)));
            }
            k += 1;
        }
    }
    let row = out.get_mut(at..)?;
    if n == 1 {
        *row.first_mut()? = ((coefficients[0].wrapping_add(4) >> 3) + 128).clamp(0, 255) as u8;
        return Some(());
    }
    let step = 8 / n;
    let mut basis = [[0i32; 8]; 8];
    for (x, line) in basis.iter_mut().enumerate().take(n) {
        for (u, value) in line.iter_mut().enumerate().take(n) {
            *value = if u == 0 {
                COS[4]
            } else {
                COS[((2 * x + 1) * u * step) % 32]
            };
        }
    }
    let mut half = [[0i32; 8]; 8];
    for v in 0..n {
        for x in 0..n {
            let mut sum = 0i32;
            for u in 0..n {
                sum = sum.wrapping_add(coefficients[v * 8 + u].wrapping_mul(basis[x][u]));
            }
            half[v][x] = (sum >> 11).clamp(-32768, 32767);
        }
    }
    for (y, weights) in basis.iter().enumerate().take(n) {
        let start = y * component.stride;
        let line = row.get_mut(start..start + n)?;
        for (x, pixel) in line.iter_mut().enumerate() {
            let mut sum = 0i32;
            for v in 0..n {
                sum = sum.wrapping_add(half[v][x].wrapping_mul(weights[v]));
            }
            // Two Q12 passes, 11 bits already removed, and the DCT's 1/4.
            *pixel = ((sum.wrapping_add(1 << 14) >> 15).wrapping_add(128)).clamp(0, 255) as u8;
        }
    }
    Some(())
}

/// Area resampler from decoded rows to the fixed thumbnail, emitting 4×4 blocks.
struct Thumbnail<'a> {
    left: usize,
    top: usize,
    side: usize,
    next: usize,
    sum: [[u32; 3]; SIDE],
    strip: [[u8; 2]; SIDE * 4],
    out: &'a mut [u8],
}
impl<'a> Thumbnail<'a> {
    fn new(left: usize, top: usize, side: usize, out: &'a mut [u8]) -> Self {
        Self {
            left,
            top,
            side,
            next: 0,
            sum: [[0; 3]; SIDE],
            strip: [[0; 2]; SIDE * 4],
            out,
        }
    }
    fn span(&self, index: usize) -> (usize, usize) {
        let start = index * self.side / SIDE;
        (start, ((index + 1) * self.side / SIDE).max(start + 1))
    }
    /// `pixel` returns the decoded color at a column of the current row.
    fn row(&mut self, y: usize, pixel: impl Fn(usize) -> [u8; 3]) {
        let Some(y) = y.checked_sub(self.top) else {
            return;
        };
        while self.next < SIDE {
            let (first, end) = self.span(self.next);
            if y < first || y >= end {
                return;
            }
            for x in 0..SIDE {
                let (from, to) = self.span(x);
                for column in from..to {
                    let color = pixel(self.left + column);
                    for (sum, value) in self.sum[x].iter_mut().zip(color) {
                        *sum = sum.wrapping_add(u32::from(value));
                    }
                }
            }
            if y + 1 < end {
                return;
            }
            let rows = (end - first) as u32;
            let line = self.next % 4;
            for x in 0..SIDE {
                let (from, to) = self.span(x);
                let n = (rows * (to - from) as u32).max(1);
                let [r, g, b] = self.sum[x].map(|sum| (sum / n).min(255) as u16);
                self.strip[line * SIDE + x] =
                    (((r >> 3) << 11) | ((g >> 2) << 5) | (b >> 3)).to_le_bytes();
                self.sum[x] = [0; 3];
            }
            if line == 3 {
                let first = (self.next / 4) * (SIDE / 4) * STRIDE;
                for x in 0..SIDE / 4 {
                    let cell = core::array::from_fn(|i| self.strip[(i / 4) * SIDE + x * 4 + i % 4]);
                    let at = first + x * STRIDE;
                    if let Some(out) = self.out.get_mut(at..at + STRIDE) {
                        out.copy_from_slice(&super::encode_cell(cell));
                    }
                }
            }
            self.next += 1;
        }
    }
}

fn scan(state: &State, data: &[u8], shift: u32, out: &mut [u8]) -> Option<()> {
    let components = state.components.get(..state.count)?;
    let hmax = components.iter().map(|c| c.h).max()?;
    let vmax = components.iter().map(|c| c.v).max()?;
    let short = state.width.min(state.height);
    let n = if state.progressive {
        1
    } else {
        [1, 2, 4]
            .into_iter()
            .find(|n| (short * n).div_ceil(8) >= SIDE)
            .unwrap_or(8)
    };
    let columns = state.width.div_ceil(hmax * 8);
    let rows = state.height.div_ceil(vmax * 8);
    let width = (state.width * n).div_ceil(8);
    let height = (state.height * n).div_ceil(8);
    let mut used = 0;
    let mut layout = state.components;
    for c in layout.get_mut(..state.count)? {
        c.stride = columns * c.h * n;
        c.base = used;
        used += c.stride * c.v * n;
    }
    if used > MAX_PLANES {
        return None;
    }
    let mut planes: Vec<u8> = vec![0; used];
    let side = width.min(height);
    let mut thumbnail = Box::new(Thumbnail::new(
        (width - side) / 2,
        (height - side) / 2,
        side,
        out,
    ));
    let mut bits = Bits {
        data,
        pos: 0,
        acc: 0,
        left: 0,
        padded: 0,
    };
    let mut predictors = [0i32; 3];
    let mut count = 0usize;
    for mcu_row in 0..rows {
        for column in 0..columns {
            if state.restart != 0 && count != 0 && count.is_multiple_of(state.restart) {
                if !bits.restart() {
                    return None;
                }
                predictors = [0; 3];
            }
            count += 1;
            for (i, c) in layout.get(..state.count)?.iter().enumerate() {
                for by in 0..c.v {
                    for bx in 0..c.h {
                        let at = c.base + by * n * c.stride + (column * c.h + bx) * n;
                        block(
                            &mut bits,
                            state,
                            c,
                            predictors.get_mut(i)?,
                            shift,
                            n,
                            &mut planes,
                            at,
                        )?;
                    }
                }
            }
            // The reader never looks ahead, so synthesized bytes mean the
            // stream is truncated. Reject it instead of decoding zeros.
            if bits.padded != 0 {
                return None;
            }
        }
        let tall = vmax * n;
        for line in 0..tall {
            let y = mcu_row * tall + line;
            if y >= height {
                break;
            }
            let sample = |c: &Component, x: usize| {
                let at = c.base + (line * c.v / vmax) * c.stride + x * c.h / hmax;
                planes.get(at).copied().unwrap_or(128)
            };
            thumbnail.row(y, |x| {
                let luma = i32::from(sample(&layout[0], x));
                if state.count == 1 {
                    return [luma as u8; 3];
                }
                let cb = i32::from(sample(&layout[1], x)) - 128;
                let cr = i32::from(sample(&layout[2], x)) - 128;
                [
                    (luma + ((91881 * cr + 32768) >> 16)).clamp(0, 255) as u8,
                    (luma - ((22554 * cb + 46802 * cr + 32768) >> 16)).clamp(0, 255) as u8,
                    (luma + ((116130 * cb + 32768) >> 16)).clamp(0, 255) as u8,
                ]
            });
        }
    }
    (thumbnail.next == SIDE).then_some(())
}

fn parse(data: &[u8], out: &mut [u8]) -> Option<()> {
    if data.get(..2)? != [0xff, 0xd8] {
        return None;
    }
    let mut state = Box::new(State {
        quant: [[0; 64]; 4],
        quant_set: 0,
        dc: [Huffman::EMPTY; 4],
        ac: [Huffman::EMPTY; 4],
        components: [Component::default(); 3],
        count: 0,
        width: 0,
        height: 0,
        restart: 0,
        progressive: false,
        frame: false,
    });
    let mut pos = 2usize;
    loop {
        if *data.get(pos)? != 0xff {
            return None;
        }
        while *data.get(pos)? == 0xff {
            pos = pos.checked_add(1)?;
        }
        let marker = *data.get(pos)?;
        pos = pos.checked_add(1)?;
        if marker == 0x01 || (0xd0..=0xd7).contains(&marker) {
            continue;
        }
        if marker == 0xd9 {
            return None;
        }
        let length = be16(data, pos)?;
        let end = pos.checked_add(length)?;
        let segment = data.get(pos.checked_add(2)?..end)?;
        pos = end;
        match marker {
            0xc0 | 0xc1 => state.start_of_frame(segment, false)?,
            0xc2 => state.start_of_frame(segment, true)?,
            // Lossless, differential and arithmetic frames.
            0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf => return None,
            0xc4 => state.huffman_tables(segment)?,
            0xdb => state.quant_tables(segment)?,
            0xdd => state.restart = be16(segment, 0)?,
            // Adobe transform 0 stores RGB or CMYK rather than YCbCr.
            0xee if segment.starts_with(b"Adobe") && segment.get(11) == Some(&0) => return None,
            0xda => {
                let shift = state.start_of_scan(segment)?;
                return scan(&state, data.get(pos..)?, shift, out);
            }
            _ => {}
        }
    }
}

/// Resample raw RGB565 pixels, center cropped, into cover blocks.
pub fn rgb565_cover(
    pixels: &[u8],
    width: usize,
    height: usize,
    big_endian: bool,
    out: &mut [u8],
) -> bool {
    if out.len() != super::BYTES
        || !(1..=MAX_DIMENSION).contains(&width)
        || !(1..=MAX_DIMENSION).contains(&height)
        || pixels.len() < width * height * 2
    {
        return false;
    }
    let side = width.min(height);
    let mut thumbnail = Box::new(Thumbnail::new(
        (width - side) / 2,
        (height - side) / 2,
        side,
        out,
    ));
    for y in 0..height {
        thumbnail.row(y, |x| {
            let at = (y * width + x) * 2;
            let pair = pixels
                .get(at..at + 2)
                .and_then(|p| <[u8; 2]>::try_from(p).ok())
                .unwrap_or_default();
            super::rgb565(if big_endian { [pair[1], pair[0]] } else { pair })
        });
    }
    thumbnail.next == SIDE
}

/// Decode `data` into packed 224×224 cover blocks. `out` must be `BYTES` long.
/// On failure its contents are unspecified.
pub fn cover(data: &[u8], out: &mut [u8]) -> bool {
    out.len() == super::BYTES && parse(data, out).is_some()
}

#[cfg(test)]
pub(crate) mod tests;
