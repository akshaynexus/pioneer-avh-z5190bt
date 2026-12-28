//! File-backed installation for an isolated ARM bench. No block device,
//! mount point, raw output path or receiver connection is accepted.
use crate::{check, package, sha, Result, AVH, SHA};
use std::{
    env,
    ffi::{OsStr, OsString},
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

const LENGTH: u64 = 56_409_088;
const USAGE: &str = "Use bench-update.sh apply material | apply stock | status | run [AUDIO-FILE]";
const CURRENT: &str = "current.img";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Edition {
    Stock,
    Material,
}

impl Edition {
    fn name(self) -> &'static str {
        match self {
            Self::Stock => "stock",
            Self::Material => "material",
        }
    }
    fn parse(kind: &OsStr) -> Result<Self> {
        if kind == "stock" {
            Ok(Self::Stock)
        } else if kind == "material" {
            Ok(Self::Material)
        } else {
            Err(USAGE.into())
        }
    }
}

fn image(path: &Path) -> Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)?;
    check(
        meta.is_file() && meta.len() == LENGTH,
        "Expected one regular 8.11 image",
    )?;
    fs::read(path).map_err(Into::into)
}

fn reference() -> Result<Vec<u8>> {
    let bytes = image(Path::new(AVH))?;
    check(
        sha(&bytes) == SHA,
        "Factory reference mismatch. No changes made",
    )?;
    Ok(bytes)
}

