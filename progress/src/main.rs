//! Run a build command and report its progress to AK Code.
//!
//! Output passes through unchanged. Each successful run is timed, and the next
//! run of the same job reports a percentage and time remaining from it.
//! Interrupting the command withdraws the entry.

mod estimate;

use akcode_progress::{BuildReporter, BuildState, EnvConfig, LaneHandle, TransportMode};
use estimate::{Record, Step};
use std::{
    io::{self, BufRead, BufReader, IsTerminal, Read, Write},
    os::unix::process::ExitStatusExt,
    path::PathBuf,
    process::{Command, ExitCode, Stdio},
    sync::{
        atomic::{AtomicI32, Ordering},
        Arc, Mutex, MutexGuard,
    },
    thread,
    time::{Duration, Instant},
};

const POLL: Duration = Duration::from_millis(200);
/// How long an interrupted command may take to clean up before we leave.
const GRACE: Duration = Duration::from_secs(20);

static SIGNAL: AtomicI32 = AtomicI32::new(0);

extern "C" fn note_signal(signal: libc::c_int) {
    SIGNAL.store(signal, Ordering::Relaxed);
}

fn watch_signals() {
    let handler = note_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
    for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        // SAFETY: the handler only stores to an atomic. A signal the caller
        // chose to ignore stays ignored.
        unsafe {
            if libc::signal(signal, handler) == libc::SIG_IGN {
                libc::signal(signal, libc::SIG_IGN);
            }
        }
    }
}

#[derive(Default)]
struct Seen {
    step: Option<Step>,
    offsets: Vec<f64>,
    label: String,
    compiling: String,
}

impl Seen {
    fn observe(&mut self, line: &str, elapsed: f64) {
        if let Some((current, total, label)) = estimate::step(line) {
            // A skipped step starts and ends where the next one starts.
            self.offsets.resize(current - 1, elapsed);
            self.offsets.push(elapsed);
            self.step = Some(Step {
                current,
                total,
                began: elapsed,
            });
            self.label = format!("{label} ({current}/{total})");
            self.compiling.clear();
        } else if let Some(name) = estimate::compiling(line) {
            self.compiling = format!("Compiling {name}");
        }
    }

    fn detail(&self, elapsed: f64) -> String {
        let parts: Vec<&str> = [self.label.as_str(), self.compiling.as_str()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect();
        if parts.is_empty() {
            let seconds = elapsed as u64;
            format!("Running for {}m {:02}s", seconds / 60, seconds % 60)
        } else {
            parts.join(" · ")
        }
    }

    /// Times are only worth keeping when every step was announced.
    fn record(&self, total: f64) -> Option<Record> {
        let complete = self
            .step
            .is_none_or(|step| self.offsets.len() == step.total);
        complete.then(|| Record {
            total: total.max(0.1),
            steps: self.offsets.clone(),
        })
    }
}

fn lock(seen: &Mutex<Seen>) -> MutexGuard<'_, Seen> {
    seen.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn forward(
    source: impl Read + Send + 'static,
    mut sink: impl Write + Send + 'static,
    seen: Arc<Mutex<Seen>>,
    started: Instant,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut source = BufReader::new(source);
        let mut line = Vec::new();
        loop {
            line.clear();
            match source.read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    // Keep draining if our own output closes, so the child
                    // never blocks on a full pipe.
                    let _ = sink.write_all(&line).and_then(|()| sink.flush());
                    let text = String::from_utf8_lossy(&line);
                    lock(&seen).observe(text.trim_end(), started.elapsed().as_secs_f64());
                }
            }
        }
    })
}

