//! Framebuffer + touchscreen backend for Linux development boards. Kernel
//! metadata determines geometry, stride, offsets, channels and input ranges.
//! There are no raw memory, PWM, vendor controller or panel timing writes.
#[cfg(not(target_os = "none"))]
use crate::{draw::Area, ui::Damage};
use crate::{
    draw::{H, W},
    ui::{Act, Frame},
};
#[cfg(not(target_os = "none"))]
use avh_state::Result;
#[cfg(not(target_os = "none"))]
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::{
        fd::AsRawFd,
        unix::fs::{FileExt, FileTypeExt},
    },
    path::Path,
};
#[cfg(target_os = "linux")]
use std::{
    io::Read,
    mem::size_of,
    os::fd::{AsFd, BorrowedFd},
    time::Duration,
};
#[cfg(not(target_os = "none"))]
#[repr(C)]
#[derive(Default)]
struct Fixed {
    id: [u8; 16],
    smem_start: libc::c_ulong,
    smem_len: u32,
    kind: u32,
    aux: u32,
    visual: u32,
    xpan: u16,
    ypan: u16,
    ywrap: u16,
    stride: u32,
    mmio_start: libc::c_ulong,
    mmio_len: u32,
    accel: u32,
    capabilities: u16,
    reserved: [u16; 2],
}
#[cfg(not(target_os = "none"))]
fn get<T: Default>(file: &File, request: libc::c_ulong) -> io::Result<T> {
    let mut out = T::default();
    // SAFETY: typed wrappers below provide an output buffer for these read-only ioctls.
    let status = unsafe { libc::ioctl(file.as_raw_fd(), request as _, &mut out) };
    if status == -1 {
        Err(io::Error::last_os_error())
    } else {
        Ok(out)
    }
}
#[cfg(not(target_os = "none"))]
#[derive(Clone, Copy)]
struct Screen {
    width: usize,
    height: usize,
    x0: usize,
    y0: usize,
    bpp: usize,
    stride: usize,
    offsets: [u32; 4],
    bits: [u32; 4],
}
#[cfg(not(target_os = "none"))]
impl Screen {
    fn from_kernel(var: &[u32; 64], fix: &Fixed) -> Result<Self> {
        let width = var[0] as usize;
        let height = var[1] as usize;
        // Linux 3.14 vfb retains a pseudocolor tag even for a packed 565
        // surface. Permit that one virtual test driver, never arbitrary indexed displays.
        let vfb = fix.id.starts_with(b"Virtual FB\0") && fix.visual == 3 && var[6] == 16;
        if !(320..=4096).contains(&width)
            || !(240..=2160).contains(&height)
            || !matches!(var[6], 16 | 24 | 32)
            || fix.kind != 0
            || (fix.visual != 2 && !vfb)
            || var[7] != 0
            || var[20] != 0
        {
            return Err("Need a packed truecolor framebuffer".into());
        }
        let bpp = var[6] as usize / 8;
        let x0 = var[4] as usize;
        let y0 = var[5] as usize;
        let stride = fix.stride as usize;
        if var[2] > 16384
            || var[3] > 16384
            || x0 > 16384
            || y0 > 16384
            || stride > 65536
            || x0 + width > var[2] as usize
            || y0 + height > var[3] as usize
            || (x0 + width) * bpp > stride
            || (y0 + height) * stride > fix.smem_len as usize
        {
            return Err("Framebuffer offsets exceed scanout".into());
        }
        let offsets = [var[8], var[11], var[14], var[17]];
        let bits = [var[9], var[12], var[15], var[18]];
        let mut used = 0;
        for n in 0..4 {
            if bits[n] == 0 && n == 3 {
                continue;
            }
            if bits[n] == 0
                || bits[n] > 8
                || offsets[n] >= 32
                || offsets[n] + bits[n] > var[6]
                || var[10 + n * 3] != 0
            {
                return Err("Unsupported color layout".into());
            }
            let mask = ((1u32 << bits[n]) - 1) << offsets[n];
            if used & mask != 0 {
                return Err("Overlapping color channels".into());
            }
            used |= mask;
        }
        Ok(Self {
            width,
            height,
            x0,
            y0,
            bpp,
            stride,
            offsets,
            bits,
        })
    }
    fn channel_map(&self) -> [[u32; 256]; 4] {
        std::array::from_fn(|i| {
            std::array::from_fn(|v| {
                if self.bits[i] == 0 {
                    0
                } else {
                    ((v as u32 * ((1 << self.bits[i]) - 1) + 127) / 255) << self.offsets[i]
                }
            })
        })
    }
    fn pack16(pixels: &[[u8; 4]], row: &mut [u8], table: &[[u32; 256]; 4]) {
        debug_assert_eq!(pixels.len() * 2, row.len());
        debug_assert!(pixels.len().is_multiple_of(4));
        // Material has large solid tiles interspersed with glyphs. Compare
        // 16 pixels without branches, and quantize a solid run only once.
        // The same byte-safe path handles both RGB565 and BGR565.
        let (blocks, tail) = pixels.as_chunks::<16>();
        let (packed, end) = row.as_chunks_mut::<32>();
        for (src, dst) in blocks.iter().zip(packed) {
            let first = src[0];
            let word = u32::from_ne_bytes(first);
            if src
                .iter()
                .fold(0, |d, &p| d | (u32::from_ne_bytes(p) ^ word))
                == 0
            {
                let [r, g, b, _] = first;
                let value = table[0][r as usize]
                    | table[1][g as usize]
                    | table[2][b as usize]
                    | table[3][255];
                dst.as_chunks_mut::<2>()
                    .0
                    .fill((value as u16).to_le_bytes());
            } else {
                Self::pack_groups(src, dst, table);
            }
        }
        Self::pack_groups(tail, end, table);
    }
    #[inline]
    fn pack_groups(pixels: &[[u8; 4]], row: &mut [u8], table: &[[u32; 256]; 4]) {
        let pack = |p: &[u8; 4]| {
            table[0][p[0] as usize]
                | table[1][p[1] as usize]
                | table[2][p[2] as usize]
                | table[3][255]
        };
        for (src, dst) in pixels
            .as_chunks::<4>()
            .0
            .iter()
            .zip(row.as_chunks_mut::<8>().0)
        {
            let out = dst.as_chunks_mut::<2>().0;
            if src[0] == src[1] && src[0] == src[2] && src[0] == src[3] {
                out.fill((pack(&src[0]) as u16).to_le_bytes());
            } else {
                for (p, d) in src.iter().zip(out) {
                    *d = (pack(p) as u16).to_le_bytes();
                }
            }
        }
    }
    // Keep one RGB565 staging frame only on a linear 840x480 display. The
    // next slider position invalidates rectangles, and contiguous rows can
    // be written in one call without accessing scanout memory directly.
    fn packed_update(
        &self,
        input: &[u8],
        packed: &mut Vec<u8>,
        regions: Option<Damage>,
        mut write: impl FnMut(&[u8], u64) -> io::Result<()>,
    ) -> Result<()> {
        const STRIDE: usize = W as usize * 2;
        const BYTES: usize = STRIDE * H as usize;
        if input.len() != 2 * BYTES {
            return Err("Frame shape mismatch".into());
        }
        let table = self.channel_map();
        let base = (self.y0 * STRIDE) as u64;
        let Some(regions) = regions.filter(|_| packed.len() == BYTES) else {
            packed.resize(BYTES, 0);
            Self::pack16(input.as_chunks::<4>().0, packed, &table);
            return Ok(write(packed, base)?);
        };
        for &Area(x, y, w, h) in regions.areas() {
            if x < 0
                || y < 0
                || w <= 0
                || h <= 0
                || w % 4 != 0
                || x > W as i32 - w
                || y > H as i32 - h
            {
                return Err(io::Error::from(io::ErrorKind::InvalidInput).into());
            }
            for line in y..y + h {
                let at = line as usize * W as usize + x as usize;
                let end = at + w as usize;
                Self::pack16(
                    input[4 * at..4 * end].as_chunks::<4>().0,
                    &mut packed[2 * at..2 * end],
                    &table,
                );
            }
            let offset = y as usize * STRIDE;
            write(
                &packed[offset..offset + h as usize * STRIDE],
                base + offset as u64,
            )?;
        }
        Ok(())
    }
    fn paint(&self, input: &[u8], file: &File) -> Result<()> {
        self.paint_to(input, |bytes, offset| file.write_all_at(bytes, offset))
    }
    fn paint_to(
        &self,
        input: &[u8],
        mut write: impl FnMut(&[u8], u64) -> io::Result<()>,
    ) -> Result<()> {
        if input.len() != W as usize * H as usize * 4 {
            return Err("Frame shape mismatch".into());
        }
        let table = self.channel_map();
        let pack = |p: &[u8; 4]| {
            table[0][p[0] as usize]
                | table[1][p[1] as usize]
                | table[2][p[2] as usize]
                | table[3][255]
        };
        // The linear, 16-bit scanout is the common case. Other layouts
        // still use the validated channel maps, scale and pan offsets.
        let native = self.width == W as usize && self.bpp == 2;
        let columns = if native {
            Vec::new()
        } else {
            (0..self.width)
                .map(|x| x * W as usize / self.width)
                .collect()
        };
        let row_bytes = self.width * self.bpp;
        // A multi-row write is allowed only without horizontal padding.
        // Cap the scratch allocation independently of framebuffer size.
        let rows = if self.stride == row_bytes {
            (65536 / row_bytes).min(self.height)
        } else {
            1
        };
        let mut buffer = vec![0u8; row_bytes * rows];
        for first in (0..self.height).step_by(rows) {
            let count = rows.min(self.height - first);
            let band = &mut buffer[..count * row_bytes];
            for (dy, row) in band.chunks_exact_mut(row_bytes).enumerate() {
                let start = (first + dy) * H as usize / self.height * W as usize * 4;
                let pixels = input[start..start + W as usize * 4].as_chunks::<4>().0;
                if native {
                    Self::pack16(pixels, row, &table);
                } else {
                    for (&x, dest) in columns.iter().zip(row.chunks_exact_mut(self.bpp)) {
                        dest.copy_from_slice(&pack(&pixels[x]).to_le_bytes()[..self.bpp]);
                    }
                }
            }
            let pos = (self.y0 + first) * self.stride + self.x0 * self.bpp;
            write(band, pos as u64)?;
        }
        Ok(())
    }
}
#[cfg(not(target_os = "none"))]
pub struct Display {
    file: File,
    packed: std::cell::RefCell<Vec<u8>>,
    layout: Screen,
}
#[cfg(not(target_os = "none"))]
impl Display {
    pub fn open(path: &str) -> Result<Self> {
        if !path.starts_with("/dev/fb") || !fs::metadata(path)?.file_type().is_char_device() {
            return Err("Choose a Linux framebuffer".into());
        }
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        let fixed: Fixed = get(&file, 0x4602)?;
        // Use a generously-sized buffer. FBIOGET_VSCREENINFO writes 160 bytes.
        let fields: [[u32; 32]; 2] = get(&file, 0x4600)?;
        let var = fields.as_flattened().try_into()?;
        let layout = Screen::from_kernel(var, &fixed)?;
        Ok(Self {
            file,
            layout,
            packed: Default::default(),
        })
    }
    /// Only accept scanouts whose complete phone viewport and colour order
    /// are known. Never switch modes or expose the device fd to a decoder.
    pub fn phone_format(&self) -> Option<u8> {
        let fmt = &self.layout;
        if !matches!(fmt.width, 800 | 840)
            || fmt.height != 480
            || fmt.bpp != 2
            || fmt.bits != [5, 6, 5, 0]
        {
            return None;
        }
        match fmt.offsets[..3] {
            [11, 5, 0] => Some(1),
            [0, 5, 11] => Some(2),
            _ => None,
        }
    }
    pub fn phone_frame(&self, pixels: &[u8]) -> io::Result<()> {
        if pixels.len() != 840 * 480 * 2 || self.phone_format().is_none() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        self.packed.borrow_mut().clear();
        let fmt = &self.layout;
        let start = fmt.y0 * fmt.stride + fmt.x0 * 2;
        if fmt.width == 840 && fmt.stride == 1680 {
            return self.file.write_all_at(pixels, start as u64);
        }
        // On an 800-wide screen discard only the two 20-pixel side bars.
        let left = 840 - fmt.width;
        for (y, row) in pixels.as_chunks::<1680>().0.iter().enumerate() {
            self.file.write_all_at(
                &row[left..left + fmt.width * 2],
                (start + y * fmt.stride) as u64,
            )?;
        }
        Ok(())
    }
    pub fn show(&self, frame: &Frame) -> Result<()> {
        self.show_regions(frame, None)
    }
    pub fn show_regions(&self, frame: &Frame, regions: Option<Damage>) -> Result<()> {
        let layout = &self.layout;
        if layout.width != W as usize
            || layout.height != H as usize
            || layout.bpp != 2
            || layout.stride != 2 * W as usize
            || layout.x0 != 0
        {
            return layout.paint(frame.p.pixels.data(), &self.file);
        }
        let mut packed = self.packed.borrow_mut();
        let result = layout.packed_update(
            frame.p.pixels.data(),
            &mut packed,
            regions,
            |bytes, offset| self.file.write_all_at(bytes, offset),
        );
        if result.is_err() {
            packed.clear();
        }
        result
    }
    pub fn size(&self) -> (usize, usize) {
        (self.layout.width, self.layout.height)
    }
}