fn report() -> Result<serde_json::Value> {
    let path = if Path::new("BUILD.json").is_file() {
        "reports/experimental-container.json"
    } else {
        package::REPORT
    };
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

/// A Material install always requires its exact original. The reverse path
/// is independent of the custom image, its report, and even the current bytes.
fn source(edition: Edition) -> Result<Vec<u8>> {
    let factory = reference()?;
    if edition == Edition::Stock {
        return Ok(factory);
    }
    let custom = image(Path::new(package::FILE))?;
    package::check_pair(&factory, &custom, &report()?)?;
    Ok(custom)
}

fn selected(path: &Path) -> Result<(Edition, String)> {
    let bytes = image(path)?;
    let digest = sha(&bytes);
    if digest == SHA {
        return Ok((Edition::Stock, digest));
    }
    let manifest = report()?;
    check(
        manifest["sha256"] == digest,
        "Unknown installed image. Apply stock to restore the file-backed bench",
    )?;
    package::check_pair(&reference()?, &bytes, &manifest)?;
    Ok((Edition::Material, digest))
}

fn private(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    check(
        meta.is_dir()
            && meta.uid() == fs::metadata("/proc/self")?.uid()
            && meta.mode() & 0o022 == 0,
        "The bench needs an owned directory without group or public writes",
    )
}

struct Bench {
    root: PathBuf,
    lock: File,
}

struct Pending(PathBuf);
impl Drop for Pending {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

impl Bench {
    fn open(base: &Path) -> Result<Self> {
        check(base.is_absolute(), "Use an absolute local state directory")?;
        let app = base.join("avh-z5190bt");
        fs::DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(&app)?;
        private(&app)?;
        let root = app.join("bench-811");
        fs::DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(&root)?;
        private(&root)?;
        let lock = File::open(&root)?;
        lock.try_lock()
            .map_err(|e| format!("Cannot lock virtual receiver. Close its other launcher. {e}"))?;
        Ok(Self { root, lock })
    }
    fn active(&self) -> PathBuf {
        self.root.join(CURRENT)
    }
    fn exists(&self) -> Result<bool> {
        match fs::symlink_metadata(self.active()) {
            Ok(m) => {
                check(
                    m.is_file() && m.nlink() == 1 && m.uid() == self.lock.metadata()?.uid(),
                    "Refusing a linked, shared or nonregular installation",
                )?;
                Ok(true)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.into()),
        }
    }
    // Keep the old file through all fallible copy, validation and boot steps.
    // The final rename is in the same directory. An interrupted staging file
    // has no effect on the next launch and is never selected as a fallback.
    fn replace(&self, bytes: &[u8], trial: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
        self.exists()?;
        let unique = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let path = self
            .root
            .join(format!(".incoming-{}-{unique}", std::process::id()));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        let staged = Pending(path);
        file.write_all(bytes)?;
        file.sync_all()?;
        let inode = file.metadata()?.ino();
        drop(file);
        let compare = || -> Result<()> {
            let m = fs::symlink_metadata(&staged.0)?;
            check(
                m.is_file()
                    && m.ino() == inode
                    && m.nlink() == 1
                    && m.len() == bytes.len() as u64
                    && fs::read(&staged.0)? == bytes,
                "Trial image failed readback",
            )
        };
        compare()?;
        trial(&staged.0)?;
        compare()?;
        self.exists()?;
        fs::rename(&staged.0, self.active())?;
        self.lock
            .sync_all()
            .map_err(|e| format!("Image selected but durability is unknown. Check status. {e}"))?;
        check(
            fs::read(self.active())? == bytes,
            "Installed image failed final readback",
        )
    }
}

fn trial(edition: Edition, path: &Path) -> Result<()> {
    let status = Command::new("tools/boot-vm.sh")
        .args(["--trial", edition.name()])
        .arg(path)
        .status()?;
    check(
        status.success(),
        "Cold boot failed. The previous bench selection is unchanged",
    )
}

fn start(bench: &Bench, song: Option<&OsString>) -> Result<()> {
    check(
        bench.exists()?,
        "No image selected. Run bench-update.sh apply material or apply stock first",
    )?;
    let path = bench.active();
    match selected(&path)?.0 {
        Edition::Stock => {
            check(
                song.is_none(),
                "The original application processor and audio are unavailable in this guest",
            )?;
            println!(
                "Starting original Linux. The factory display processor is outside this emulator."
            );
            trial(Edition::Stock, &path)
        }
        Edition::Material => {
            let program = if Path::new("BUILD.json").is_file() {
                "./run-boot.sh"
            } else {
                "tools/run-boot.sh"
            };
            let status = Command::new(program)
                .env("AVH_BENCH_IMAGE", path)
                .args(song)
                .status()?;
            check(status.success(), "Material viewer exited unsuccessfully")
        }
    }
}
pub fn run(args: Vec<OsString>) -> Result<()> {
    let base = env::var_os("XDG_STATE_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .ok_or("No local state directory")?;
    let bench = Bench::open(&base)?;
    println!(
        "Local ARM bench only. No Pioneer updater, vehicle storage or USB device is accessed."
    );
    match args.as_slice() {
        [action, name] if action == "apply" => {
            let edition = Edition::parse(name)?;
            let data = source(edition)?;
            let digest = sha(&data);
            println!("Trial boot of {} 8.11 · SHA-256 {digest}", edition.name());
            bench.replace(&data, |p| trial(edition, p))?;
            println!("AVH-INSTALL {} verified {digest}", edition.name());
            if edition == Edition::Stock {
                println!(
                    "Factory Linux is selected. Your saved Material preferences are separate."
                );
            }
            Ok(())
        }
        [action] if action == "status" => {
            if bench.exists()? {
                let (edition, digest) = selected(&bench.active())?;
                println!("AVH-SELECTED {} {digest}", edition.name());
            } else {
                println!("AVH-SELECTED none");
            }
            Ok(())
        }
        [cmd] if cmd == "run" => start(&bench, None),
        [cmd, song] if cmd == "run" => start(&bench, Some(song)),
        _ => Err(USAGE.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    struct Tmp(PathBuf);
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn isolated(name: &str) -> Tmp {
        let path = env::temp_dir().join(format!(
            "avh-{name}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
        Tmp(path)
    }
    #[test]
    fn a_failed_boot_or_changed_trial_leaves_the_old_selection() {
        let base = isolated("staging");
        let b = Bench::open(&base.0).unwrap();
        assert!(!b.exists().unwrap());
        b.replace(b"factory", |_| Ok(())).unwrap();
        assert!(b
            .replace(b"custom!", |_| Err("startup failure".into()))
            .is_err());
        assert!(b
            .replace(b"custom!", |p| Ok(fs::write(p, b"damaged")?))
            .is_err());
        assert_eq!(fs::read(b.active()).unwrap(), b"factory");
        assert_eq!(fs::read_dir(&b.root).unwrap().count(), 1);
        b.replace(b"custom!", |p| {
            assert_eq!(fs::read(p)?, b"custom!");
            Ok(())
        })
        .unwrap();
        assert_eq!(fs::read(b.active()).unwrap(), b"custom!");
        assert!(b
            .replace(b"factory", |_| Err("startup failure".into()))
            .is_err());
        assert_eq!(fs::read(b.active()).unwrap(), b"custom!");
        b.replace(b"factory", |_| Ok(())).unwrap();
        assert_eq!(fs::read(b.active()).unwrap(), b"factory");
    }
    #[test]
    fn concurrent_updates_and_links_cannot_replace_unrelated_files() {
        let base = isolated("exclusive");
        let b = Bench::open(&base.0).unwrap();
        assert!(Bench::open(&base.0).is_err());
        let other = base.0.join("other");
        fs::write(&other, b"untouched").unwrap();
        symlink(&other, b.active()).unwrap();
        assert!(b.replace(b"edit", |_| Ok(())).is_err());
        fs::remove_file(b.active()).unwrap();
        fs::hard_link(&other, b.active()).unwrap();
        assert!(b.replace(b"edit", |_| Ok(())).is_err());
        assert_eq!(fs::read(&other).unwrap(), b"untouched");
    }
    #[test]
    fn only_known_editions_are_allowed() {
        assert_eq!(Edition::parse(OsStr::new("stock")).unwrap(), Edition::Stock);
        assert_eq!(
            Edition::parse(OsStr::new("material")).unwrap(),
            Edition::Material
        );
        assert!(Edition::parse(OsStr::new("/dev/test")).is_err());
        let dir = isolated("truncated");
        let p = dir.0.join("incomplete.img");
        fs::write(&p, b"short").unwrap();
        assert!(image(&p).is_err());
    }
}
