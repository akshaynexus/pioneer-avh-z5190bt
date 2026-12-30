//! Volatile ARM bench installation. No calls to a flash utility, block device,
//! bootloader or kernel module loader. The literal, fixed file list is the only
//! content that install or uninstall will touch.
use std::{
    env,
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::Path,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const AREA: &str = "/tmp/avh-811-test";
const PAYLOAD: &[(&str, &[u8], u32)] = &[
    (
        "libavh-video.so",
        include_bytes!("../out/libavh-video.so"),
        0o600,
    ),
    (
        "avh-video.h",
        include_bytes!("../receiver/platform/avh-video.h"),
        0o600,
    ),
    ("avh-panel", include_bytes!("../out/panel-armv7"), 0o700),
    (
        "avh-receiver",
        include_bytes!("../out/receiver-armv7"),
        0o700,
    ),
    ("avh-audio", include_bytes!("../out/avh-audio-armv7"), 0o700),
    (
        "avh-wired-mfi",
        include_bytes!("../out/avh-wired-mfi-armv7"),
        0o700,
    ),
    (
        "airplay-server",
        include_bytes!("../out/airplay-server-armv7"),
        0o700,
    ),
    (
        "airplay-info",
        include_bytes!("../out/airplay-info-armv7"),
        0o700,
    ),
    (
        "libavh-spp.so",
        include_bytes!("../out/libavh-spp.so"),
        0o600,
    ),
    (
        "avh-spp.h",
        include_bytes!("../receiver/platform/avh-spp.h"),
        0o600,
    ),
    (
        "example-settings.json",
        include_bytes!("../fixtures/avh-settings.json"),
        0o600,
    ),
    (
        "example-board.json",
        include_bytes!("../fixtures/android-board.example.json"),
        0o600,
    ),
    (
        "Roboto-OFL.txt",
        include_bytes!("../third_party/material/OFL.txt"),
        0o600,
    ),
    (
        "Symbols-LICENSE.txt",
        include_bytes!("../third_party/material/LICENSE"),
        0o600,
    ),
    (
        "LIVI-LICENSE.txt",
        include_bytes!("../third_party/livi/LICENSE"),
        0o600,
    ),
    (
        "LIVI-NOTICE.txt",
        include_bytes!("../third_party/livi/NOTICE"),
        0o600,
    ),
    (
        "musl-COPYRIGHT.txt",
        include_bytes!("../third_party/musl/COPYRIGHT"),
        0o600,
    ),
    (
        "libm-LICENSE.txt",
        include_bytes!("../third_party/libm/LICENSE.txt"),
        0o600,
    ),
];
fn private_folder(dir: &Path) -> Result<()> {
    let m = fs::symlink_metadata(dir)?;
    extern "C" {
        fn geteuid() -> u32;
    }
    // SAFETY: the C library get-euid call takes no arguments.
    if !m.is_dir() || m.mode() & 0o777 != 0o700 || m.uid() != unsafe { geteuid() } {
        return Err("Expected a private directory owned by the current user".into());
    }
    Ok(())
}
fn verify(dir: &Path) -> Result<()> {
    private_folder(dir)?;
    for &(name, bytes, mode) in PAYLOAD {
        let p = dir.join(name);
        let m = fs::symlink_metadata(&p)?;
        if !m.is_file()
            || m.nlink() != 1
            || m.mode() & 0o777 != mode
            || m.len() != bytes.len() as u64
            || fs::read(&p)? != bytes
        {
            return Err(format!("Installed file differs from this release: {name}").into());
        }
    }
    Ok(())
}
fn install(dir: &Path) -> Result<()> {
    if dir.try_exists()? {
        verify(dir)?;
        println!("This same build is already installed. No files changed.");
        return Ok(());
    }
    fs::DirBuilder::new().mode(0o700).create(dir)?;
    let mut created = Vec::new();
    let result = (|| -> Result<()> {
        private_folder(dir)?;
        for &(name, bytes, mode) in PAYLOAD {
            let p = dir.join(name);
            let mut f = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(mode)
                .open(&p)?;
            created.push(p);
            f.write_all(bytes)?;
            f.sync_all()?;
        }
        verify(dir)
    })();
    if let Err(e) = result {
        for p in created {
            let _ = fs::remove_file(p);
        }
        let _ = fs::remove_dir(dir);
        return Err(e);
    }
    println!(
        "ARM test applications verified in {}. No services started.",
        dir.display()
    );
    Ok(())
}
fn uninstall(dir: &Path) -> Result<()> {
    verify(dir)?;
    // Refuse to start removing anything if extra profiles or changes exist.
    if fs::read_dir(dir)?.count() != PAYLOAD.len() {
        return Err("The installation contains extra files. Preserve them separately before removing this build.".into());
    }
    for &(name, _, _) in PAYLOAD {
        fs::remove_file(dir.join(name))?;
    }
    fs::remove_dir(dir)?;
    println!("Removed the verified ARM test applications.");
    Ok(())
}
fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    let dir = Path::new(AREA);
    match *args.as_slice() {
        ["install"] => install(dir),
        ["verify"] => {
            verify(dir)?;
            println!("All {} files match the embedded build.", PAYLOAD.len());
            Ok(())
        }
        ["uninstall"] => uninstall(dir),
        [] | ["--help"] => {
            println!("AVH-Z5190BT 8.11 ARM test applications for an authorized Linux bench.\nUsage: avh-bench install | verify | uninstall\nLocation: {AREA}\nNo USB firmware update, autostart, or kernel changes.");
            Ok(())
        }
        _ => Err("Use install, verify or uninstall".into()),
    }
}