#[derive(Clone, Copy)]
struct Axis {
    code: u16,
    min: i32,
    max: i32,
}
impl Axis {
    #[cfg(target_os = "linux")]
    fn new(file: &File, code: u16) -> Result<(Self, i32)> {
        // EVIOCGABS, Linux generic ioctl layout (24-byte input_absinfo).
        let val: [i32; 6] = get(file, 0x8018_4540 + libc::c_ulong::from(code))?;
        if val[2] <= val[1] {
            return Err("Invalid input range".into());
        }
        Ok((
            Self {
                code,
                min: val[1],
                max: val[2],
            },
            val[0],
        ))
    }
    fn scale(self, raw: i32, extent: u32) -> i32 {
        let offset = i64::from(raw.clamp(self.min, self.max)) - i64::from(self.min);
        (offset * i64::from(extent - 1) / (i64::from(self.max) - i64::from(self.min))) as i32
    }
}
struct Decoder {
    x: Axis,
    y: Axis,
    px: Option<i32>,
    py: Option<i32>,
    touched: bool,
    slot: i32,
    reset: bool,
    start: Option<(Act, i32, i32)>,
    sweep: bool,
    expanded_eq: bool,
    lateral: bool,
    native: bool,
    cancelled: bool,
    cal: [i16; 4],
    grid: Option<[[i16; 2]; 16]>,
    tolerance: i32,
}
fn corrected(raw: i32, start: i32, end: i32, low: i16, high: i16, limit: i32) -> i32 {
    let (low, high) = (i32::from(low), i32::from(high));
    let observed_start = start - low;
    let observed_span = end - high - observed_start;
    (start + (raw - observed_start) * (end - start) / observed_span).clamp(0, limit)
}
/// Estimate the raw offset at the corrected coordinate by bilinear interpolation.
/// Outside the sampled rectangle continue the edge correction, never extrapolate it.
fn fine_point(x: i32, y: i32, grid: &[[i16; 2]; 16]) -> (i32, i32) {
    let mut point = (x as f32, y as f32);
    let axis = |v: f32, start: f32, end: f32| {
        let cell = ((v - start) * 3. / (end - start)).clamp(0., 3.);
        let i = (cell as usize).min(2);
        (i, cell - i as f32)
    };
    for _ in 0..6 {
        let (i, u) = axis(point.0, 168., 765.);
        let (j, v) = axis(point.1, 140., 393.);
        let offset = |k: usize| {
            let row = |n: usize| {
                let base = 4 * n + i;
                f32::from(grid[base][k]) * (1. - u) + f32::from(grid[base + 1][k]) * u
            };
            row(j) * (1. - v) + row(j + 1) * v
        };
        point = (x as f32 + offset(0), y as f32 + offset(1));
    }
    (
        (libm::roundf(point.0) as i32).clamp(0, 839),
        (libm::roundf(point.1) as i32).clamp(0, 479),
    )
}
#[test]
fn fine_touch_interpolates_and_clamps() {
    let g = std::array::from_fn(|i| [(i % 4) as i16 * 6, (i / 4) as i16 * (-5)]);
    assert_eq!(fine_point(765 - 18, 393 + 15, &g), (765, 393));
    assert_eq!(fine_point(367 - 6, 224 + 5, &g), (367, 224));
    assert_eq!(fine_point(839, 0, &g), (839, 0));
    assert_eq!(fine_point(0, 479, &g), (0, 464));
}
impl Decoder {
    // EV_ABS suppresses unchanged coordinates across close/open. Seed the
    // axes on single-touch panels, never the press. Multitouch coordinates
    // may belong to a different slot so those require a new report.
    #[cfg(any(target_os = "linux", test))]
    fn restore_single_touch(&mut self, px: i32, py: i32) {
        if self.x.code == 0 && self.y.code == 1 {
            self.px = Some(self.x.scale(px, W));
            self.py = Some(self.y.scale(py, H));
        }
    }
    fn drag(&self) -> Option<(Act, i32)> {
        let (a, _, y) = self.start?;
        if !self.touched || self.cancelled || self.reset {
            return None;
        }
        let target = self.control(a, y, self.correct_x()?, self.correct_y()?);
        if target.0.is_slider() {
            if self.native && matches!(target.0, Act::TuneBand(_)) {
                let travel = target.1.clamp(-96, 96);
                let delta = travel.signum() * ((travel.abs() + 4) / 8) * 2;
                return Some((target.0, delta * 4));
            }
            return Some(target);
        }
        if self.native && matches!(a, Act::Band(_)) {
            return Some((a, 0));
        }
        None
    }
    fn control(&self, act: Act, old_y: i32, x: i32, y: i32) -> (Act, i32) {
        if let Act::Band(i) = act {
            if self.sweep {
                // Express travel in the compact editor's eight-pixel steps.
                let dy = old_y - y;
                return (
                    Act::TuneBand(i),
                    if self.expanded_eq { dy * 8 / 18 } else { dy },
                );
            }
        }
        (act, x)
    }
    fn correct_x(&self) -> Option<i32> {
        if let Some(g) = &self.grid {
            return Some(fine_point(self.px?, self.py?, g).0);
        }
        Some(corrected(self.px?, 168, 765, self.cal[0], self.cal[1], 839))
    }
    fn correct_y(&self) -> Option<i32> {
        if let Some(g) = &self.grid {
            return Some(fine_point(self.px?, self.py?, g).1);
        }
        Some(corrected(self.py?, 140, 393, self.cal[2], self.cal[3], 479))
    }
    fn new(x: Axis, y: Axis) -> Self {
        Self {
            x,
            y,
            px: None,
            py: None,
            touched: false,
            slot: 0,
            reset: false,
            start: None,
            sweep: false,
            expanded_eq: false,
            lateral: false,
            native: false,
            cancelled: false,
            cal: [0; 4],
            grid: None,
            tolerance: 32,
        }
    }
    // Decode evdev state before deciding whether the current owner is
    // Material or a phone. A phone press must never pick a hidden UI action.
    fn track(&mut self, ty: u16, code: u16, v: i32) -> bool {
        if self.reset {
            if ty == 0 && code == 0 {
                self.reset = false;
            }
            return false;
        }
        match (ty, code) {
            (0, 3) => {
                let native = self.native;
                *self = Self::new(self.x, self.y);
                self.native = native;
                self.reset = true;
            }
            (3, 47) => self.slot = v,
            (3, 57) if self.x.code == 53 && self.slot == 0 => self.touched = v >= 0,
            (3, 57) if self.slot != 0 && v >= 0 => self.cancelled = true,
            (3, c) if c == self.x.code && (c == 0 || self.slot == 0) => {
                self.px = Some(self.x.scale(v, W))
            }
            (3, c) if c == self.y.code && (c == 1 || self.slot == 0) => {
                self.py = Some(self.y.scale(v, H))
            }
            (1, 330) => self.touched = v != 0,
            (0, 0) => return true,
            _ => (),
        }
        false
    }
    /// Commit once on release. Allow slight drift, require the same target,
    /// and discard ambiguous multi-touch frames or a SYN_DROPPED sequence.
    fn event(&mut self, ty: u16, code: u16, v: i32, frame: &Frame) -> Option<(Act, i32)> {
        if self.track(ty, code, v) {
            if let (Some(x), Some(y)) = (self.correct_x(), self.correct_y()) {
                let target = frame.pick(x, y);
                if let Some((a, ox, oy)) = self.start {
                    if matches!(a, Act::Band(_)) && (oy < 201 || self.expanded_eq) {
                        // Lock one frequency for the whole gesture. Tiny
                        // movements select a band without changing gain.
                        self.sweep |= (oy - y).abs() >= if self.expanded_eq { 10 } else { 8 };
                        if (ox - x).abs() > self.tolerance.min(28) {
                            self.cancelled = true;
                        }
                    } else if a.is_slider() {
                        let dy = (oy - y).abs();
                        let dx = (ox - x).abs();
                        let wide_slider = !matches!(
                            a,
                            Act::Slide(crate::ui::Knob::Equalize(_, _) | crate::ui::Knob::Band)
                                | Act::TuneBand(_)
                        );
                        let y_limit = if self.native && wide_slider && self.tolerance >= 32 {
                            if dx >= 48 && (dy <= self.tolerance || dx >= 2 * dy) {
                                self.lateral = true;
                            }
                            if self.lateral {
                                (self.tolerance + 12).min(48)
                            } else {
                                self.tolerance
                            }
                        } else {
                            self.tolerance
                        };
                        if dy > y_limit {
                            self.cancelled = true
                        }
                    } else if (Some(a) != target
                        && !(self.native && !self.touched && frame.near_area(a, x, y, 10)))
                        || (ox - x).abs() > self.tolerance
                        || (oy - y).abs() > self.tolerance
                    {
                        self.cancelled = true
                    }
                    if !self.touched {
                        self.start = None;
                        self.lateral = false;
                        return (!core::mem::take(&mut self.cancelled))
                            .then_some(self.control(a, oy, x, y));
                    }
                } else if self.touched {
                    self.sweep = false;
                    self.expanded_eq = frame.expanded_eq;
                    self.lateral = false;
                    if let Some(a) = target {
                        self.start = Some((a, x, y))
                    } else {
                        self.cancelled = true
                    }
                }
            }
            if !self.touched {
                self.cancelled = false;
                self.lateral = false;
                self.start = None;
            }
        }
        None
    }
}
#[cfg(target_os = "linux")]
pub struct Touch {
    file: File,
    pub input: Contact,
    events: Events,
}

