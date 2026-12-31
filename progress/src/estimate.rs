//! Percentage and time remaining, learned from the last successful run.

use std::{fs, io, path::Path};

/// A step marker, printed as `AVH-STEP <current>/<total> <label>`.
pub fn step(line: &str) -> Option<(usize, usize, &str)> {
    let rest = line.strip_prefix("AVH-STEP ")?;
    let (count, label) = rest.split_once(' ')?;
    let (current, total) = count.split_once('/')?;
    let (current, total) = (current.parse().ok()?, total.parse().ok()?);
    (current >= 1 && current <= total && total <= 1000).then_some((current, total, label.trim()))
}

/// Cargo's status line names only the crate, so it is safe to publish.
pub fn compiling(line: &str) -> Option<&str> {
    line.trim_start()
        .strip_prefix("Compiling ")?
        .split_whitespace()
        .next()
}

/// Seconds taken by a successful run and when each of its steps started.
#[derive(Debug, PartialEq)]
pub struct Record {
    pub total: f64,
    pub steps: Vec<f64>,
}

impl Record {
    pub fn load(path: &Path) -> Option<Self> {
        let text = fs::read_to_string(path).ok()?;
        let mut numbers = text.split_whitespace().map(|word| word.parse::<f64>().ok());
        let total = numbers.next()??;
        let steps = numbers.collect::<Option<Vec<_>>>()?;
        (total.is_finite() && total > 0.0).then_some(Self { total, steps })
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut text = format!("{:.1}", self.total);
        for offset in &self.steps {
            text.push_str(&format!(" {offset:.1}"));
        }
        text.push('\n');
        fs::write(path, text)
    }
}

/// The step in progress and the elapsed seconds at which it began.
#[derive(Clone, Copy, Debug)]
pub struct Step {
    pub current: usize,
    pub total: usize,
    pub began: f64,
}

#[derive(Debug, PartialEq)]
pub struct Estimate {
    pub percent: f64,
    pub remaining: Option<f64>,
}

/// Prefer the last run's timing. Without it, count steps. With neither there
/// is nothing honest to report.
pub fn estimate(elapsed: f64, step: Option<Step>, last: Option<&Record>) -> Option<Estimate> {
    // A different number of steps means the job was asked to do other work.
    let last = last.filter(|last| {
        step.is_none_or(|step| last.steps.is_empty() || last.steps.len() == step.total)
    });
    if let Some(last) = last {
        let position = match step {
            Some(step) if !last.steps.is_empty() => {
                let from = last.steps[step.current - 1];
                let to = last.steps.get(step.current).copied().unwrap_or(last.total);
                from + (elapsed - step.began).clamp(0.0, (to - from).max(0.0))
            }
            _ => elapsed,
        };
        return Some(Estimate {
            percent: (position / last.total * 100.0).clamp(0.0, 99.0),
            remaining: Some((last.total - position).max(1.0)),
        });
    }
    let step = step?;
    let done = (step.current - 1) as f64;
    Some(Estimate {
        percent: done / step.total as f64 * 100.0,
        remaining: (step.current > 1).then(|| {
            let each = step.began / done;
            (each * (step.total as f64 - done) - (elapsed - step.began)).max(1.0)
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(current: usize, total: usize, began: f64) -> Option<Step> {
        Some(Step {
            current,
            total,
            began,
        })
    }

    #[test]
    fn reads_step_markers() {
        assert_eq!(
            step("AVH-STEP 3/8 Building the kernel"),
            Some((3, 8, "Building the kernel"))
        );
        for line in [
            "AVH-STEP 0/8 early",
            "AVH-STEP 9/8 late",
            "AVH-STEP 1/0 none",
            "AVH-STEP x/8 text",
            "noise AVH-STEP 1/8 prefix",
        ] {
            assert_eq!(step(line), None, "{line}");
        }
    }

    #[test]
    fn names_the_crate_being_compiled() {
        assert_eq!(compiling("   Compiling libc v0.2.1"), Some("libc"));
        assert_eq!(compiling("warning: unused"), None);
    }

    #[test]
    fn uses_the_last_run() {
        let last = Record {
            total: 200.0,
            steps: vec![],
        };
        assert_eq!(
            estimate(50.0, None, Some(&last)),
            Some(Estimate {
                percent: 25.0,
                remaining: Some(150.0)
            })
        );
        // Overrunning never claims completion.
        assert_eq!(
            estimate(500.0, None, Some(&last)),
            Some(Estimate {
                percent: 99.0,
                remaining: Some(1.0)
            })
        );
        assert_eq!(estimate(50.0, None, None), None);
    }

    #[test]
    fn follows_steps_that_run_early_or_late() {
        let last = Record {
            total: 100.0,
            steps: vec![0.0, 10.0, 90.0],
        };
        // Step three began far earlier than last time.
        assert_eq!(
            estimate(25.0, at(3, 3, 20.0), Some(&last)),
            Some(Estimate {
                percent: 95.0,
                remaining: Some(5.0)
            })
        );
        // Step one is running long and cannot pass step two.
        assert_eq!(
            estimate(60.0, at(1, 3, 0.0), Some(&last)).unwrap().percent,
            10.0
        );
    }

    #[test]
    fn counts_equal_steps_without_history() {
        assert_eq!(
            estimate(30.0, at(3, 4, 20.0), None),
            Some(Estimate {
                percent: 50.0,
                remaining: Some(10.0)
            })
        );
        assert_eq!(estimate(1.0, at(1, 4, 0.0), None).unwrap().remaining, None);
        // A record with another step count is ignored.
        let other = Record {
            total: 9.0,
            steps: vec![0.0],
        };
        assert_eq!(
            estimate(30.0, at(3, 4, 20.0), Some(&other))
                .unwrap()
                .percent,
            50.0
        );
    }

    #[test]
    fn keeps_times_between_runs() {
        let path = std::env::temp_dir().join(format!("avh-progress-{}", std::process::id()));
        let record = Record {
            total: 12.5,
            steps: vec![0.0, 2.5],
        };
        record.save(&path).unwrap();
        assert_eq!(Record::load(&path), Some(record));
        fs::write(&path, "not a number").unwrap();
        assert_eq!(Record::load(&path), None);
        fs::remove_file(&path).unwrap();
    }
}