fn publish(
    lane: &LaneHandle,
    seen: &Mutex<Seen>,
    last: Option<&Record>,
    elapsed: f64,
    best: &mut f64,
) {
    let (step, detail) = {
        let seen = lock(seen);
        (seen.step, seen.detail(elapsed))
    };
    lane.set_detail(detail);
    if let Some(estimate) = estimate::estimate(elapsed, step, last) {
        // The bar never runs backwards when a step finishes early or late.
        *best = best.max(estimate.percent);
        lane.set_percent(*best);
        if let Some(remaining) = estimate.remaining {
            lane.set_eta(Duration::from_secs_f64(remaining.ceil()));
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let (job, program, rest) = match args.as_slice() {
        [job, separator, program, rest @ ..] if separator == "--" => {
            (job.to_string_lossy().into_owned(), program, rest)
        }
        _ => {
            eprintln!("Usage: avh-progress JOB -- COMMAND [ARGS...]");
            return ExitCode::from(2);
        }
    };

    let history = PathBuf::from("out/progress-times").join(job.replace('/', "_"));
    let last = Record::load(&history);
    let benchmark = job.ends_with("compare") || job.ends_with("-bench") || job == "startup";

    let id = EnvConfig::from_env().build_id_for("pioneer-avh", &job);
    let mut build = BuildReporter::new(id, format!("Pioneer · {job}")).group_id("pioneer-avh");
    // Keep terminal control sequences out of redirected logs.
    if !io::stderr().is_terminal() {
        build = build.with_transport(TransportMode::HttpOnly);
    }
    // Sampling would add load beside the programs a benchmark is timing.
    if !benchmark {
        build = build.with_resource_sampling(Duration::from_secs(2));
    }
    let tick = Duration::from_secs(if benchmark { 5 } else { 1 });
    let lane = build.lane("main", job.as_str());
    // Sent before any work starts, so this replaces the previous attempt.
    lane.set_state(BuildState::Indeterminate);

    watch_signals();
    let child = Command::new(program)
        .args(rest)
        .env("AVH_PROGRESS_ACTIVE", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(error) => {
            eprintln!("avh-progress: cannot start the command: {error}");
            build.fail("Could not start");
            return ExitCode::from(127);
        }
    };
    lane.set_pid(child.id());

    let started = Instant::now();
    let seen = Arc::new(Mutex::new(Seen::default()));
    let mut readers = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        readers.push(forward(stdout, io::stdout(), seen.clone(), started));
    }
    if let Some(stderr) = child.stderr.take() {
        readers.push(forward(stderr, io::stderr(), seen.clone(), started));
    }

    let mut best = 0.0;
    let mut published = started;
    let mut interrupted = None;
    let status = loop {
        let signal = SIGNAL.load(Ordering::Relaxed);
        if signal != 0 && interrupted.is_none() {
            interrupted = Some((signal, Instant::now()));
            // SAFETY: the child has not been reaped, so its ID is still ours.
            unsafe { libc::kill(child.id() as libc::pid_t, signal) };
        }
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {}
            Err(error) => {
                eprintln!("avh-progress: cannot wait for the command: {error}");
                break None;
            }
        }
        if interrupted.is_some_and(|(_, at)| at.elapsed() > GRACE) {
            break None;
        }
        if interrupted.is_none() && published.elapsed() >= tick {
            published = Instant::now();
            publish(
                &lane,
                &seen,
                last.as_ref(),
                started.elapsed().as_secs_f64(),
                &mut best,
            );
        }
        thread::sleep(POLL);
    };

    // A signal sent to the whole group can end the child before we see it.
    let signal = match SIGNAL.load(Ordering::Relaxed) {
        0 => interrupted.map(|(signal, _)| signal),
        signal => Some(signal),
    };
    if let Some(signal) = signal {
        // Leftover grandchildren may hold the pipes open, so do not wait.
        build.cancel();
        return ExitCode::from(u8::try_from(128 + signal).unwrap_or(1));
    }

    for reader in readers {
        let _ = reader.join();
    }
    let code = status.map_or(1, |status| {
        status
            .code()
            .unwrap_or_else(|| 128 + status.signal().unwrap_or(0))
    });
    if code == 0 {
        if let Some(record) = lock(&seen).record(started.elapsed().as_secs_f64()) {
            let _ = record.save(&history);
        }
        lane.finish();
        build.finish();
    } else {
        let reason = format!("{job} failed with exit code {code}");
        lane.fail(reason.as_str());
        build.fail(reason);
    }
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}
