//! Create a filesystem for the VExpress development VM. Reference modules stay
//! out of the kernel's search path. The sole radio link selects the existing
//! Pioneer 4339 firmware. No board-specific calibration is assumed.
use crate::{
    check,
    inspect::{self, ROOTFS},
    run, sha, Result,
};
use std::{collections::BTreeMap, fs, path::Path, process::Command};

fn inventory(data: &[u8]) -> Result<BTreeMap<String, String>> {
    const SEP: &[u8] = b"#\n# START OF DATA - DO NOT MODIFY\n#\n";
    let end = data
        .windows(SEP.len())
        .position(|s| s == SEP)
        .ok_or("Missing SquashFS data marker")?;
    let payload = &data[end + SEP.len()..];
    let mut files = BTreeMap::new();
    for line in std::str::from_utf8(&data[..end])?.lines() {
        let a: Vec<_> = line.split_whitespace().collect();
        check(a.len() >= 6, "Bad pseudo file record")?;
        let record = if a[1] == "R" {
            let n: usize = a[6].parse()?;
            let p: usize = a[7].parse()?;
            format!(
                "{} {}",
                a[..7].join(" "),
                sha(payload.get(p..p + n).ok_or("Bad file slice")?)
            )
        } else {
            line.to_string()
        };
        check(
            files.insert(a[0].to_owned(), record).is_none(),
            "Duplicate inode",
        )?;
    }
    Ok(files)
}
fn snapshot(path: &str, dest: &str) -> Result<BTreeMap<String, String>> {
    inspect::squash(&["-pf", dest, path])?;
    inventory(&fs::read(dest)?)
}
pub fn stage() -> Result<()> {
    crate::build()?;
    if !Path::new("out/radios-armv7").is_file() {
        run(Command::new("bash").arg("drivers/build-virtual.sh"))?;
    }
    assemble()
}
pub fn assemble() -> Result<()> {
    let data = crate::checked_image()?;
    inspect::analyze(&data)?;
    let report: serde_json::Value = serde_json::from_slice(&fs::read("analysis/controls.json")?)?;
    let d = &report["driver_audit"];
    check(
        d["descriptors"]["descriptor_match"] == true
            && d["tag_match"] == true
            && d["missing"] == serde_json::json!([]),
        "Reference module build failed compatibility screening",
    )?;
    let tmp = format!("out/staging-{}", std::process::id());
    fs::create_dir(&tmp)?;
    let result = pack(&tmp, true);
    fs::remove_dir_all(&tmp)?;
    result
}
fn stock_transport(tmp: &str) -> Result<()> {
    let source = format!("{tmp}/transport.o");
    crate::compile(
        "armv7-unknown-linux-musleabihf",
        "tools/stock-usb.rs",
        &source,
        &[
            "--emit=obj",
            "--crate-type=lib",
            "-Crelocation-model=static",
        ],
    )?;
    for file in [
        "lib/libc-2.19-2014.04.so",
        "usr/lib/libusb-1.0.so.0.1.0",
        "usr/lib/libstdc++.so.6.0.19",
        "usr/lib/libaapsink.so",
    ] {
        let name = Path::new(file).file_name().unwrap();
        fs::write(
            Path::new(tmp).join(name),
            inspect::squash(&["-cat", ROOTFS, file])?,
        )?;
    }
    run(Command::new("ld.lld").args([
        "-m",
        "armelf_linux_eabi",
        "--dynamic-linker=/lib/ld-linux-armhf.so.3",
        "--allow-shlib-undefined",
        "-s",
        &source,
        "-L",
        tmp,
        "-l:libc-2.19-2014.04.so",
        "-l:libusb-1.0.so.0.1.0",
        "-l:libstdc++.so.6.0.19",
        "-l:libaapsink.so",
        "-o",
        "out/usb-check-armv7",
    ]))?;
    projection_helpers(tmp, "out")?;
    let spp = format!("{tmp}/spp.o");
    crate::compile(
        "armv7-unknown-linux-musleabihf",
        "receiver/platform/spp.rs",
        &spp,
        &["--emit=obj", "--crate-type=lib", "-Crelocation-model=pic"],
    )?;
    for path in ["lib/libgcc_s.so.1", "usr/lib/libbt_stack.so"] {
        let name = Path::new(path).file_name().unwrap();
        fs::write(
            Path::new(tmp).join(name),
            inspect::squash(&["-cat", ROOTFS, path])?,
        )?;
    }
    run(Command::new("ld.lld").args([
        "-m",
        "armelf_linux_eabi",
        "-shared",
        "-z",
        "defs",
        "-z",
        "relro",
        "-z",
        "now",
        "-soname",
        "libavh-spp.so",
        "-s",
        &spp,
        "-L",
        tmp,
        "-l:libbt_stack.so",
        "-l:libc-2.19-2014.04.so",
        "-l:libgcc_s.so.1",
        "-o",
        "out/libavh-spp.so",
    ]))?;
    let serial = format!("{tmp}/serial.o");
    crate::compile(
        "armv7-unknown-linux-musleabihf",
        "tools/spp-check.rs",
        &serial,
        &[
            "--emit=obj",
            "--crate-type=lib",
            "-Crelocation-model=static",
        ],
    )?;
    run(Command::new("ld.lld").args([
        "-m",
        "armelf_linux_eabi",
        "--dynamic-linker=/lib/ld-linux-armhf.so.3",
        "--allow-shlib-undefined",
        "-s",
        &serial,
        "-L",
        tmp,
        "-l:libc-2.19-2014.04.so",
        "-Lout",
        "-l:libavh-spp.so",
        "-rpath",
        "/opt/avh-lab",
        "-o",
        "out/spp-check-armv7",
    ]))?;
    stock_video(tmp)
}
// CarPlay helpers that link against the stock hard-float libraries.
fn projection_helpers(tmp: &str, out: &str) -> Result<()> {
    fs::write(
        Path::new(tmp).join("libc-2.19-2014.04.so"),
        inspect::squash(&["-cat", ROOTFS, "lib/libc-2.19-2014.04.so"])?,
    )?;
    let airplay = format!("{tmp}/airplay.o");
    crate::compile(
        "armv7-unknown-linux-musleabihf",
        "receiver/platform/airplay.rs",
        &airplay,
        &[
            "--emit=obj",
            "--crate-type=lib",
            "-Crelocation-model=static",
        ],
    )?;
    let mut ld = Command::new("ld.lld");
    ld.args([
        "-m",
        "armelf_linux_eabi",
        "--dynamic-linker=/lib/ld-linux-armhf.so.3",
        "--allow-shlib-undefined",
        "-s",
        &airplay,
        "-L",
        tmp,
        "-l:libc-2.19-2014.04.so",
    ]);
    for name in [
        "libgstreamer-0.10.so.0.30.0",
        "libisc.so",
        "libAirPlaySupport.so",
        "libAirPlay.so",
        "libCoreUtils.so",
        "libAudioStream.so",
        "libScreenStream.so",
    ] {
        fs::write(
            Path::new(tmp).join(name),
            inspect::squash(&["-cat", ROOTFS, &format!("usr/lib/{name}")])?,
        )?;
        ld.arg(format!("-l:{name}"));
    }
    run(ld.args(["-o", &format!("{out}/airplay-server-armv7")]))?;
    let mfi = format!("{tmp}/wired-mfi.o");
    crate::compile(
        "armv7-unknown-linux-musleabihf",
        "receiver/platform/wired-mfi.rs",
        &mfi,
        &[
            "--emit=obj",
            "--crate-type=lib",
            "-Crelocation-model=static",
        ],
    )?;
    run(Command::new("ld.lld").args([
        "-m",
        "armelf_linux_eabi",
        "--dynamic-linker=/lib/ld-linux-armhf.so.3",
        "--allow-shlib-undefined",
        "-z",
        "now",
        "-z",
        "relro",
        "-s",
        &mfi,
        "-L",
        tmp,
        "-l:libc-2.19-2014.04.so",
        "-l:libCoreUtils.so",
        "-o",
        &format!("{out}/avh-wired-mfi-armv7"),
    ]))?;
    let dns = format!("{tmp}/dns.o");
    crate::compile(
        "armv7-unknown-linux-musleabihf",
        "receiver/platform/airplay-info.rs",
        &dns,
        &[
            "--emit=obj",
            "--crate-type=lib",
            "-Crelocation-model=static",
        ],
    )?;
    fs::write(
        Path::new(tmp).join("libdns_sd.so.1"),
        inspect::squash(&["-cat", ROOTFS, "usr/lib/libdns_sd.so.1"])?,
    )?;
    run(Command::new("ld.lld").args([
        "-m",
        "armelf_linux_eabi",
        "--dynamic-linker=/lib/ld-linux-armhf.so.3",
        "--allow-shlib-undefined",
        "-s",
        &dns,
        "-L",
        tmp,
        "-l:libc-2.19-2014.04.so",
        "-l:libdns_sd.so.1",
        "-o",
        &format!("{out}/airplay-info-armv7"),
    ]))?;
    Ok(())
}