/// evdev returns whole input_event records, often several SYN_REPORTs at
/// once. Keep the unread tail across a redraw so the next tap uses the new
/// hit targets. Never split a record or block waiting for a full buffer.
#[cfg(target_os = "linux")]
struct Events {
    bytes: [u8; 32 * size_of::<libc::input_event>()],
    next: usize,
    end: usize,
}
#[cfg(target_os = "linux")]
impl Events {
    fn new() -> Self {
        Self {
            bytes: [0; 32 * size_of::<libc::input_event>()],
            next: 0,
            end: 0,
        }
    }
    fn pending(&self) -> bool {
        self.next < self.end
    }
    // Peek only inside the current read. Never wait for a later sample or
    // cross a contact, slot, dropped-event or key boundary to merge motion.
    fn next_is_motion(&mut self, x: u16, y: u16) -> bool {
        let saved = self.next;
        let mut moved = false;
        let motion = loop {
            match self.pop().map(|e| (e.type_, e.code)) {
                Some((3, c)) if c == x || c == y => moved = true,
                Some((0, 0)) => break moved,
                _ => break false,
            }
        };
        self.next = saved;
        motion
    }
    fn fill(&mut self, file: &mut File) -> io::Result<()> {
        if !self.pending() {
            let n = file.read(&mut self.bytes)?;
            if n == 0 || !n.is_multiple_of(size_of::<libc::input_event>()) {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "Incomplete touch record",
                ));
            }
            self.next = 0;
            self.end = n;
        }
        Ok(())
    }
    fn pop(&mut self) -> Option<libc::input_event> {
        if !self.pending() {
            return None;
        }
        let pos = self.next;
        self.next += size_of::<libc::input_event>();
        // SAFETY: fill accepts only complete records. input_event consists
        // entirely of integers. The byte array need not be naturally aligned.
        Some(unsafe {
            self.bytes
                .as_ptr()
                .add(pos)
                .cast::<libc::input_event>()
                .read_unaligned()
        })
    }
}

