//! Which parts of the surface changed since the display last copied it.
use super::{Area, H, W};
use alloc::boxed::Box;

const SCREEN: u32 = W * H;

/// Up to three `[x0, y0, x1, y1]` rectangles. Unused ones are all zero. They
/// cover every added area and can overlap.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Dirty([[u16; 4]; 3]);

fn size(r: [u16; 4]) -> u32 {
    (u32::from(r[2]) - u32::from(r[0])) * (u32::from(r[3]) - u32::from(r[1]))
}

fn join(a: [u16; 4], b: [u16; 4]) -> [u16; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

impl Dirty {
    /// Join two rectangles when that adds fewer pixels than this. Each one
    /// costs the display some partly covered tiles along its edges.
    const SLACK: u32 = 8 * W;

    pub fn full() -> Self {
        Self([[0, 0, W as u16, H as u16], [0; 4], [0; 4]])
    }
    pub fn rects(&self) -> [[u16; 4]; 3] {
        self.0
    }
    /// An upper bound on the number of pixels covered.
    pub fn pixels(&self) -> u32 {
        self.0.iter().map(|&r| size(r)).sum::<u32>().min(SCREEN)
    }
    pub fn add(&mut self, r: Area) {
        let x = |v: i32| v.clamp(0, W as i32) as u16;
        let y = |v: i32| v.clamp(0, H as i32) as u16;
        self.insert([x(r.0), y(r.1), x(r.0 + r.2), y(r.1 + r.3)]);
    }
    pub fn add_all(&mut self, other: Self) {
        for r in other.0 {
            self.insert(r);
        }
    }
    fn insert(&mut self, r: [u16; 4]) {
        if r[0] >= r[2] || r[1] >= r[3] {
            return;
        }
        let [a, b, c] = self.0;
        let mut all = [a, b, c, r];
        // Join the cheapest pair until the rest fit and are worth keeping apart.
        loop {
            let used = all.iter().filter(|r| r[2] != 0).count();
            let mut best = (if used > 3 { u32::MAX } else { Self::SLACK }, 0, 0);
            for i in 1..4 {
                for j in 0..i {
                    if all[i][2] != 0 && all[j][2] != 0 {
                        let sum = size(all[i]) + size(all[j]);
                        let waste = size(join(all[i], all[j])).saturating_sub(sum);
                        if waste < best.0 {
                            best = (waste, i, j);
                        }
                    }
                }
            }
            let (_, i, j) = best;
            if i == 0 {
                break;
            }
            all[j] = join(all[i], all[j]);
            all[i] = [0; 4];
        }
        let mut kept = all.into_iter().filter(|r| r[2] != 0);
        self.0 = core::array::from_fn(|_| kept.next().unwrap_or_default());
    }
}

const COLS: usize = 21;
const ROWS: usize = 30;
const TILE_W: usize = W as usize / COLS;
const TILE_H: usize = H as usize / ROWS;

/// One 32-bit checksum per 40 x 16 pixel tile. They find what an ordinary
/// repaint changed without a second frame. A change to a single pixel always
/// shows. Any other change is missed with a chance of about one in four
/// billion per tile, and then stays hidden until something redraws the tile.
#[derive(Default)]
pub struct Tiles(Option<Box<[[u32; COLS]; ROWS]>>);

fn sign(rows: &[[u32; W as usize]]) -> [u32; COLS] {
    // Every step is reversible, so a differing pixel cannot cancel itself.
    let step = |h: u32, px: u32| (h.rotate_left(5) ^ px).wrapping_mul(0x9e37_79b1);
    let mut sums = [[0x811c_9dc5u32, 0x0100_0193]; COLS];
    for row in rows {
        for (sum, tile) in sums.iter_mut().zip(row.as_chunks::<TILE_W>().0) {
            // Two chains let the core overlap the multiplications.
            let [mut a, mut b] = *sum;
            for &[p, q, r, s] in tile.as_chunks::<4>().0 {
                a = step(step(a, p), r);
                b = step(step(b, q), s);
            }
            *sum = [a, b];
        }
    }
    sums.map(|[a, b]| a ^ b.rotate_left(16))
}

impl Tiles {
    pub fn forget(&mut self) {
        self.0 = None;
    }
    pub fn known(&self) -> bool {
        self.0.is_some()
    }
    /// Record these pixels. Returns the tiles that differ from the previous
    /// call, or nothing on the first one.
    pub fn update(&mut self, px: &[u32]) -> Dirty {
        let mut dirty = Dirty::default();
        let known = self.known();
        let sums = self.0.get_or_insert_with(|| Box::new([[0; COLS]; ROWS]));
        let bands = px.as_chunks::<{ W as usize }>().0.as_chunks::<TILE_H>().0;
        for ((y, old), rows) in sums.iter_mut().enumerate().zip(bands) {
            let new = sign(rows);
            let mut x = 0;
            while known && x < COLS {
                let from = x;
                while x < COLS && new[x] != old[x] {
                    x += 1;
                }
                dirty.add(Area(
                    (from * TILE_W) as i32,
                    (y * TILE_H) as i32,
                    ((x - from) * TILE_W) as i32,
                    TILE_H as i32,
                ));
                x += 1;
            }
            *old = new;
        }
        dirty
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn covers(d: &Dirty, x: i32, y: i32) -> bool {
        d.0.iter().any(|r| {
            (i32::from(r[0])..i32::from(r[2])).contains(&x)
                && (i32::from(r[1])..i32::from(r[3])).contains(&y)
        })
    }

    #[test]
    fn rectangles_cover_every_added_area() {
        let mut seed = 5u32;
        let mut next = |n: i32| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as i32 % n
        };
        for _ in 0..400 {
            let mut d = Dirty::default();
            let mut added = Vec::new();
            for _ in 0..1 + next(7) {
                let r = Area(next(900) - 30, next(520) - 20, next(200), next(200));
                d.add(r);
                added.push(r);
                for r in &added {
                    for y in (r.1.max(0)..(r.1 + r.3).min(480)).step_by(7) {
                        for x in (r.0.max(0)..(r.0 + r.2).min(840)).step_by(7) {
                            assert!(covers(&d, x, y), "{added:?} {d:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn distant_areas_stay_apart_and_close_ones_join() {
        let mut d = Dirty::default();
        d.add(Area(0, 0, 0, 30));
        assert_eq!(d, Dirty::default());
        d.add(Area(100, 10, 40, 40));
        d.add(Area(700, 420, 40, 40));
        assert_eq!(d.pixels(), 3200);
        d.add(Area(140, 10, 40, 40));
        assert_eq!(d.rects()[2], [0; 4]);
        assert_eq!(d.pixels(), 4800);
        d.add(Area(0, 0, 840, 480));
        assert_eq!(d, Dirty::full());
    }

    #[test]
    fn tiles_report_every_changed_pixel() {
        let mut px = vec![0xff10_1418u32; SCREEN as usize];
        let mut tiles = Tiles::default();
        assert_eq!(tiles.update(&px), Dirty::default());
        for i in (0..px.len()).step_by(1009) {
            px[i] ^= 1;
            let d = tiles.update(&px);
            assert!(covers(&d, (i % 840) as i32, (i / 840) as i32));
            assert_eq!(d.pixels(), 640);
            if i > 60_000 {
                break;
            }
        }
        assert_eq!(tiles.update(&px), Dirty::default());
    }
}