// The display owner and its isolated test program both use the vendor ABI.
fn stock_video(tmp: &str) -> Result<()> {
    for name in ["libgobject-2.0.so.0.4200.0", "libgstapp-0.10.so.0.25.0"] {
        fs::write(
            Path::new(tmp).join(name),
            inspect::squash(&["-cat", ROOTFS, &format!("usr/lib/{name}")])?,
        )?;
    }
    for (file, output, library) in [
        ("receiver/platform/video.rs", "out/libavh-video.so", true),
        ("tools/video-check.rs", "out/video-check-armv7", false),
    ] {
        let obj = format!("{tmp}/video.o");
        let relocation = if library {
            "-Crelocation-model=pic"
        } else {
            "-Crelocation-model=static"
        };
        crate::compile(
            "armv7-unknown-linux-musleabihf",
            file,
            &obj,
            &[
                "--emit=obj",
                "--crate-type=lib",
                relocation,
                "-Copt-level=3",
            ],
        )?;
        let mut linker = Command::new("ld.lld");
        linker.args([
            "-m",
            "armelf_linux_eabi",
            "--allow-shlib-undefined",
            "-z",
            "defs",
            "-z",
            "relro",
            "-z",
            "now",
            "-s",
            &obj,
            "-L",
            tmp,
            "-l:libc-2.19-2014.04.so",
            "-l:libgobject-2.0.so.0.4200.0",
            "-l:libgstreamer-0.10.so.0.30.0",
            "-l:libgstapp-0.10.so.0.25.0",
            "-l:libgcc_s.so.1",
        ]);
        if library {
            linker.args(["-shared", "-soname", "libavh-video.so"]);
        } else {
            linker.args([
                "--dynamic-linker=/lib/ld-linux-armhf.so.3",
                "-Lout",
                "-l:libavh-video.so",
                "-rpath",
                "/opt/avh-lab",
            ]);
        }
        run(linker.args(["-o", output]))?;
    }
    Ok(())
}
pub fn runtime() -> Result<()> {
    let tmp = format!("out/runtime-{}", std::process::id());
    fs::create_dir(&tmp)?;
    let result = pack(&tmp, false);
    fs::remove_dir_all(&tmp)?;
    result
}
fn pack(tmp: &str, lab: bool) -> Result<()> {
    if lab {
        stock_transport(tmp)?;
    }
    let snapshot_path = format!("{tmp}/original.pf");
    let original = snapshot(ROOTFS, &snapshot_path)?;
    check(original.len() == 1072, "Unexpected original file count")?;
    let candidate = format!("{tmp}/candidate.squashfs");
    let mut builder = Command::new("tools/bin/mksquashfs");
    let workers = std::env::var("JOBS")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|v| *v > 0)
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, usize::from))
        .to_string();
    let empty = format!("{tmp}/empty");
    fs::create_dir(&empty)?;
    builder.arg(empty).args([
        &candidate,
        "-root-time",
        "1542219835",
        "-root-mode",
        "0775",
        "-root-uid",
        "0",
        "-root-gid",
        "0",
        "-noappend",
        "-no-xattrs",
        "-comp",
        "xz",
        "-Xdict-size",
        "131072",
        "-b",
        "131072",
        "-processors",
        &workers,
        "-mkfs-time",
        "1542223442",
        "-no-progress",
        "-pf",
        &snapshot_path,
        "-p",
        "opt/avh-lab D 1542223442 755 0 0",
        "-p",
        "etc/init.d/S60material F 1542223442 755 0 0 cat drivers/S60material",
    ]);
    const RADIO_PATH: &str = "lib/firmware/brcm/brcmfmac4339-sdio.bin";
    builder.args([
        "-p",
        "lib/firmware/brcm D 1542223442 755 0 0",
        "-p",
        &format!("{RADIO_PATH} S 1542223442 777 0 0 ../bcm4339_sta.bin"),
    ]);
    let mut additions = vec![
        ("brcmutil.ko", "drivers/reference/brcmutil.ko", "644"),
        ("brcmfmac.ko", "drivers/reference/brcmfmac.ko", "644"),
        ("usbip-core.ko", "drivers/reference/usbip-core.ko", "644"),
        ("vhci-hcd.ko", "drivers/reference/vhci-hcd.ko", "644"),
        ("airplay-server", "out/airplay-server-armv7", "755"),
        ("avh-wired-mfi", "out/avh-wired-mfi-armv7", "700"),
        ("airplay-info", "out/airplay-info-armv7", "755"),
        ("avh-receiver", "out/receiver-armv7", "755"),
        ("libavh-spp.so", "out/libavh-spp.so", "755"),
        ("libavh-video.so", "out/libavh-video.so", "755"),
        ("avh-video.h", "receiver/platform/avh-video.h", "644"),
        ("avh-panel", "out/panel-armv7", "755"),
        ("Roboto-OFL.txt", "third_party/material/OFL.txt", "644"),
        (
            "Material-Symbols-LICENSE.txt",
            "third_party/material/LICENSE",
            "644",
        ),
        (
            "android-board.example.json",
            "fixtures/android-board.example.json",
            "644",
        ),
        ("avh-audio", "out/avh-audio-armv7", "755"),
        ("avh-settings.json", "fixtures/avh-settings.json", "644"),
        ("libm-LICENSE.txt", "third_party/libm/LICENSE.txt", "644"),
        ("LIVI-LICENSE.txt", "third_party/livi/LICENSE", "644"),
        ("LIVI-NOTICE.txt", "third_party/livi/NOTICE", "644"),
        ("musl-COPYRIGHT.txt", "third_party/musl/COPYRIGHT", "644"),
        ("avh-spp.h", "receiver/platform/avh-spp.h", "644"),
        (
            "README.txt",
            if lab {
                "drivers/LAB.txt"
            } else {
                "drivers/RUNTIME.txt"
            },
            "644",
        ),
    ];
    if lab {
        additions.extend([
            ("usb-check", "out/usb-check-armv7", "755"),
            ("spp-check", "out/spp-check-armv7", "755"),
            ("radios", "out/radios-armv7", "755"),
            ("radio-check", "out/radio-check-armv7", "755"),
            ("wireless", "out/wireless-armv7", "755"),
        ]);
    }
    for &(path, input, mode) in &additions {
        builder.arg("-p").arg(format!(
            "opt/avh-lab/{path} F 1542223442 {mode} 0 0 cat {input}"
        ));
    }
    run(&mut builder)?;
    let built = snapshot(&candidate, &format!("{tmp}/check.pf"))?;
    for (path, record) in &original {
        if Some(record) != built.get(path) {
            return Err(format!("Stock entry changed at {path}").into());
        }
    }
    check(
        built.len() == original.len() + additions.len() + 4,
        "Unexpected additions",
    )?;
    check(
        built
            .get(RADIO_PATH)
            .is_some_and(|s| s.ends_with(" ../bcm4339_sta.bin"))
            && !built.contains_key("lib/firmware/brcm/brcmfmac4339-sdio.txt"),
        "Invalid radio firmware map",
    )?;
    let service = "etc/init.d/S60material";
    let boot_script = inspect::squash(&["-cat", &candidate, service])?;
    check(
        built
            .get(service)
            .is_some_and(|s| s.starts_with("etc/init.d/S60material R 1542223442 755 0 0 "))
            && boot_script == fs::read("drivers/S60material")?
            && boot_script.ends_with(b"exec /opt/avh-lab/avh-panel service \"$@\"\n"),
        "Boot service permissions, executable or arguments changed",
    )?;
    for (name, input, _) in additions {
        let bytes = inspect::squash(&["-cat", &candidate, &format!("opt/avh-lab/{name}")])?;
        check(bytes == fs::read(input)?, "New file failed readback")?;
    }
    let artifact = if lab {
        "avh-lab.squashfs"
    } else {
        "avh-runtime.squashfs"
    };
    let dest = Path::new("out").join(artifact);
    let actual = fs::read(&candidate)?;
    check(
        inspect::word(&actual, 12) == 131072 && inspect::half(&actual, 20) == 4,
        "Expected 128 KiB XZ filesystem",
    )?;
    let span = 0x354b400 - 0x225f400;
    check(
        actual.len() <= span && actual.len() <= crate::board::ROOT_BUDGET,
        "Filesystem exceeds Z5190BT size budget",
    )?;
    fs::rename(&candidate, dest)?;
    let report = serde_json::json!({"artifact":artifact,"test_programs":lab,"stock_entries_preserved":original.len(),
        "panel_startup_script":format!("/{service}"),"panel_startup_script_sha256":sha(&boot_script),"physical_screen_ownership_verified":false,
        "new_paths":built.keys().filter(|p|!original.contains_key(*p)).collect::<Vec<_>>(),
        "compression":"xz","block_size":131072,"bytes":actual.len(),"stock_padded_span":span,"sha256":sha(&actual),"fits_original_span":actual.len()<=span,
        "device_tree_limit":crate::board::ROOT_BUDGET,"fits_partition":actual.len()<=crate::board::ROOT_BUDGET,
        "sdio_radio_firmware":RADIO_PATH,"board_qualified_calibration":false,"external_wifi_supported":false,
        "space_left_bytes":span as i64 - actual.len() as i64,"driver_autoload":false,"flashable":false,"radio_detected":null,"wireless_projection_verified":false});
    fs::write(
        if lab {
            "analysis/lab-image.json"
        } else {
            "analysis/runtime-image.json"
        },
        serde_json::to_string_pretty(&report)? + "\n",
    )?;
    println!(
        "Verified {artifact}, {} bytes, {} original entries matched.",
        actual.len(),
        original.len()
    );
    Ok(())
}