// Wait on both sources in one syscall. A queued display handoff or suspend
// must be serviced before reading another event from the old input device.
#[cfg(all(test, target_os = "linux"))]
fn touch_ready(
    input: Option<BorrowedFd<'_>>,
    control: Option<BorrowedFd<'_>>,
    timeout: Duration,
) -> io::Result<bool> {
    touch_or_frame_ready(input, control, None, false, timeout)
}
#[cfg(target_os = "linux")]
fn touch_or_frame_ready(
    input: Option<BorrowedFd<'_>>,
    control: Option<BorrowedFd<'_>>,
    video: Option<BorrowedFd<'_>>,
    pending: bool,
    timeout: Duration,
) -> io::Result<bool> {
    let mut fds = [input, control, video].map(|fd| libc::pollfd {
        fd: fd.map_or(-1, |f| f.as_raw_fd()),
        events: libc::POLLIN,
        revents: 0,
    });
    let timeout = if pending { Duration::ZERO } else { timeout };
    let timeout = libc::timespec {
        tv_sec: timeout.as_secs().min(i32::MAX as u64) as _,
        tv_nsec: timeout.subsec_nanos() as _,
    };
    // SAFETY: all descriptors are borrowed for the call. ppoll ignores
    // slots with negative descriptors and only writes to the supplied records.
    let n = unsafe { libc::ppoll(fds.as_mut_ptr(), fds.len() as _, &timeout, std::ptr::null()) };
    if n < 0 {
        let e = io::Error::last_os_error();
        return if e.kind() == io::ErrorKind::Interrupted {
            Ok(false)
        } else {
            Err(e)
        };
    }
    if fds[1].revents != 0 {
        return Ok(false);
    }
    if fds[0].revents == 0 {
        return Ok(pending);
    }
    if fds[0].revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0
        || fds[0].revents & libc::POLLIN == 0
    {
        return Err(io::Error::new(
            io::ErrorKind::BrokenPipe,
            "Touch device disconnected",
        ));
    }
    Ok(true)
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn service_commands_take_priority_over_pending_touch() {
    use std::os::unix::net::UnixStream;
    let (touch, mut t) = UnixStream::pair().unwrap();
    let (control, mut c) = UnixStream::pair().unwrap();
    let event = Some(touch.as_fd());
    let owner = Some(control.as_fd());
    assert!(!touch_ready(event, owner, Duration::ZERO).unwrap());
    t.write_all(&[1]).unwrap();
    assert!(touch_ready(event, owner, Duration::ZERO).unwrap());
    c.write_all(&[1]).unwrap();
    assert!(!touch_ready(event, owner, Duration::ZERO).unwrap());
    assert!(!touch_ready(None, owner, Duration::ZERO).unwrap());
    assert!(touch_ready(event, None, Duration::ZERO).unwrap());
}
pub struct Contact {
    decoder: Decoder,
    preview: Option<(Act, i32)>,
    last: Option<(Act, u32)>,
    debounce_ms: u32,
}
#[cfg(target_os = "linux")]
impl Touch {
    pub fn open(path: &str) -> Result<Self> {
        if !path.starts_with("/dev/input/event")
            || !fs::metadata(path)?.file_type().is_char_device()
        {
            return Err("Choose a Linux touchscreen event device".into());
        }
        let file = File::open(path)?;
        let ((x, px), (y, py)) = match (Axis::new(&file, 0), Axis::new(&file, 1)) {
            (Ok(x), Ok(y)) => (x, y),
            _ => (Axis::new(&file, 53)?, Axis::new(&file, 54)?),
        };
        let mut input = Contact::new(x, y);
        input.decoder.restore_single_touch(px, py);
        Ok(Self {
            file,
            input,
            events: Events::new(),
        })
    }
    pub fn wait(&mut self, frame: &Frame, timeout: Duration) -> Result<Option<(Act, i32)>> {
        if !touch_or_frame_ready(
            Some(self.file.as_fd()),
            None,
            None,
            self.events.pending(),
            timeout,
        )? {
            return Ok(None);
        }
        self.read_event(frame)
    }
    pub fn wait_with_control(
        touch: Option<&mut Self>,
        listener: &std::os::unix::net::UnixListener,
        frame: &Frame,
        timeout: Duration,
    ) -> Result<Option<(Act, i32)>> {
        let fd = touch.as_ref().map(|t| t.file.as_fd());
        let pending = touch.as_ref().is_some_and(|t| t.events.pending());
        if !touch_or_frame_ready(fd, Some(listener.as_fd()), None, pending, timeout)? {
            return Ok(None);
        }
        match touch {
            Some(t) => t.read_event(frame),
            None => Ok(None),
        }
    }
    pub fn cancel_contact(&mut self) {
        let d = &mut self.input.decoder;
        // A previous owner's buffered keys or taps must never be replayed
        // to the new owner. Keep position and whether a finger is still down.
        while let Some(e) = self.events.pop() {
            d.track(e.type_, e.code, e.value);
        }
        d.start = None;
        d.cancelled = d.touched;
        self.input.preview = None;
    }
    pub fn project(
        &mut self,
        listener: &std::os::unix::net::UnixListener,
        gesture: &mut avh_state::projection_input::Gesture,
        video: Option<BorrowedFd<'_>>,
        panel_width: usize,
        timeout: Duration,
    ) -> Result<Option<avh_state::projection_input::Input>> {
        use avh_state::projection_input::Input;
        if !touch_or_frame_ready(
            Some(self.file.as_fd()),
            Some(listener.as_fd()),
            video,
            self.events.pending(),
            timeout,
        )? {
            return Ok(None);
        }
        self.events.fill(&mut self.file)?;
        while let Some(e) = self.events.pop() {
            let d = &mut self.input.decoder;
            if e.type_ == 1 && e.value == 1 && !d.reset {
                let key = match e.code {
                    163 => Some(Input::Next),
                    165 => Some(Input::Previous),
                    164 => Some(Input::Toggle),
                    102 => Some(Input::Home),
                    158 => Some(Input::Back),
                    _ => None,
                };
                if key.is_some() {
                    return Ok(key);
                }
            }
            let dropped = d.reset;
            let sync = d.track(e.type_, e.code, e.value);
            if d.reset {
                return Ok(gesture.sample(None, false, true));
            }
            if dropped && d.x.code == 0 {
                let (_, x) = Axis::new(&self.file, 0)?;
                let (_, y) = Axis::new(&self.file, 1)?;
                d.restore_single_touch(x, y);
            }
            if !sync {
                continue;
            }
            // Contact is calibrated to the Material canvas. An 800-wide output
            // has no black bars, so include its leftmost and rightmost pixels.
            let x = d.correct_x().map(|x| match panel_width {
                800 => 20 + (x * 799 + 419) / 839,
                _ => x,
            });
            let result = gesture.sample(x.zip(d.correct_y()), d.touched, d.cancelled);
            if !d.touched {
                d.cancelled = false;
            }
            return Ok(result);
        }
        Ok(None)
    }
    fn read_event(&mut self, frame: &Frame) -> Result<Option<(Act, i32)>> {
        self.events.fill(&mut self.file)?;
        let dragging = self.input.preview().is_some();
        let mut coordinates_only = true;
        while let Some(event) = self.events.pop() {
            let dropped = self.input.decoder.reset;
            let result = self.input.feed(event.type_, event.code, event.value, frame);
            if dropped && !self.input.decoder.reset && self.input.decoder.x.code == 0 {
                let (_, x) = Axis::new(&self.file, 0)?;
                let (_, y) = Axis::new(&self.file, 1)?;
                self.input.decoder.restore_single_touch(x, y);
            }
            let d = &self.input.decoder;
            if event.type_ == 3 && (event.code == d.x.code || event.code == d.y.code) {
                continue;
            }
            if dragging
                && coordinates_only
                && event.type_ == 0
                && event.code == 0
                && result.is_none()
                && self.input.preview().is_some()
                && self.events.next_is_motion(d.x.code, d.y.code)
            {
                // Decode every sample (including out-of-bounds excursions)
                // but paint only the newest complete position in this batch.
                continue;
            }
            if event.type_ == 0 || result.is_some() {
                return Ok(result);
            }
            coordinates_only = false;
        }
        Ok(None)
    }
}
impl Contact {
    pub fn surface() -> Self {
        Self::new(
            Axis {
                code: 0,
                min: 0,
                max: W as i32 - 1,
            },
            Axis {
                code: 1,
                min: 0,
                max: H as i32 - 1,
            },
        )
    }
    fn new(x: Axis, y: Axis) -> Self {
        Self {
            decoder: Decoder::new(x, y),
            preview: None,
            last: None,
            debounce_ms: 0,
        }
    }
    pub fn configure(&mut self, s: &avh_state::Settings, raw: bool) {
        self.decoder.grid = if raw { None } else { s.touch_grid };
        self.decoder.cal = if raw { [0; 4] } else { s.calibration };
        self.decoder.tolerance = 16 + 8 * i32::from(s.value("tolerance"));
        self.debounce_ms = if raw {
            0
        } else {
            [0, 80, 150, 250][s.value("debounce") as usize]
        };
    }
    pub fn set_native(&mut self, native: bool) {
        self.decoder.native = native;
    }
    pub fn last_x(&self) -> i32 {
        self.decoder.correct_x().unwrap_or(0)
    }
    pub fn last_y(&self) -> i32 {
        self.decoder.correct_y().unwrap_or(0)
    }
    #[cfg(not(target_os = "none"))]
    pub fn pressed_control(&self, frame: &Frame) -> Option<Area> {
        let act = self.pressed_act()?;
        if act.is_slider() || matches!(act, Act::Band(_)) {
            return None;
        }
        frame
            .hits
            .iter()
            .find(|(area, action)| *action == act && area.has(self.last_x(), self.last_y()))
            .map(|&(area, _)| area)
    }

    pub fn pressed_act(&self) -> Option<Act> {
        let (a, _, _) = self.decoder.start?;
        if !self.decoder.touched || self.decoder.cancelled || self.decoder.reset {
            return None;
        }
        Some(a)
    }
    pub fn preview(&self) -> Option<(Act, i32)> {
        self.preview
    }
    #[cfg(not(target_os = "none"))]
    fn now() -> u32 {
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        START
            .get_or_init(std::time::Instant::now)
            .elapsed()
            .as_millis() as u32
    }
    #[cfg(not(target_os = "none"))]
    pub fn point(&mut self, x: u16, y: u16, down: bool, frame: &Frame) -> Option<(Act, i32)> {
        self.point_at(x, y, down, frame, Self::now())
    }
    /// Use the receiver's monotonic milliseconds. A u32 counter can roll over.
    pub fn point_at(
        &mut self,
        x: u16,
        y: u16,
        down: bool,
        frame: &Frame,
        ms: u32,
    ) -> Option<(Act, i32)> {
        self.feed_at(3, 0, x.into(), frame, ms);
        self.feed_at(3, 1, y.into(), frame, ms);
        self.feed_at(1, 330, down.into(), frame, ms);
        self.feed_at(0, 0, 0, frame, ms)
    }
    #[cfg(any(target_os = "linux", test))]
    fn feed(&mut self, kind: u16, code: u16, value: i32, frame: &Frame) -> Option<(Act, i32)> {
        self.feed_at(kind, code, value, frame, Self::now())
    }
    fn feed_at(
        &mut self,
        kind: u16,
        code: u16,
        value: i32,
        frame: &Frame,
        ms: u32,
    ) -> Option<(Act, i32)> {
        let action = self.decoder.event(kind, code, value, frame);
        if kind == 0 {
            self.preview = self.decoder.drag()
        }
        if let Some((a, _)) = action {
            if !a.is_slider()
                && self
                    .last
                    .is_some_and(|(old, t)| a == old && ms.wrapping_sub(t) < self.debounce_ms)
            {
                return None;
            }
            self.last = Some((a, ms));
        }
        action
    }
}

/// Optional, explicit mapping to a standard backlight class device. The kernel
/// and platform remain responsible for panel power, limits and thermal control.
#[cfg(not(target_os = "none"))]
pub fn set_light(id: &str, request: u8) -> Result<()> {
    if id.is_empty()
        || id.starts_with('.')
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
    {
        return Err("Expected a backlight class device name".into());
    }
    let root = Path::new("/sys/class/backlight").join(id);
    let max = fs::read_to_string(root.join("max_brightness"))?
        .trim()
        .parse::<u32>()?;
    if max == 0 || max > i32::MAX as u32 {
        return Err("Unsupported backlight range".into());
    }
    let value = ((u64::from(request.min(100)) * u64::from(max) + 50) / 100).max(1);
    let mut f = OpenOptions::new()
        .write(true)
        .open(root.join("brightness"))?;
    writeln!(f, "{value}")?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{Page, Panel};
    #[test]
    fn batched_scanout_matches_each_pixel_and_never_writes_padding() {
        let mut input = vec![0; W as usize * H as usize * 4];
        for (i, p) in input.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let n = if i % 32 < 16 { i & !15 } else { i };
            *p = (n as u32).wrapping_mul(2_654_435_761).to_ne_bytes();
        }
        for (width, height, bpp, pad, pan) in [
            (840, 480, 2, 0, 0),
            (840, 480, 2, 8, 1),
            (800, 480, 2, 0, 0),
            (640, 350, 3, 11, 2),
            (1024, 600, 4, 0, 0),
            (839, 431, 4, 12, 2),
        ] {
            let stride = width * bpp + pad;
            let screen = Screen {
                width,
                height,
                x0: pan,
                y0: 2,
                bpp,
                stride,
                offsets: if bpp == 2 {
                    [11, 5, 0, 0]
                } else {
                    [16, 8, 0, 24]
                },
                bits: match bpp {
                    2 => [5, 6, 5, 0],
                    3 => [8, 8, 8, 0],
                    _ => [8, 8, 8, 8],
                },
            };
            let table = screen.channel_map();
            let mut expected = vec![0xad; stride * (height + 4)];
            let mut actual = expected.clone();
            for y in 0..height {
                for x in 0..width {
                    let i = (y * 480 / height * 840 + x * 840 / width) * 4;
                    let packed = table[0][input[i] as usize]
                        | table[1][input[i + 1] as usize]
                        | table[2][input[i + 2] as usize]
                        | table[3][255];
                    let pos = (2 + y) * stride + (pan + x) * bpp;
                    expected[pos..pos + bpp].copy_from_slice(&packed.to_le_bytes()[..bpp]);
                }
            }
            let mut calls = 0;
            screen
                .paint_to(&input, |bytes, offset| {
                    assert!(bytes.len() <= 65536);
                    calls += 1;
                    let at = offset as usize;
                    actual[at..at + bytes.len()].copy_from_slice(bytes);
                    Ok(())
                })
                .unwrap();
            assert!(actual == expected, "scanout {width} × {height} × {bpp}");
            if pad == 0 {
                assert_eq!(calls, height.div_ceil(65536 / stride));
            } else {
                assert_eq!(calls, height);
            }
            assert!(screen
                .paint_to(&input, |_, _| Err(io::ErrorKind::BrokenPipe.into()))
                .is_err());
        }
    }
    #[test]
    fn retained_scanout_preserves_pan_and_packs_only_changed_rows() {
        let screen = Screen {
            width: 840,
            height: 480,
            x0: 0,
            y0: 2,
            bpp: 2,
            stride: 1680,
            offsets: [11, 5, 0, 0],
            bits: [5, 6, 5, 0],
        };
        let mut packed = Vec::new();
        let mut actual = vec![0xad; 484 * 1680];
        let mut input = vec![0x53; 840 * 480 * 4];
        let regions = [
            Area(0, 0, 164, 1),
            Area(555, 298, 12, 13),
            Area(836, 479, 4, 1),
        ];
        for n in 0..6 {
            let mut expected = actual.clone();
            for Area(x, y, w, h) in regions {
                for row in y..y + h {
                    let start = (row * 840 + x) as usize * 4;
                    input[start..start + w as usize * 4].fill(33 * n);
                }
            }
            screen
                .paint_to(&input, |buf, pos| {
                    let at = pos as usize;
                    expected[at..at + buf.len()].copy_from_slice(buf);
                    Ok(())
                })
                .unwrap();
            let mut bytes = 0;
            screen
                .packed_update(
                    &input,
                    &mut packed,
                    Some(Damage::Slider(regions)),
                    |buf, pos| {
                        bytes += buf.len();
                        let at = pos as usize;
                        actual[at..at + buf.len()].copy_from_slice(buf);
                        Ok(())
                    },
                )
                .unwrap();
            assert!(actual == expected);
            assert_eq!(bytes, if n % 3 == 0 { 480 * 1680 } else { 15 * 1680 });
            if n == 2 {
                packed.clear();
            }
        }
        for bad in [
            Area(-1, 0, 4, 1),
            Area(0, 0, 5, 1),
            Area(836, 0, 8, 1),
            Area(0, 479, 4, 2),
        ] {
            assert!(screen
                .packed_update(
                    &input,
                    &mut packed,
                    Some(Damage::Control(bad)),
                    |_, _| panic!()
                )
                .is_err());
        }
    }
    #[test]
    fn fb565_and_unusual_strides() {
        let mut var = [0; 64];
        var[..20].copy_from_slice(&[
            640, 480, 650, 490, 4, 2, 16, 0, 11, 5, 0, 5, 6, 0, 0, 5, 0, 0, 0, 0,
        ]);
        let fix = Fixed {
            visual: 2,
            stride: 1320,
            smem_len: 1320 * 490,
            ..Default::default()
        };
        let s = Screen::from_kernel(&var, &fix).unwrap();
        let map = s.channel_map();
        assert_eq!(map[0][255], 0xf800);
        assert_eq!(map[1][255], 0x07e0);
        assert_eq!(map[2][255], 0x001f);
        var[11] = 11;
        assert!(Screen::from_kernel(&var, &fix).is_err());
        var[11] = 5;
        var[4] = 12;
        assert!(Screen::from_kernel(&var, &fix).is_err());
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn phone_scanout_preserves_pan_padding_and_colour_order() {
        use std::os::fd::FromRawFd;
        for (width, pad, pan) in [(800, 12, 3), (840, 0, 0), (840, 8, 1)] {
            let stride = width * 2 + pad;
            let len = stride * 482;
            // SAFETY: private anonymous test file, owned exactly once.
            let fd = unsafe { libc::memfd_create(c"scanout".as_ptr(), libc::MFD_CLOEXEC) };
            assert!(fd >= 0);
            let file = unsafe { File::from_raw_fd(fd) };
            let mut expected = vec![0x81; len];
            file.write_all_at(&expected, 0).unwrap();
            let mut display = Display {
                file,
                packed: Default::default(),
                layout: Screen {
                    width,
                    height: 480,
                    x0: pan,
                    y0: 1,
                    bpp: 2,
                    stride,
                    offsets: [11, 5, 0, 0],
                    bits: [5, 6, 5, 0],
                },
            };
            assert_eq!(display.phone_format(), Some(1));
            display.layout.offsets = [0, 5, 11, 0];
            assert_eq!(display.phone_format(), Some(2));
            let mut pixels = vec![0; 840 * 480 * 2];
            for y in 0..480 {
                for x in 0..840 {
                    let at = (y * 840 + x) * 2;
                    pixels[at..at + 2].copy_from_slice(&[x as u8, y as u8]);
                }
                let begin = stride * (y + 1) + pan * 2;
                for x in 0..width {
                    let at = begin + x * 2;
                    expected[at..at + 2].copy_from_slice(&[(x + (840 - width) / 2) as u8, y as u8]);
                }
            }
            assert!(display.phone_frame(&pixels[1..]).is_err());
            display.phone_frame(&pixels).unwrap();
            let mut actual = vec![0; len];
            display.file.read_exact_at(&mut actual, 0).unwrap();
            assert!(actual == expected);
            display.layout.height = 479;
            assert!(display.phone_frame(&pixels).is_err());
            display.layout.height = 480;
            display.layout.bits = [5, 5, 5, 1];
            assert_eq!(display.phone_format(), None);
        }
    }
    #[cfg(target_os = "linux")]
    mod batches {
        use super::*;
        use std::os::unix::net::UnixStream;

        fn pair() -> (Touch, UnixStream) {
            let (rx, tx) = UnixStream::pair().unwrap();
            let file = File::from(std::os::fd::OwnedFd::from(rx));
            (
                Touch {
                    file,
                    input: Contact::surface(),
                    events: Events::new(),
                },
                tx,
            )
        }
        fn send(socket: &mut UnixStream, records: &[(u16, u16, i32)]) {
            let mut packet = Vec::new();
            for (t, c, v) in records {
                packet.extend([0; size_of::<libc::input_event>() - 8]);
                packet.extend(t.to_ne_bytes());
                packet.extend(c.to_ne_bytes());
                packet.extend(v.to_ne_bytes());
            }
            socket.write_all(&packet).unwrap();
        }
        const PRESS: [(u16, u16, i32); 6] = [
            (3, 0, 44),
            (3, 1, 143),
            (1, 330, 1),
            (0, 0, 0),
            (1, 330, 0),
            (0, 0, 0),
        ];

        #[test]
        fn queued_reports_stop_for_new_hit_targets_and_control() {
            let (mut touch, mut tx) = pair();
            let (control, mut owner) = UnixStream::pair().unwrap();
            let home = Panel::default().render();
            let eq = Panel {
                page: Page::Eq,
                ..Default::default()
            }
            .render();
            let mut next = PRESS;
            next[0].2 = 424;
            next[1].2 = 264;
            send(&mut tx, &[PRESS, next].concat());
            assert_eq!(touch.wait(&home, Duration::ZERO).unwrap(), None);
            assert!(touch.events.pending());
            owner.write_all(&[1]).unwrap();
            assert!(!touch_or_frame_ready(
                Some(touch.file.as_fd()),
                Some(control.as_fd()),
                None,
                true,
                Duration::ZERO
            )
            .unwrap());
            assert_eq!(
                touch.wait(&home, Duration::ZERO).unwrap(),
                Some((Act::Show(Page::Eq), 44))
            );
            assert_eq!(touch.wait(&eq, Duration::ZERO).unwrap(), None);
            assert!(touch.input.preview().is_some());
            assert!(matches!(
                touch.wait(&eq, Duration::ZERO).unwrap(),
                Some((Act::Slide(_), 424))
            ));
            assert!(!touch.events.pending());
        }

        #[test]
        fn paint_latest_queued_drag_without_skipping_down_release_or_cancellation() {
            let eq = Panel {
                page: Page::Eq,
                ..Default::default()
            }
            .render();
            let (mut t, mut tx) = pair();
            let down = [(3, 0, 424), (3, 1, 264), (1, 330, 1), (0, 0, 0)];
            let up = [(1, 330, 0), (0, 0, 0)];
            let moves = [(3, 0, 440), (0, 0, 0), (3, 0, 487), (0, 0, 0)];
            send(&mut tx, &[&down[..], &moves, &up].concat());
            assert_eq!(t.wait(&eq, Duration::ZERO).unwrap(), None);
            let (act, x) = t.input.preview().unwrap();
            assert_eq!(x, 424);
            assert_eq!(t.wait(&eq, Duration::ZERO).unwrap(), None);
            assert_eq!(t.input.preview(), Some((act, 487)));
            assert_eq!(t.wait(&eq, Duration::ZERO).unwrap(), Some((act, 487)));
            assert!(!t.events.pending());

            let escape = [(3, 1, 30), (0, 0, 0), (3, 1, 264), (0, 0, 0)];
            send(&mut tx, &[&down[..], &moves, &escape, &up].concat());
            assert_eq!(t.wait(&eq, Duration::ZERO).unwrap(), None);
            assert!(t.input.preview().is_some());
            while t.events.pending() {
                assert_eq!(t.wait(&eq, Duration::ZERO).unwrap(), None);
                assert!(t.input.preview().is_none());
            }
            assert!(!t.input.decoder.touched);
        }

        #[test]
        fn never_coalesce_across_drops_keys_slots_or_incomplete_motion() {
            for event in [
                (0, 3, 0),
                (3, 47, 1),
                (1, 330, 0),
                (3, 57, -1),
                (0, 2, 0),
                (1, 115, 1),
            ] {
                let (mut t, mut tx) = pair();
                send(&mut tx, &[(3, 0, 123), event, (0, 0, 0)]);
                t.events.fill(&mut t.file).unwrap();
                assert!(!t.events.next_is_motion(0, 1));
                assert_eq!(t.events.next, 0);
            }
            let (mut t, mut tx) = pair();
            send(&mut tx, &[(3, 0, 123)]);
            t.events.fill(&mut t.file).unwrap();
            assert!(!t.events.next_is_motion(0, 1));
            assert_eq!(t.events.next, 0);
        }

        #[test]
        fn handoff_retires_queued_actions_and_disconnected_input() {
            let (mut touch, mut tx) = pair();
            let home = Panel::default().render();
            send(&mut tx, &[PRESS, PRESS].concat());
            assert_eq!(touch.wait(&home, Duration::ZERO).unwrap(), None);
            touch.cancel_contact();
            assert!(!touch.events.pending());
            assert!(!touch.input.decoder.touched);
            assert_eq!(touch.wait(&home, Duration::ZERO).unwrap(), None);
            send(&mut tx, &PRESS);
            assert_eq!(touch.wait(&home, Duration::ZERO).unwrap(), None);
            drop(tx);
            assert!(touch.wait(&home, Duration::ZERO).is_err());
        }

        #[test]
        fn partial_records_and_incomplete_reports_do_not_commit() {
            let (mut touch, mut tx) = pair();
            let home = Panel::default().render();
            send(&mut tx, &PRESS[..3]);
            assert_eq!(touch.wait(&home, Duration::ZERO).unwrap(), None);
            assert!(!touch.events.pending());
            send(&mut tx, &PRESS[3..]);
            assert_eq!(touch.wait(&home, Duration::ZERO).unwrap(), None);
            assert_eq!(
                touch.wait(&home, Duration::ZERO).unwrap(),
                Some((Act::Show(Page::Eq), 44))
            );
            tx.write_all(&[0; 7]).unwrap();
            assert!(touch.wait(&home, Duration::ZERO).is_err());
        }

        #[test]
        fn projection_receives_a_whole_contact_and_keeps_queued_keys_in_order() {
            use avh_state::projection_input::{Gesture, Input};
            use std::os::{
                linux::net::SocketAddrExt,
                unix::net::{SocketAddr, UnixListener},
            };
            let addr = SocketAddr::from_abstract_name(
                format!("avh-batch-{}", std::process::id()).as_bytes(),
            )
            .unwrap();
            let listener = UnixListener::bind_addr(&addr).unwrap();
            let (mut touch, mut tx) = pair();
            let mut gesture = Gesture::default();
            let mut records = PRESS.to_vec();
            records.extend([(1, 163, 1), (0, 0, 0)]);
            send(&mut tx, &records);
            for expected in [
                Input::Touch {
                    x: 24,
                    y: 143,
                    down: true,
                },
                Input::Touch {
                    x: 24,
                    y: 143,
                    down: false,
                },
                Input::Next,
            ] {
                assert_eq!(
                    touch
                        .project(&listener, &mut gesture, None, 840, Duration::ZERO)
                        .unwrap(),
                    Some(expected)
                );
            }
        }
    }
    #[test]
    fn tolerate_jitter_discard_drags_and_duplicates() {
        let frame = Panel::default().render();
        let mut input = Decoder::new(
            Axis {
                code: 0,
                min: 0,
                max: 839,
            },
            Axis {
                code: 1,
                min: 0,
                max: 479,
            },
        );
        for (delta, valid) in [(8, true), (124, false)] {
            for (t, c, v) in [
                (3, 0, 44),
                (3, 1, 143),
                (1, 330, 1),
                (0, 0, 0),
                (3, 0, 44 + delta),
                (0, 0, 0),
                (1, 330, 0),
            ] {
                assert!(input.event(t, c, v, &frame).is_none());
            }
            assert_eq!(
                input.event(0, 0, 0, &frame),
                valid.then_some((Act::Show(Page::Eq), 44 + delta))
            );
            assert!(input.event(0, 0, 0, &frame).is_none());
        }
    }
    #[test]
    fn same_position_after_resume_needs_a_fresh_press_but_no_motion() {
        let frame = Panel::default().render();
        let mut input = Contact::surface();
        input.decoder.restore_single_touch(44, 237);
        for (kind, code, value) in [(1, 330, 0), (0, 0, 0), (1, 330, 1), (0, 0, 0), (1, 330, 0)] {
            assert!(input.feed(kind, code, value, &frame).is_none());
        }
        assert_eq!(
            input.feed(0, 0, 0, &frame),
            Some((Act::Show(Page::Sub), 44))
        );
        assert!(input.feed(0, 0, 0, &frame).is_none());
    }
    #[test]
    fn slider_drag_previews_then_commits_once() {
        let mut panel = Panel {
            page: Page::Eq,
            ..Default::default()
        };
        let frame = panel.render();
        let mut input = Decoder::new(
            Axis {
                code: 0,
                min: 0,
                max: 839,
            },
            Axis {
                code: 1,
                min: 0,
                max: 479,
            },
        );
        for (t, c, v) in [
            (3, 0, 467),
            (3, 1, 264),
            (1, 330, 1),
            (0, 0, 0),
            (3, 0, 615),
            (0, 0, 0),
        ] {
            assert!(input.event(t, c, v, &frame).is_none());
        }
        let drawn = panel.preview(input.drag());
        assert_ne!(drawn.p.pixels.data(), frame.p.pixels.data());
        assert_eq!(panel.settings.mixer.gain(0), 0);
        input.event(1, 330, 0, &frame);
        let (action, x) = input.event(0, 0, 0, &frame).unwrap();
        assert!(input.drag().is_none());
        panel.apply(action, x);
        assert_eq!(panel.settings.mixer.gain(0), 10);
        assert_eq!(panel.render().p.pixels.data(), drawn.p.pixels.data());
        panel.apply(Act::Undo, 0);
        assert_eq!(panel.settings.mixer.gain(0), 0);
        assert!(!panel.settings.mixer.undo_ready());
    }
}
