//! Offline AVH workbench. Packages are local files. No device writer.
mod bench;
mod board;
mod compression;
mod donor;
mod inspect;
mod module_layout;
mod package;
mod resources;
mod services;
mod stage;
mod trace;
mod vm;
use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha256};
use std::{env, fs, io, path::Path, process::Command};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const SHA: &str = "f7521771fb45afd11c3946a9b3b986ffff5370c744b855c255f7bd9068af0269";
const ZIP_SHA: &str = "9c94280499c7223950d667f884dcd0e849756c52cfc92c70b7f34c7ecb66d5ee";
const AVH: &str = "firmware/CVJ2791-G.avh";
const ZIP: &str = "firmware/CVJ2791-G.zip";
fn check(yes: bool, reason: &str) -> Result<()> {
    if !yes {
        return Err(io::Error::new(io::ErrorKind::InvalidData, reason).into());
    }
    Ok(())
}
fn run(cmd: &mut Command) -> Result<Vec<u8>> {
    let output = cmd.output()?;
    if !output.status.success() {
        return Err(format!(
            "{cmd:?} failed with {}\n{}{}",
            output.status,
            String::from_utf8_lossy(&output.stderr),
            String::from_utf8_lossy(&output.stdout)
        )
        .into());
    }
    Ok(output.stdout)
}
fn sha(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn checked_image() -> Result<Vec<u8>> {
    let data = fs::read(AVH)?;
    check(
        data.len() == 56409088 && sha(&data) == SHA,
        "Wrong image. This map is only for CVJ2791-G 8.11",
    )?;
    Ok(data)
}
fn verify() -> Result<()> {
    let zip = fs::read(ZIP)?;
    check(sha(&zip) == ZIP_SHA, "Stock ZIP has changed")?;
    let image = checked_image()?;
    check(
        run(Command::new("unzip").args(["-p", ZIP, "CVJ2791-G/CVJ2791-G.avh"]))? == image,
        "Archive disagrees with extracted image",
    )?;
    run(Command::new("md5sum")
        .current_dir("firmware")
        .args(["-c", "CVJ2791-G.md5"]))?;
    println!("Official stock ZIP, extracted image and supplied MD5 agree. AVH SHA-256 {SHA}");
    Ok(())
}
fn compile(target: &str, source: &str, output: &str, flags: &[&str]) -> Result<()> {
    run(Command::new("rustc")
        .args([
            "--edition=2021",
            "--target",
            target,
            "-Copt-level=s",
            "-Cpanic=abort",
        ])
        .args(flags)
        .args([source, "-o", output]))?;
    Ok(())
}
fn web() -> Result<()> {
    fs::create_dir_all("out")?;
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    run(Command::new(&cargo).args([
        "rustc",
        "--release",
        "--locked",
        "-p",
        "avh-controls",
        "--target",
        "wasm32-unknown-unknown",
        "--target-dir",
        "target/embedded",
        "--lib",
        "--crate-type",
        "cdylib",
        "--",
        "-Cpanic=abort",
        "-Cstrip=symbols",
    ]))?;
    fs::copy(
        "target/embedded/wasm32-unknown-unknown/release/avh_controls.wasm",
        "out/controls.wasm",
    )?;
    let template = fs::read_to_string("prototype/panel.html.in")?;
    check(
        template.matches("%%CONTROLS%%").count() == 1,
        "Missing WASM insertion point",
    )?;
    let mut html = template
        .replace(
            "%%MATERIAL_CSS%%",
            &fs::read_to_string("prototype/material.css")?,
        )
        .replace(
            "%%MATERIAL_JS%%",
            &fs::read_to_string("prototype/material.js")?,
        )
        .replace(
            "%%PREFERENCES_JS%%",
            &fs::read_to_string("prototype/preferences.js")?,
        )
        .replace(
            "%%SETTINGS_JS%%",
            &fs::read_to_string("prototype/settings.js")?,
        )
        .replace(
            "%%SETTINGS_CSS%%",
            &fs::read_to_string("prototype/settings.css")?,
        )
        .replace(
            "%%AUDIO_KEYS%%",
            &serde_json::to_string(avh_controls::dsp::cabin::FIELDS.as_slice())?,
        )
        .replace(
            "%%SETTINGS_DATA%%",
            &serde_json::to_string(&serde_json::from_str::<serde_json::Value>(
                &fs::read_to_string("state/pages.json")?,
            )?)?,
        )
        .replace(
            "%%CONTROLS%%",
            &STANDARD.encode(fs::read("out/controls.wasm")?),
        )
        .replace(
            "%%PROCESSOR%%",
            &fs::read_to_string("prototype/processor.js")?,
        );
    for font in ["roboto-400", "roboto-500", "symbols"] {
        html = html.replace(
            &format!("%%{font}%%"),
            &STANDARD.encode(fs::read(format!("third_party/material/{font}.woff2"))?),
        );
    }
    let licenses = ["material/OFL.txt", "material/LICENSE", "libm/LICENSE.txt"]
        .map(|name| fs::read_to_string(format!("third_party/{name}")));
    for file in licenses {
        html.push_str(&format!("\n<!--\n{}\n-->", file?.replace("--", "- -")))
    }
    fs::write("headunit.html", html)?;
    Ok(())
}
fn bare() -> Result<()> {
    fs::create_dir_all("out")?;
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    run(Command::new(cargo).args([
        "rustc",
        "--release",
        "--locked",
        "-p",
        "avh-controls",
        "--target",
        "armv7a-none-eabi",
        "--target-dir",
        "target/bare",
        "--lib",
        "--",
        "-Ctarget-cpu=cortex-a9",
    ]))?;
    fs::copy(
        "target/bare/armv7a-none-eabi/release/libavh_controls.rlib",
        "out/libavh_controls.rlib",
    )?;
    Ok(())
}
fn arm() -> Result<()> {
    fs::create_dir_all("out")?;
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    // One invocation builds the dependency graph once and schedules every
    // available Rust compilation unit through Cargo's jobserver.
    run(Command::new(cargo)
        .env(
            "CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER",
            "rust-lld",
        )
        .args([
            "build",
            "--locked",
            "--profile",
            "arm-lab",
            "--target-dir",
            "target/mobile",
            "--target",
            "armv7-unknown-linux-musleabihf",
            "-p",
            "avh-wireless",
            "-p",
            "avh-receiver",
            "-p",
            "avh-panel",
            "-p",
            "avh-audio",
            "-p",
            "radio-check",
            "--features",
            "avh-receiver/bluez,avh-audio/joc",
        ]))?;
    for (name, target) in [
        ("avh-wireless", "wireless"),
        ("avh-receiver", "receiver"),
        ("avh-panel", "panel"),
        ("avh-audio", "avh-audio"),
        ("radio-check", "radio-check"),
    ] {
        fs::copy(
            format!("target/mobile/armv7-unknown-linux-musleabihf/arm-lab/{name}"),
            format!("out/{target}-armv7"),
        )?;
    }
    Ok(())
}
fn demo() -> Result<()> {
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    run(Command::new(cargo).args([
        "run",
        "--release",
        "--locked",
        "-p",
        "avh-panel",
        "--",
        "demo",
        "out/panel",
    ]))?;
    Ok(())
}
fn build() -> Result<()> {
    web()?;
    bare()?;
    arm()?;
    demo()?;
    println!(
        "Built the browser, native panel, Cortex-A9 controls, audio, receiver and guest services."
    );
    Ok(())
}
fn probe() -> Result<()> {
    use std::io::Write;
    let data = checked_image()?;
    inspect::analyze(&data)?;
    trace::disassemble(&data)?;
    fs::create_dir_all("out")?;
    run(Command::new("rustc").args([
        "--edition=2021",
        "-Copt-level=2",
        "tools/probe.rs",
        "-L",
        "tools/lib",
        "-o",
        "out/probe",
    ]))?;
    let mut child = Command::new("out/probe")
        .env("LD_LIBRARY_PATH", fs::canonicalize("tools/lib")?)
        .stdin(std::process::Stdio::piped())
        .spawn()?;
    child.stdin.take().unwrap().write_all(&data)?;
    check(child.wait()?.success(), "CPU simulation failed")
}
fn main() -> Result<()> {
    // The portable launcher runs from a saved kit, where the original Cargo
    // checkout may be unavailable. Never send it back to a build machine path.
    if env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("bench")) {
        return bench::run(env::args_os().skip(2).collect());
    }
    let exe = env::current_exe()?;
    let cwd = env::current_dir()?;
    let root = exe
        .ancestors()
        .chain(cwd.ancestors())
        .find(|p| {
            p.join("tools/build.mk").is_file()
                && p.join("src/package.rs").is_file()
                && p.join("Cargo.toml").is_file()
        })
        .ok_or("Use bench-update.sh in a saved build, or run pioneer from the source project")?;
    env::set_current_dir(root)?;
    match env::args().nth(1).as_deref(){
        Some("verify")=>verify(),
        Some("layout")=>package::stock(),
        Some("native-assemble")=>{verify()?;package::controller::native::build()},
        Some("native-original")=>package::controller::native::original(),
        Some("native-export-version")=>package::controller::native::export_version(),
        Some("native-export-linux-dap")=>package::controller::native::export_linux_dap(),
        Some("native-linux-check")=>{
            verify()?;
            let rootfs = stage::build_linux_dap_rootfs()?;
            println!("Linux rootfs readback passed ({} bytes). No update image written.",rootfs.len());
            Ok(())
        },
        Some("stock-export-version")=>{verify()?;package::controller::native::export_stock_version()},
        Some("linux6-pack-dry-run")=>{
            let args: Vec<String> = env::args().skip(2).collect();
            check(
                (3..=5).contains(&args.len()),
                "usage: pioneer linux6-pack-dry-run <zImage> <dtb> <rootfs> [P1_VER] [MM.mm]",
            )?;
            let part1_ver = match args.get(3) {
                Some(s) => s.parse::<u32>()?,
                None => 820,
            };
            let part0_ver = match args.get(4) {
                Some(s) => Some(package::parse_version(s)?),
                None => None,
            };
            package::create_linux6_dry_run(
                Path::new(&args[0]),
                Path::new(&args[1]),
                Path::new(&args[2]),
                part1_ver,
                part0_ver,
            )
        },
        Some("receiver-image")=>{verify()?;package::controller::build()},
        Some("pack")=>{verify()?;stage::stage()?;package::create()},
        Some("check-pack")=>package::check_saved(),
        Some("test-pack")=>vm::test_package(true),
        Some("retest-pack")=>vm::test_package(false),
        Some("web")=>web(),
        Some("bare")=>bare(),
        Some("arm")=>arm(),
        Some("assemble")=>{verify()?;stage::assemble()?;package::create()},
        Some("inspect")=>inspect::analyze(&checked_image()?),
        Some("lab")=>stage::stage(),
        Some("vm-root")=>{stage::stage()?;stage::runtime()},
        Some("vm")=>vm::boot(),
        Some("vm-gerda")=>vm::boot_guests(&[vm::Guest::Gerda]),
        Some("vm-lts")=>vm::boot_guests(&[vm::Guest::Lts]),
        Some("vm-both")=>vm::boot_guests(&[vm::Guest::Legacy,vm::Guest::Lts]),
        Some("compare")=>donor::report(),
        Some("probe")=>probe(),
        Some("stock-xz-blocks")=>compression::shard(env::args().nth(2).ok_or("Missing XZ worker")?.parse()?),
        Some("stock-xz-report")=>compression::report(),
        Some("driver")=>{ let s=Command::new("bash").arg("drivers/build-reference.sh").status()?;check(s.success(),"Kbuild failed")?;inspect::analyze(&checked_image()?) },
        Some("graphics")=>resources::extract(&checked_image()?),
        None|Some("build")=>build(),
        Some("all")=>{
            verify()?;
            probe()?;
            if Path::new("firmware/reference-only").is_dir(){donor::report()?}
            else{println!("Reference images absent. Skipping the optional donor comparison.")}
            vm::boot()
        },
        _=>Err("usage: cargo run -- [web|bare|arm|assemble|build|verify|layout|native-assemble|native-original|receiver-image|pack|check-pack|test-pack|retest-pack|linux6-pack-dry-run|inspect|graphics|compare|lab|vm-root|vm|vm-lts|vm-gerda|vm-both|probe|driver|bench|all]".into())
    }
}