/// Build in a private directory with the firmware's own hard-float libraries.
/// Never let a previously built overlay supply stale wrappers or audio code.
fn build_dap_binaries(tmp: &str, workers: &str, spp_profiles: u8) -> Result<()> {
    let source = Path::new(tmp).join("linux-dap");
    let lib = Path::new(tmp).join("sysroot/lib");
    fs::create_dir(&source)?;
    fs::create_dir_all(&lib)?;
    for entry in fs::read_dir("linux-dap")? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_file()
            && (entry.file_name() == "Makefile"
                || matches!(
                    path.extension().and_then(|ext| ext.to_str()),
                    Some("c" | "h" | "ld" | "S" | "sh")
                ))
        {
            fs::copy(path, source.join(entry.file_name()))?;
        }
    }
    fs::write(
        lib.join("ld-linux-armhf.so.3"),
        inspect::squash(&["-cat", ROOTFS, "lib/ld-2.19-2014.04.so"])?,
    )?;
    for (name, abi) in [("c", 6), ("dl", 2), ("m", 6), ("pthread", 0)] {
        let stock = format!("lib/lib{name}-2.19-2014.04.so");
        let bytes = inspect::squash(&["-cat", ROOTFS, &stock])?;
        fs::write(lib.join(format!("lib{name}.so.{abi}")), bytes)?;
    }
    run(Command::new("make").current_dir(source).args([
        "-j",
        workers,
        "ARM_SYSROOT=../sysroot",
        &format!("AVH_SPP_PROFILES={spp_profiles}"),
        "arm",
    ]))?;
    Ok(())
}

