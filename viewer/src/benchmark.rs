//! Timings of complete frames returned by the running guest. We never count
//! polls, repeated frames, or a host redraw of an earlier guest frame.
use super::{display, Event, Instant, Panel, Path, Result, Settings, Texture, WindowCanvas};
use sha2::{Digest, Sha256};

const STEPS: usize = 12;
const MOVES: usize = 6 * STEPS;

fn x(step: usize) -> u16 {
    (296 + (344 * step + STEPS / 2) / STEPS).clamp(298, 638) as u16
}

fn step_at(index: usize) -> usize {
    STEPS - ((index + 1) % (2 * STEPS)).abs_diff(STEPS)
}

fn percentile(sorted: &[u128], q: usize) -> u128 {
    sorted[(sorted.len() * q).div_ceil(100) - 1]
}

pub(super) struct Trial<'a, 't> {
    canvas: &'a mut WindowCanvas,
    texture: &'a mut Texture<'t>,
    taps: Vec<(u16, u16, u128, u128, u128, usize)>,
}

impl<'a, 't> Trial<'a, 't> {
    pub fn new(canvas: &'a mut WindowCanvas, texture: &'a mut Texture<'t>) -> Self {
        Self {
            canvas,
            texture,
            taps: Vec::new(),
        }
    }
    pub fn tap(&mut self, p: &mut Panel, x: u16, y: u16) -> Result<()> {
        let before = p.pixels.clone();
        let start = Instant::now();
        let down = p.exchange(Event::Down(x, y))?;
        let up = p.exchange(Event::Up(x, y))?;
        let micros = start.elapsed().as_micros();
        if !up.changed || p.pixels == before {
            return Err(format!("No change after tap at {x},{y}").into());
        }
        self.taps.push((
            x,
            y,
            micros,
            down.received.duration_since(start).as_micros(),
            up.received.duration_since(start).as_micros(),
            down.bytes + up.bytes,
        ));
        display(self.canvas, self.texture, p)
    }
    pub fn report(mut self) {
        // Exclude the host SDL blit, validation and screenshot writes.
        // Each sample includes the full touch and the new guest video frame.
        for (i, (x, y, us, down, frame, bytes)) in self.taps.iter().enumerate() {
            println!("AVH-TOUCH {i} {x} {y} {us} {down} {frame} {bytes}");
        }
        self.taps.sort_unstable_by_key(|t| t.2);
        let percentile = |q: usize| self.taps[(self.taps.len() * q).div_ceil(100) - 1].2;
        println!(
            "AVH-RESPONSE {} {} {} {}",
            self.taps.len(),
            percentile(50),
            percentile(95),
            percentile(100)
        );
    }
    /// Exercise all 13 calibrated bass positions before timing. Compare each
    /// subsequent move to its full warmup frame, in both directions. Cancel the
    /// preview to avoid consuming an undo step or changing the sound profile.
    pub fn sweep(&mut self, panel: &mut Panel, profile: &Path) -> Result<()> {
        let initial = panel.pixels.clone();
        let saved = Settings::load(profile)?;
        let mut frames: Vec<Vec<u8>> = Vec::with_capacity(STEPS + 1);
        let mut digest = Sha256::new();
        for step in 0..=STEPS {
            let event = if step == 0 {
                Event::Down(x(step), 263)
            } else {
                Event::Move(x(step), 263)
            };
            if !panel.send(event)? || frames.contains(&panel.pixels) {
                return Err(format!("Missing or repeated EQ preview at step {step}").into());
            }
            digest.update(&panel.pixels);
            frames.push(panel.pixels.clone());
        }
        // Return to the first position before starting the stopwatch.
        if !panel.send(Event::Move(x(0), 263))? || panel.pixels != frames[0] {
            return Err("EQ preview did not return to its first position".into());
        }
        let mut samples = Vec::with_capacity(MOVES);
        let start = Instant::now();
        for index in 0..MOVES {
            let step = step_at(index);
            let begin = Instant::now();
            let response = panel.exchange(Event::Move(x(step), 263))?;
            let us = response.received.duration_since(begin).as_micros();
            if !response.changed || panel.pixels != frames[step] {
                return Err(format!("Incorrect EQ frame at move {index}, step {step}").into());
            }
            display(self.canvas, self.texture, panel)?;
            samples.push((step, us, response.bytes, begin.elapsed().as_micros()));
        }
        let elapsed = start.elapsed().as_micros();
        if !panel.send(Event::Cancel)?
            || panel.pixels != initial
            || Settings::load(profile)? != saved
        {
            return Err("Cancelled EQ sweep changed pixels or profile".into());
        }
        println!("AVH-SWEEP-SHA256 {:x}", digest.finalize());
        for (i, (step, us, bytes, presented)) in samples.iter().enumerate() {
            println!("AVH-DRAG {i} {} {us} {bytes} {presented}", x(*step));
        }
        let mut latencies = samples.iter().map(|s| s.1).collect::<Vec<_>>();
        latencies.sort_unstable();
        let late = |hz| samples.iter().filter(|s| s.3 * hz > 1_000_000).count();
        // Milliframes/s from the uninterrupted wall interval, including host
        // comparison and SDL's dummy display. This is not a monitor refresh rate.
        println!(
            "AVH-FRAMES {MOVES} {elapsed} {} {} {} {} {} {} {} {}",
            MOVES as u128 * 1_000_000_000 / elapsed,
            percentile(&latencies, 50),
            percentile(&latencies, 95),
            percentile(&latencies, 99),
            latencies[MOVES - 1],
            late(60u128),
            late(30u128),
            samples.iter().map(|s| s.2).sum::<usize>()
        );
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_move_changes_exactly_one_calibrated_step() {
        let mut previous = 0;
        for step in (0..MOVES).map(step_at) {
            assert_eq!(step.abs_diff(previous), 1);
            let travel = usize::from(x(step) - 296);
            assert_eq!((travel * STEPS + 172) / 344, step);
            previous = step;
        }
        assert_eq!(previous, 0);
        assert_eq!(percentile(&[1, 2, 4, 7], 50), 2);
        assert_eq!(percentile(&[1, 2, 4, 7], 95), 7);
    }
}
