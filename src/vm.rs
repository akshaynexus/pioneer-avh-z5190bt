//! Build provenance for the isolated ARM integration run. Never label a
//! virtual station, a listening port or a version exchange as a phone session.
use crate::{check, sha, stage, Result};
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};
const IMAGE: &str = "out/avh-lab.squashfs";
const KERNEL: &str = "out/vm/zImage";
const DTB: &str = "out/vm/vexpress-v2p-ca9.dtb";
#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Guest {
    Legacy,
    Lts,
    Gerda,
}
impl Guest {
    fn release(self) -> &'static str {
        match self {
            Self::Legacy => "3.14.19",
            Self::Lts | Self::Gerda => "6.18.71-avh-lab",
        }
    }
    fn log(self) -> &'static str {
        match self {
            Self::Legacy => "out/vm/boot.log",
            Self::Lts => "out/vm/boot-lts.log",
            Self::Gerda => "out/vm/boot-gerda.log",
        }
    }
    fn matches_board(self, log: &str) -> bool {
        log.lines()
            .filter(|s| *s == "AVH-GERDA-WIRELESS-READY")
            .count()
            == usize::from(self == Self::Gerda)
    }
    fn boot(self, projection: bool) -> Command {
        let mut cmd = Command::new("bash");
        cmd.arg("tools/boot-vm.sh");
        if self != Self::Legacy {
            cmd.arg(if projection {
                "--wireless-projection-lts"
            } else {
                "--wireless-lts"
            });
        }
        if self == Self::Gerda {
            cmd.arg("--gerda");
        }
        cmd
    }
    fn report(self) -> &'static str {
        match self {
            Self::Legacy => "analysis/virtual-tests.json",
            Self::Lts => "analysis/virtual-tests-lts.json",
            Self::Gerda => "analysis/virtual-tests-gerda.json",
        }
    }
}
const MARKERS:&[(&str,&str)]=&[
    ("arm_ui","native panel 840x480 source order, 13 bands, A/B, subwoofer, day and night passed"),
    ("admission","panel changed and restored wireless admission through the local socket"),
    ("settings","detailed settings, favorites and computed speaker delays passed"),
    ("evdev","Linux evdev taps fed native EQ, sub and night parameters into framebuffer and saved settings"),
    ("pcm","live PCM 4.1 sub channel changed from silent to active after panel taps"),
    ("balance","pinned fader and balance changed live PCM to rear left and sub only"),
    ("sdio_modules","Broadcom modules registered on upstream guest kernel, no SDIO device attached"),
    ("ap","receiver AP on 5180 MHz WPA2-PSK CCMP completed"),
    ("bt","virtual Bluetooth pairing completed"),
    ("wpp","Android-WPP settings via RFCOMM"),
    ("android_serial","Android setup crossed the linked ARM SPP relay"),
    ("android_association","wlan1 station 5180 MHz WPA2-PSK CCMP completed"),
    ("android_oem","stock PipeTransport selected bus, initialized AOA and located endpoints"),
    ("android_version","Pioneer libaapsink through VHCI and WLAN passed AAP version exchange"),
    ("android_receiver","packaged Android receiver confirmed handoff and released the virtual port"),
    ("android_reconnect","Android port reused and released after early disconnect"),
    ("apple_wired_auth","wired CarPlay rejected absent bus, wired contention and stock certificate failure"),
    ("apple_wired_identity","receiver loaded wired accessory fields and rejected missing identity"),
    ("iap2","iAP2 link frames carried guest Wi-Fi messages only, no MFi identity"),
    ("apple_serial","iAP2 setup crossed the linked ARM SPP relay"),
    ("apple_association","wlan2 station 5180 MHz WPA2-PSK CCMP completed"),
    ("discovery","stock AirPlay Bonjour lookup across encrypted Wi-Fi passed"),
    ("apple_options","stock AirPlay responded over Wi-Fi IPv4 and IPv6 link-local"),
    ("apple_owned","Pioneer helper owned the listener and accepted IPv6 connection"),
    ("apple_controller","Pioneer connected to the chosen virtual CarPlay controller over Wi-Fi"),
    ("scope","setup-message and virtual network tests only. No phone sessions."),
    ("finish","PASS"),
];
fn evidence(log: &str, guest: Guest) -> Result<Value> {
    let lines: Vec<_> = log
        .lines()
        .filter_map(|s| s.strip_prefix("AVH-LAB "))
        .collect();
    check(
        lines.last() == Some(&"PASS") && !lines.iter().any(|s| s.starts_with("FAIL")),
        "Incomplete guest run",
    )?;
    let mut milestones = serde_json::Map::new();
    let boots: Vec<_> = lines
        .iter()
        .filter_map(|s| s.strip_prefix("booted from read-only SquashFS on "))
        .collect();
    let lts_init = log
        .lines()
        .filter(|s| *s == "AVH-LTS-WIRELESS-READY")
        .count();
    check(
        boots == [guest.release()]
            && lts_init == usize::from(guest != Guest::Legacy)
            && guest.matches_board(log)
            && !log.contains("AVH-LTS-WIRELESS-FAIL"),
        "Wrong kernel, missing module setup or duplicate boot",
    )?;
    milestones.insert(
        "guest".into(),
        format!("booted from read-only SquashFS on {}", guest.release()).into(),
    );
    for &(key, value) in MARKERS {
        if lines.iter().filter(|&&s| s == value).count() != 1 {
            return Err(format!("Missing or repeated guest milestone {key}").into());
        }
        milestones.insert(key.to_string(), value.into());
    }
    let bus = lines
        .iter()
        .find_map(|s| {
            s.strip_prefix("local virtual bus ")?
                .strip_suffix(" available to Pioneer")?
                .parse::<u8>()
                .ok()
        })
        .ok_or("Missing bus identity")?;
    check(matches!(bus, 1 | 2), "Unsupported virtual bus")?;
    let service = lines
        .iter()
        .find(|s| s.starts_with("local DNS-SD "))
        .ok_or("No local service report")?;
    let known = service
        .split_ascii_whitespace()
        .find_map(|field| field.strip_prefix("complete=")?.parse::<bool>().ok())
        .ok_or("Unrecognized local-service state")?;
    Ok(
        json!({"milestones":milestones,"virtual_bus":bus,"local_service_summary":service,
        "complete_public_carplay_metadata":known,"simulated_peers":true,"physical_devices_attached":false,
        "end_to_end_phone_sessions_verified":{"wireless_android_auto":false,"wireless_carplay":false},
        "android_receiver_mode":"android over virtual RFCOMM","android_aap_version_exchange":true,
        "apple_control_socket_verified":true,"apple_mfi_session_verified":false,
        "apple_wired_auth_rejection_verified":true,
        "native_bluetooth_app_integrated":false,"hardware_radio_verified":false,"hardware_audio_or_display_verified":false,
        "aim":"ARM guest with synthetic clients and selected real 8.11 library calls. No physical Pioneer, iPhone or Android phone.",
        "flashable":false}),
    )
}
const STARTUP: &[(&str, &str)] = &[
    (
        "init",
        "original Panasonic init handed off to BusyBox on read-only AVH root",
    ),
    (
        "autostart",
        "rcS launched the installed Material service on Home",
    ),
    (
        "home",
        "Material Home verified on the 840x480 framebuffer against RGBA output",
    ),
    ("touch", "virtual touch opened EQ and set bass to +2 dB"),
    ("priority", "suspend blocked input and output until resume"),
    (
        "surface",
        "owner received Settings after handoff in the same session",
    ),
    ("video","Pioneer GStreamer UYVY Settings and EQ frames matched the video sink caps and source pixels"),
    ("illumination","illumination switched night 14 and day 48 with dark appearance retained"),
    ("spatial","dark UI adjusted 5.1.4 JOC and the packaged ARM monitor changed 9248 frames"),
    ("stop", "packaged stop hook released the panel"),
    ("finish", "PASS"),
];
fn startup_evidence(log: &str) -> Result<Value> {
    let events = log.lines().filter_map(|s| s.strip_prefix("AVH-BOOT "));
    check(
        events.eq(STARTUP.iter().map(|(_, event)| *event))
            && log
                .lines()
                .filter(|s| {
                    *s == "AVH-LAB mounted AVH runtime read-only with test programs in separate RAM"
                })
                .count()
                == 1,
        "Incomplete or out-of-order packaged startup run",
    )?;
    let mut checks = serde_json::Map::new();
    for &(key, message) in STARTUP {
        checks.insert(key.to_string(), message.into());
    }
    Ok(
        json!({"milestones":checks,"pid1":["/init","/sbin/init"],"physical_driver_tree_hidden_in_guest":true,"service":"/etc/init.d/S60material",
        "panel":"/opt/avh-lab/avh-panel","entry_screen":"Home","initial_theme":"Dark","initial_day_request":100,
        "local_joc_monitor_frames":9248,"speaker_render":"5.1.4","phone_audio_verified":false,"virtual_framebuffer":true,
        "stock_busybox_rcs":true,"stock_application_cpu_emulated":false,"physical_display_verified":false,
        "physical_touch_verified":false,"startup_log_sha256":sha(log.as_bytes())}),
    )
}
fn artifacts(guest: Guest) -> Result<Value> {
    let mut files = serde_json::Map::new();
    let inputs: &[&str] = match guest {
        Guest::Legacy => &[IMAGE, KERNEL, DTB, "tools/boot-vm.sh"],
        Guest::Gerda => &[
            IMAGE,
            "out/lts/zImage",
            "out/lts/board/gerda-vm.dtb",
            "out/lts/lab.cpio.gz",
            "drivers/lts/board/vm.sh",
            "drivers/lts/wireless-init.sh",
            "tools/boot-vm.sh",
        ],
        Guest::Lts => &[
            IMAGE,
            "out/lts/zImage",
            "out/lts/vexpress-v2p-ca9.dtb",
            "out/lts/lab.cpio.gz",
            "drivers/lts/wireless-init.sh",
            "tools/boot-vm.sh",
        ],
    };
    for &path in inputs {
        let file = if let (Some(dir), Some(name)) = (
            std::env::var_os("AVH_LTS_DIR"),
            path.strip_prefix("out/lts/"),
        ) {
            Path::new(&dir).join(name)
        } else {
            Path::new(path).to_owned()
        };
        files.insert(path.into(), sha(&fs::read(file)?).into());
    }
    let meta: Value = serde_json::from_slice(&fs::read("analysis/lab-image.json")?)?;
    check(
        meta["sha256"] == files[IMAGE] && meta["flashable"] == false,
        "Stale laboratory image",
    )?;
    Ok(Value::Object(files))
}
fn packed_inputs() -> Result<Value> {
    let mut files = serde_json::Map::new();
    for path in [
        crate::package::FILE,
        KERNEL,
        DTB,
        "out/vm/bench-init.cpio.gz",
        "out/avh-bench-armv7",
    ] {
        files.insert(path.into(), sha(&fs::read(path)?).into());
    }
    Ok(Value::Object(files))
}
pub fn test_package(rebuild: bool) -> Result<()> {
    const SUMMARY: &str = "analysis/container-tests.json";
    if Path::new(SUMMARY).exists() {
        fs::remove_file(SUMMARY)?
    }
    if rebuild {
        crate::verify()?;
        stage::stage()?;
        crate::package::create()?;
        check(
            Command::new("bash")
                .arg("tools/make-bench.sh")
                .status()?
                .success(),
            "Unable to prepare ARM test tools",
        )?;
    }
    crate::package::check_saved()?;
    let before = packed_inputs()?;
    let started = Command::new("bash")
        .args(["tools/boot-vm.sh", "--startup"])
        .status()?;
    check(
        started.success(),
        "Startup test failed, see out/vm/startup.log",
    )?;
    check(before == packed_inputs()?, "Startup test inputs changed")?;
    let startup = startup_evidence(&fs::read_to_string("out/vm/startup.log")?)?;
    let status = Command::new("bash")
        .args(["tools/boot-vm.sh", "--container"])
        .status()?;
    check(
        status.success(),
        "Packaged runtime test failed, see out/vm/container.log",
    )?;
    check(before == packed_inputs()?, "Container test inputs changed")?;
    let log = fs::read_to_string("out/vm/container.log")?;
    let mut report = evidence(&log, Guest::Legacy)?;
    for (id, message) in [
        (
            "runtime",
            "mounted AVH runtime read-only with test programs in separate RAM",
        ),
        (
            "installer",
            "ARM bench install, verify, repeat and removal passed with packaged binaries",
        ),
    ] {
        let text = format!("AVH-LAB {message}");
        check(
            log.lines().filter(|s| *s == text).count() == 1,
            "Missing packaged runtime test",
        )?;
        report["milestones"][id] = message.into();
    }
    report["startup"] = startup;
    report["inputs_sha256"] = before;
    report["boot_log_sha256"] = sha(log.as_bytes()).into();
    report["stock_avh_sha256"] = crate::SHA.into();
    report["tested_component"]="SquashFS sliced from the experimental update. Separate VExpress kernel, initramfs and guest devices.".into();
    report["pioneer_updater_executed"] = false.into();
    report["physical_boot_verified"] = false.into();
    fs::write(SUMMARY, serde_json::to_string_pretty(&report)? + "\n")?;
    println!("Saved {SUMMARY}. VExpress only. No physical updater or phone was used.");
    Ok(())
}
pub fn boot() -> Result<()> {
    boot_guests(&[Guest::Legacy])
}
pub fn boot_guests(guests: &[Guest]) -> Result<()> {
    for guest in guests {
        if Path::new(guest.report()).exists() {
            fs::remove_file(guest.report())?
        }
    }
    stage::stage()?;
    let image = sha(&fs::read(IMAGE)?);
    let total: usize = guests
        .iter()
        .map(|g| if *g == Guest::Legacy { 1 } else { 2 })
        .sum();
    let mut step = 0;
    for &guest in guests {
        let inputs = artifacts(guest)?;
        check(inputs[IMAGE] == image, "Guest image changed between runs")?;
        step += 1;
        println!("AVH-STEP {step}/{total} {} boot", guest.release());
        if !guest.boot(false).status()?.success() {
            return Err(format!("Guest integration failed, see {}", guest.log()).into());
        }
        let media = if guest != Guest::Legacy {
            // Separate boot so the legacy virtual USB handoff and the local
            // Android Auto session can both start with a fresh network.
            let media_log = if guest == Guest::Gerda {
                "out/vm/projection-gerda.log"
            } else {
                "out/vm/projection-lts.log"
            };
            step += 1;
            println!(
                "AVH-STEP {step}/{total} {} wireless projection",
                guest.release()
            );
            if !guest.boot(true).status()?.success() {
                return Err(format!("Wireless projection failed, see {media_log}").into());
            }
            let text = fs::read_to_string(media_log)?;
            check(guest.matches_board(&text), "Wrong projection board")?;
            check(
                [
                    "AVH-PROJECTION-READINESS-PASS",
                    "AVH-MATERIAL-PROJECTION-INPUT-PASS",
                    "AVH-AA-USB-MATERIAL-PASS",
                    "AVH-USB-MATERIAL-RETURN-PASS",
                    "AVH-CP-MATERIAL-MEDIA-PASS",
                    "AVH-PCM-PEER carplay slots=2",
                    "AVH-WIRELESS-ANDROID-PASS",
                    "AVH-WIRELESS-CARPLAY-AUTH-PASS",
                    "AVH-CARPLAY-PIONEER-NO-CHIP-PASS",
                ]
                .into_iter()
                .all(|marker| text.lines().filter(|l| *l == marker).count() == 1)
                    && text
                        .lines()
                        .filter(|l| *l == "AVH-MATERIAL-FRAME-PASS")
                        .count()
                        == 3
                    && [
                        "AVH-AA-PHONE-HOME-PASS",
                        "AVH-PCM-PEER android-auto slots=2",
                    ]
                    .into_iter()
                    .all(|marker| text.lines().filter(|l| *l == marker).count() == 2)
                    && !text.contains("AVH-LAB FAIL"),
                "Incomplete wireless or USB media verification",
            )?;
            Some(sha(text.as_bytes()))
        } else {
            None
        };
        check(
            inputs == artifacts(guest)?,
            "VM inputs changed during the run",
        )?;
        let log = fs::read_to_string(guest.log())?;
        let mut report = evidence(&log, guest)?;
        if let Some(hash) = media {
            report["wireless_media_log_sha256"] = hash.into();
            report["projection_readiness_verified"] = true.into();
            report["android_auto_guest_media_verified"] = true.into();
            report["android_auto_guest_usb_material_verified"] = true.into();
            report["android_auto_guest_usb_disconnect_restored_home"] = true.into();
            report["carplay_missing_helper_refused"] = true.into();
            report["carplay_missing_pioneer_accessory_refused"] = true.into();
            report["carplay_hardware_authentication_verified"] = false.into();
        }
        report["kernel_release"] = guest.release().into();
        report["gerda_cpu1_nor_fixture"] = (guest == Guest::Gerda).into();
        report["inputs_sha256"] = inputs;
        report["stock_avh_sha256"] = crate::SHA.into();
        report["boot_log_sha256"] = sha(log.as_bytes()).into();
        fs::write(
            guest.report(),
            serde_json::to_string_pretty(&report)? + "\n",
        )?;
        println!(
            "Saved {}. Virtual transport checks passed. Real phone projection remains unverified.",
            guest.report()
        );
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn packaged_startup_requires_one_complete_ordered_session() {
        let events = STARTUP
            .iter()
            .map(|(_, event)| format!("AVH-BOOT {event}\n"))
            .collect::<String>();
        let log = format!(
            "AVH-LAB mounted AVH runtime read-only with test programs in separate RAM\n{events}"
        );
        assert_eq!(
            startup_evidence(&log).unwrap()["physical_display_verified"],
            false
        );
        for invalid in [
            events.clone(),
            log.replace("rcS", "manual"),
            log.replace("PASS", "FAIL timeout\nAVH-BOOT PASS"),
            log.replace("AVH-BOOT PASS", ""),
            format!("{log}{events}"),
        ] {
            assert!(startup_evidence(&invalid).is_err());
        }
    }
    #[test]
    fn partial_log_cannot_pass() {
        assert!(evidence("AVH-LAB PASS\n", Guest::Legacy).is_err());
        let mut log="AVH-LAB booted from read-only SquashFS on 3.14.19\nAVH-LAB local virtual bus 2 available to Pioneer\nAVH-LAB local DNS-SD complete=false\n".to_string();
        for (_, s) in MARKERS {
            log.push_str(&format!("AVH-LAB {s}\n"));
        }
        let r = evidence(&log, Guest::Legacy).unwrap();
        let lts = log.replace("3.14.19", Guest::Lts.release());
        assert!(evidence(&lts, Guest::Lts).is_err());
        let lts = format!("AVH-LTS-WIRELESS-READY\n{lts}");
        assert!(evidence(&lts, Guest::Lts).is_ok());
        assert!(evidence(&lts, Guest::Gerda).is_err());
        let gerda = format!("AVH-GERDA-WIRELESS-READY\n{lts}");
        assert!(evidence(&gerda, Guest::Gerda).is_ok());
        assert!(evidence(&gerda, Guest::Lts).is_err());
        assert!(evidence(&format!("AVH-GERDA-WIRELESS-READY\n{gerda}"), Guest::Gerda).is_err());
        assert!(evidence(&lts, Guest::Legacy).is_err());
        assert!(evidence(&log, Guest::Lts).is_err());
        assert!(evidence(&format!("AVH-LTS-WIRELESS-FAIL\n{lts}"), Guest::Lts).is_err());
        assert_eq!(r["complete_public_carplay_metadata"], false);
        assert_eq!(r["virtual_bus"], 2);
        for bad in [
            log.replace("Android setup", "skipped"),
            log.replace("packaged Android receiver", "skipped"),
            log.replace("Android port reused", "skipped"),
            log.replace("Pioneer helper owned", "skipped"),
            log.replace("wired CarPlay rejected", "skipped"),
            log.replace("receiver loaded wired", "skipped"),
            log.replace("bus 2", "bus 3"),
            log.replace("AVH-LAB PASS", "AVH-LAB FAIL short\nAVH-LAB PASS"),
        ] {
            assert!(evidence(&bad, Guest::Legacy).is_err());
        }
    }
}