/// The receiver and its helpers are rebuilt for every overlay. Copies left in
/// out/ by an older checkout must never reach an image.
fn build_projection_binaries(tmp: &str) -> Result<()> {
    let mut cargo = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo.env(
        "CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER",
        "rust-lld",
    );
    if std::env::var_os("CARGO_ENCODED_RUSTFLAGS").is_none()
        && std::env::var_os("RUSTFLAGS").is_none()
    {
        // Keep the builder's directory names out of the receiver image.
        let mut flags = format!(
            "--remap-path-prefix={}=/avh",
            std::env::current_dir()?.display()
        );
        if let Some(home) = std::env::var_os("HOME") {
            flags = format!(
                "--remap-path-prefix={}=/home\x1f{flags}",
                Path::new(&home).display()
            );
        }
        cargo.env("CARGO_ENCODED_RUSTFLAGS", flags);
    }
    run(cargo.args([
        "build",
        "--offline",
        "--locked",
        "--profile",
        "arm-lab",
        "--target-dir",
        "target/mobile",
        "--target",
        "armv7-unknown-linux-musleabihf",
        "-p",
        "avh-receiver",
    ]))?;
    fs::copy(
        "target/mobile/armv7-unknown-linux-musleabihf/arm-lab/avh-receiver",
        format!("{tmp}/receiver-armv7"),
    )?;
    projection_helpers(tmp, tmp)
}

/// Repack stock `analysis/resources/rootfs.squashfs` (128 KiB XZ) with the
/// native ARMv7 hard-float real-time stereo ALSA PCM library
/// (`libavh_dap.so`), `funcmng` ISC bridge (`libavh_isc_bridge.so`), CLI tool
/// (`avh-dap-ctl`), the Material preference store (`avh-prefsd` and its
/// `S71avh-prefs` starter), five same-basename `execve` wrappers, a numeric-only
/// diagnostic export (keeping every stock program byte-identical under
/// `/usr/lib/avh/real/<name>`), and the ABI-verified Linux 3.14.19 AIC8800D80
/// USB Wi-Fi 6 kernel modules, U02 firmware, `aic-modeswitch` helper and
/// non-blocking `S75avh-wifi` boot watcher. The Wi-Fi files come from
/// `./drivers/aic8800/build.sh`; only `AVH_WITHOUT_WIFI=1` leaves them out.
pub fn build_linux_dap_rootfs() -> Result<Vec<u8>> {
    check(
        sha(&fs::read(ROOTFS)?)
            == "032ef86f8c3f43c80a173a5cd6c4e5ac5e9e3737f0ddc2504809774e1af5c351",
        "Expected the unmodified 8.11 Linux filesystem for ARM linking and staging",
    )?;
    const WRAPPED: [&str; 6] = [
        "airplayclient",
        "aap_manager",
        "bluetooth",
        "mediaplay",
        "funcmng",
        "dump_log_to_usb",
    ];
    let artifacts: [(&str, &str); 13] = [
        // AVRCP volume works independently of wireless projection. With a zero
        // SPP profile mask, the adapter leaves stock RFCOMM registrations alone.
        (
            "usr/lib/avh/libavh_bt_spp.so",
            "linux-dap/build/arm/libavh_bt_spp.so",
        ),
        (
            "usr/lib/avh/libavh_dap.so",
            "linux-dap/build/arm/libavh_dap.so",
        ),
        (
            "usr/lib/avh/libavh_isc_bridge.so",
            "linux-dap/build/arm/libavh_isc_bridge.so",
        ),
        ("usr/lib/avh/avh-dap-ctl", "linux-dap/build/arm/avh-dap-ctl"),
        (
            "usr/bin/airplayclient",
            "linux-dap/build/arm/wrap/airplayclient",
        ),
        (
            "usr/bin/aap_manager",
            "linux-dap/build/arm/wrap/aap_manager",
        ),
        ("usr/bin/bluetooth", "linux-dap/build/arm/wrap/bluetooth"),
        ("usr/bin/mediaplay", "linux-dap/build/arm/wrap/mediaplay"),
        ("usr/bin/funcmng", "linux-dap/build/arm/wrap/funcmng"),
        // Material preferences & 3-boot flight recorder on /data.
        ("usr/sbin/avh-prefsd", "linux-dap/build/arm/avh-prefsd"),
        ("usr/sbin/avh-flightlog", "linux-dap/build/arm/avh-flightlog"),
        ("etc/init.d/S71avh-prefs", "linux-dap/avh-prefs-init.sh"),
        ("usr/bin/dump_log_to_usb", "linux-dap/avh-export.sh"),
    ];

    let wifi_artifacts = [
        (
            "lib/firmware/aic8800D80/aic_userconfig_8800d80.txt",
            "drivers/aic8800/out/rootfs/lib/firmware/aic8800D80/aic_userconfig_8800d80.txt",
            "644",
        ),
        (
            "lib/firmware/aic8800D80/fmacfw_8800d80_h_u02.bin",
            "drivers/aic8800/out/rootfs/lib/firmware/aic8800D80/fmacfw_8800d80_h_u02.bin",
            "644",
        ),
        (
            "lib/firmware/aic8800D80/fmacfw_8800d80_u02.bin",
            "drivers/aic8800/out/rootfs/lib/firmware/aic8800D80/fmacfw_8800d80_u02.bin",
            "644",
        ),
        (
            "lib/firmware/aic8800D80/fw_adid_8800d80_u02.bin",
            "drivers/aic8800/out/rootfs/lib/firmware/aic8800D80/fw_adid_8800d80_u02.bin",
            "644",
        ),
        (
            "lib/firmware/aic8800D80/fw_patch_8800d80_u02.bin",
            "drivers/aic8800/out/rootfs/lib/firmware/aic8800D80/fw_patch_8800d80_u02.bin",
            "644",
        ),
        (
            "lib/firmware/aic8800D80/fw_patch_8800d80_u02_ext0.bin",
            "drivers/aic8800/out/rootfs/lib/firmware/aic8800D80/fw_patch_8800d80_u02_ext0.bin",
            "644",
        ),
        (
            "lib/firmware/aic8800D80/fw_patch_table_8800d80_u02.bin",
            "drivers/aic8800/out/rootfs/lib/firmware/aic8800D80/fw_patch_table_8800d80_u02.bin",
            "644",
        ),
        (
            "lib/modules/3.14.19/extra/aic_load_fw.ko",
            "drivers/aic8800/out/rootfs/lib/modules/3.14.19/extra/aic_load_fw.ko",
            "644",
        ),
        (
            "lib/modules/3.14.19/extra/aic8800_fdrv.ko",
            "drivers/aic8800/out/rootfs/lib/modules/3.14.19/extra/aic8800_fdrv.ko",
            "644",
        ),
        (
            "lib/modules/3.14.19/extra/usbip-core.ko",
            "drivers/aic8800/out/rootfs/lib/modules/3.14.19/extra/usbip-core.ko",
            "644",
        ),
        (
            "lib/modules/3.14.19/extra/vhci-hcd.ko",
            "drivers/aic8800/out/rootfs/lib/modules/3.14.19/extra/vhci-hcd.ko",
            "644",
        ),
        (
            "usr/lib/avh/libavh_aap_bus.so",
            "linux-dap/build/arm/libavh_aap_bus.so",
            "755",
        ),
        (
            "usr/lib/avh/libavh_airplay_iface.so",
            "linux-dap/build/arm/libavh_airplay_iface.so",
            "755",
        ),
        ("usr/sbin/avh-receiver", "fresh/receiver-armv7", "755"),
        ("usr/sbin/airplay-info", "fresh/airplay-info-armv7", "755"),
        (
            "usr/sbin/airplay-server",
            "fresh/airplay-server-armv7",
            "755",
        ),
        ("usr/sbin/avh-wired-mfi", "fresh/avh-wired-mfi-armv7", "700"),
        (
            "etc/avh-wireless.json",
            "drivers/aic8800/avh-wireless.json",
            "644",
        ),
        (
            "usr/sbin/aic-modeswitch",
            "drivers/aic8800/out/rootfs/usr/sbin/aic-modeswitch",
            "755",
        ),
        (
            "usr/sbin/avh-wifi-setup.sh",
            "drivers/aic8800/avh-wifi-setup.sh",
            "755",
        ),
        (
            "etc/init.d/S75avh-wifi",
            "drivers/aic8800/S75avh-wifi",
            "755",
        ),
    ];
    let include_wifi = std::env::var_os("AVH_WITHOUT_WIFI").is_none_or(|v| v != "1");
    check(
        !include_wifi || Path::new("drivers/aic8800/out/rootfs").is_dir(),
        "Wi-Fi driver files are missing. Run ./drivers/aic8800/build.sh, or set AVH_WITHOUT_WIFI=1 for an audio-only overlay",
    )?;
    if include_wifi {
        run(Command::new("sha256sum")
            .current_dir("drivers/aic8800/out")
            .args(["--quiet", "--check", "SHA256SUMS"]))?;
    } else {
        println!("AVH_WITHOUT_WIFI=1: this image has NO wireless support.");
    }

    let tmp = format!("out/staging-dap-{}", std::process::id());
    if Path::new(&tmp).exists() {
        fs::remove_dir_all(&tmp)?;
    }
    fs::create_dir_all(&tmp)?;
    let result = (|| -> Result<Vec<u8>> {
        // Select the identity adapter only when the board uses the original
        // iAP accessory fields. An Android-only overlay leaves AVModule_iAP alone.
        let profile = format!("{tmp}/avh-wireless.json");
        let mut spp_profiles = 0;
        let mut wrapped = WRAPPED.to_vec();
        let mut wifi_artifacts = wifi_artifacts.to_vec();
        if include_wifi {
            build_projection_binaries(&tmp)?;
            fs::copy("drivers/aic8800/avh-wireless.json", &profile)?;
            run(Command::new("qemu-arm").args([
                "-cpu",
                "cortex-a9",
                &format!("{tmp}/receiver-armv7"),
                "validate",
                &profile,
            ]))?;
            let config: serde_json::Value = serde_json::from_slice(&fs::read(&profile)?)?;
            let wired = config["carplay"] == "pioneer_wired";
            spp_profiles = u8::from(wired || config["carplay"].is_object())
                | (u8::from(config["android_virtual_port"].is_u64()) << 1);
            check(spp_profiles != 0, "No wireless projection profile")?;
            if wired {
                wrapped.push("AVModule_iAP");
                wifi_artifacts.extend([
                    (
                        "usr/bin/AVModule_iAP",
                        "linux-dap/build/arm/wrap/AVModule_iAP",
                        "755",
                    ),
                    (
                        "usr/lib/avh/libavh_accessory.so",
                        "linux-dap/build/arm/libavh_accessory.so",
                        "755",
                    ),
                ]);
            }
        }
        let orig_pf = format!("{tmp}/original.pf");
        let original = snapshot(ROOTFS, &orig_pf)?;
        check(original.len() == 1072, "Unexpected original file count")?;

        let raw_pf = fs::read(&orig_pf)?;
        const SEP: &[u8] = b"#\n# START OF DATA - DO NOT MODIFY\n#\n";
        let sep_pos = raw_pf
            .windows(SEP.len())
            .position(|s| s == SEP)
            .ok_or("Missing SquashFS pseudo-file marker")?;
        let header = std::str::from_utf8(&raw_pf[..sep_pos])?;
        let mut relocated = 0usize;
        let mut new_header = String::with_capacity(header.len() + 256);
        for line in header.lines() {
            let mut matched = false;
            for name in &wrapped {
                let prefix = format!("usr/bin/{name} ");
                if let Some(rest) = line.strip_prefix(&prefix) {
                    new_header.push_str(&format!("usr/lib/avh/real/{name} {rest}\n"));
                    relocated += 1;
                    matched = true;
                    break;
                }
            }
            if !matched {
                new_header.push_str(line);
                new_header.push('\n');
            }
        }
        check(
            relocated == wrapped.len(),
            "Missing stock application while staging the Linux overlay",
        )?;

        let mut mod_pf_bytes = Vec::with_capacity(new_header.len() + raw_pf.len() - sep_pos);
        mod_pf_bytes.extend_from_slice(new_header.as_bytes());
        mod_pf_bytes.extend_from_slice(&raw_pf[sep_pos..]);
        let mod_pf = format!("{tmp}/relocated.pf");
        fs::write(&mod_pf, mod_pf_bytes)?;

        let empty = format!("{tmp}/empty");
        fs::create_dir(&empty)?;
        let candidate = format!("{tmp}/dap.squashfs");
        let workers = std::env::var("JOBS")
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|v| *v > 0)
            .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, usize::from))
            .to_string();
        build_dap_binaries(&tmp, &workers, spp_profiles)?;
        // Built files live in the private directory. Scripts come from source.
        let artifacts = artifacts.map(|(dst, src)| {
            if src.starts_with("linux-dap/build/") {
                (dst, format!("{tmp}/{src}"))
            } else {
                (dst, src.to_owned())
            }
        });
        let wifi_artifacts: Vec<_> = wifi_artifacts
            .into_iter()
            .map(|(dst, src, mode)| {
                let input = if src.starts_with("linux-dap/") {
                    format!("{tmp}/{src}")
                } else if let Some(name) = src.strip_prefix("fresh/") {
                    format!("{tmp}/{name}")
                } else if dst == "etc/avh-wireless.json" {
                    profile.clone()
                } else {
                    src.to_owned()
                };
                (dst, input, mode)
            })
            .collect();
        if include_wifi {
            for (_, src, _) in &wifi_artifacts {
                check(
                    Path::new(src).is_file(),
                    &format!(
                        "Incomplete AIC8800D80 Wi-Fi overlay: missing {src} (run ./drivers/aic8800/build.sh)"
                    ),
                )?;
            }
        }
        let mut builder = Command::new("tools/bin/mksquashfs");
        builder.arg(&empty).args([
            &candidate,
            "-root-time",
            "1542219835",
            "-root-mode",
            "0775",
            "-root-uid",
            "0",
            "-root-gid",
            "0",
            "-noappend",
            "-no-xattrs",
            "-comp",
            "xz",
            "-Xdict-size",
            "131072",
            "-b",
            "131072",
            "-processors",
            &workers,
            "-mkfs-time",
            "1542223442",
            "-no-progress",
            "-pf",
            &mod_pf,
            "-p",
            "usr/lib/avh D 1542223442 755 0 0",
            "-p",
            "usr/lib/avh/real D 1542223442 755 0 0",
        ]);
        for (dst, src) in &artifacts {
            builder.args(["-p", &format!("{dst} F 1542223442 755 0 0 cat {src}")]);
        }
        if include_wifi {
            builder.args([
                "-p",
                "lib/firmware/aic8800D80 D 1542223442 755 0 0",
                "-p",
                "usr/sbin/avh-wpa S 1542223442 777 0 0 /usr/sbin/wpa_supplicant",
            ]);
            for (dst, src, mode) in &wifi_artifacts {
                builder.args(["-p", &format!("{dst} F 1542223442 {mode} 0 0 cat {src}")]);
            }
        }
        run(&mut builder)?;

        // Verify exact readback of all relocated stock programs, all added files,
        // and all included wireless drivers, helpers and configuration.
        let built = snapshot(&candidate, &format!("{tmp}/built.pf"))?;
        let extra = artifacts.len()
            + 2
            + if include_wifi {
                wifi_artifacts.len() + 2
            } else {
                0
            };
        check(
            built.len() == original.len() + extra,
            &format!(
                "Unexpected Linux DAP rootfs entry count: {} vs expected {}",
                built.len(),
                original.len() + extra
            ),
        )?;
        for name in wrapped {
            let orig_bytes = inspect::squash(&["-cat", ROOTFS, &format!("usr/bin/{name}")])?;
            let real_bytes =
                inspect::squash(&["-cat", &candidate, &format!("usr/lib/avh/real/{name}")])?;
            check(
                orig_bytes == real_bytes,
                &format!("Relocated stock binary usr/lib/avh/real/{name} mismatch"),
            )?;
        }
        for (dst, src) in artifacts {
            let got = inspect::squash(&["-cat", &candidate, dst])?;
            check(
                got == fs::read(src)?
                    && built
                        .get(dst)
                        .is_some_and(|r| r.starts_with(&format!("{dst} R 1542223442 755 0 0 "))),
                &format!("Added overlay file {dst} failed readback"),
            )?;
        }
        if include_wifi {
            check(
                built.get("usr/sbin/avh-wpa").is_some_and(|record| {
                    record.split_whitespace().nth(1) == Some("S")
                        && record.ends_with(" /usr/sbin/wpa_supplicant")
                }) && built.contains_key("usr/sbin/wpa_supplicant"),
                "Wireless supplicant link failed readback",
            )?;
            for (dst, src, mode) in &wifi_artifacts {
                let got = inspect::squash(&["-cat", &candidate, dst])?;
                check(
                    got == fs::read(src)?
                        && built.get(*dst).is_some_and(|r| {
                            r.starts_with(&format!("{dst} R 1542223442 {mode} 0 0 "))
                        }),
                    &format!("Added AIC8800D80 Wi-Fi file {dst} failed readback"),
                )?;
            }
            println!(
                "Verified AIC8800D80 USB Wi-Fi overlay ({} files including S75avh-wifi).",
                wifi_artifacts.len()
            );
        }
        let profile = |bit: u8| {
            if spp_profiles & bit != 0 {
                "configured"
            } else {
                "disabled"
            }
        };
        println!(
            "Wireless Android Auto {}. Wireless CarPlay {}. No phone sessions tested by filesystem verification.",
            profile(2),
            profile(1)
        );
        let actual = fs::read(&candidate)?;
        let span = 0x354b400 - 0x225f400;
        check(
            inspect::word(&actual, 12) == 131072
                && inspect::half(&actual, 20) == 4
                && actual.len() <= span
                && actual.len() <= crate::board::ROOT_BUDGET,
            "Linux DAP SquashFS exceeds Z5190BT size budget or format",
        )?;
        Ok(actual)
    })();
    let _ = fs::remove_dir_all(&tmp);
    result
}
