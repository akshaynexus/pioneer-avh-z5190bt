//! Separate VExpress initramfs. Only runs as PID 1 with the test command
//! line. The emulated storage is a read-only runtime or packaged AVH slice.
//! Fixture binaries live in tmpfs and never become part of that file.
use std::{
    env,
    ffi::{c_char, c_int, c_ulong, c_void, CString},
    fs, io,
    os::{
        fd::AsRawFd,
        unix::{fs::PermissionsExt, process::CommandExt},
    },
    path::Path,
    process::Command,
    thread,
    time::Duration,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
extern "C" {
    fn mount(
        src: *const c_char,
        target: *const c_char,
        kind: *const c_char,
        flags: c_ulong,
        data: *const c_void,
    ) -> c_int;
    fn chroot(path: *const c_char) -> c_int;
    fn open(path: *const c_char, flags: c_int, ...) -> c_int;
    fn dup2(old: c_int, new: c_int) -> c_int;
}
// devtmpfs can publish the disk node before the block driver accepts opens.
// Keep retries exclusive to the VM root and propagate all filesystem errors.
fn wait_disk(
    mut attempt: impl FnMut() -> io::Result<()>,
    mut wait: impl FnMut(),
) -> io::Result<()> {
    for _ in 0..150 {
        match attempt() {
            Err(e) if matches!(e.raw_os_error(), Some(2 | 6)) => wait(), // ENOENT or ENXIO
            other => return other,
        }
    }
    attempt()
}

fn mounted(source: &str, point: &str, kind: &str, flags: c_ulong) -> Result<()> {
    let (a, b, c) = (
        CString::new(source)?,
        CString::new(point)?,
        CString::new(kind)?,
    );
    let attempt = || {
        // SAFETY: valid C strings and no filesystem-specific mount arguments.
        if unsafe { mount(a.as_ptr(), b.as_ptr(), c.as_ptr(), flags, std::ptr::null()) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    };
    let result = if matches!(source, "/dev/mmcblk0" | "/dev/vda") && point == "/root" {
        wait_disk(attempt, || thread::sleep(Duration::from_millis(50)))
    } else {
        attempt()
    };
    result.map_err(|e| format!("Mount {point} failed: {e}").into())
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Storage {
    Mmc,
    Virtio,
    Gerda,
}

fn panel_storage(cmdline: &str) -> Result<Storage> {
    let has = |arg: &str| cmdline.split_ascii_whitespace().any(|s| s == arg);
    let mut roots = cmdline
        .split_ascii_whitespace()
        .filter_map(|s| s.strip_prefix("root="));
    let storage = match roots.next() {
        Some("/dev/mtdblock1") if has("avh_gerda_panel=1") => Storage::Gerda,
        Some("/dev/mmcblk0") if !has("avh_gerda_panel=1") => Storage::Mmc,
        Some("/dev/vda") if !has("avh_gerda_panel=1") && has("avh_lts_init=1") => Storage::Virtio,
        _ => return Err("Unexpected panel root".into()),
    };
    if roots.next().is_some() {
        return Err("Ambiguous panel root".into());
    }
    Ok(storage)
}

fn load_display_drivers(storage: Storage) -> Result<()> {
    // Linux ARM EABI __NR_finit_module. This binary runs only on ARMv7.
    const FINIT_MODULE: std::ffi::c_long = 379;
    extern "C" {
        fn syscall(number: std::ffi::c_long, ...) -> std::ffi::c_long;
    }
    for (module, args) in [
        ("mmc_core", &[][..]),
        ("mmc_block", &[]),
        ("armmmci", &[]),
        (
            "vfb",
            &[
                "vfb_enable=1",
                "mode_option=840x480-16",
                "videomemorysize=2097152",
            ],
        ),
        ("virtio_ring", &[]),
        ("virtio", &[]),
        ("virtio_mmio", &[]),
        ("virtio_console", &[]),
        ("virtio-rng", &[]),
        ("virtio_blk", &[]),
    ] {
        if (storage != Storage::Mmc && matches!(module, "mmc_core" | "mmc_block" | "armmmci"))
            || (storage != Storage::Virtio && module == "virtio_blk")
        {
            continue;
        }
        let file = fs::File::open(format!("/lib/{module}.ko"))?;
        let params = CString::new(args.join(" "))?;
        // SAFETY: PID 1 has verified the VExpress guest. Both the read-only
        // descriptor and NUL-terminated parameter string outlive this call.
        if unsafe { syscall(FINIT_MODULE, file.as_raw_fd(), params.as_ptr(), 0i32) } < 0 {
            return Err(format!("Cannot load {module}: {}", io::Error::last_os_error()).into());
        }
    }
    Ok(())
}
// Check identity independently of the command line. The head unit's CPU1
// appears as Linux logical CPU0. Its NOR window must be the only root.
fn check_gerda() -> Result<()> {
    let iomem = fs::read_to_string("/proc/iomem")?;
    let memory = iomem.lines().filter(|l| l.ends_with(" : System RAM"));
    if fs::read("/proc/device-tree/compatible")?
        .split(|b| *b == 0)
        .next()
        != Some(b"panasonic,gerdac-hwe".as_slice())
        || !fs::read_to_string("/proc/cpuinfo")?.lines().any(|s| {
            s.split_once(':').is_some_and(|(k, v)| {
                k.trim() == "Hardware" && v.trim() == "Panasonic GERDA-C (Device Tree)"
            })
        })
        || !memory.eq(["60000000-69bfffff : System RAM"])
        || fs::canonicalize("/sys/devices/system/cpu/cpu0/of_node")?
            != fs::canonicalize("/proc/device-tree/cpus/cpu@1")?
        || Path::new("/proc/device-tree/cpus/cpu@0").exists()
    {
        return Err("Unexpected Gerda CPU or memory map".into());
    }
    Ok(())
}
fn start() -> Result<()> {
    if std::process::id() != 1 {
        return Err("Only the guest may execute this init".into());
    }
    mounted("proc", "/proc", "proc", 0)?;
    let cmdline = fs::read_to_string("/proc/cmdline")?;
    let has = |item: &str| cmdline.split_ascii_whitespace().any(|s| s == item);
    // On 6.18 /proc/device-tree links into /sys/firmware/devicetree.
    // Mount it in the guest initramfs before checking the board identity.
    if has("avh_lts_panel=1") {
        mounted("sysfs", "/sys", "sysfs", 0)?;
    }
    if !has("avh_container_test=1")
        || (cfg!(avh_panel_only) && !has("avh_panel_boot=1"))
        || !fs::read("/proc/device-tree/compatible")?
            .split(|b| *b == 0)
            .any(|s| s == b"arm,vexpress,v2p-ca9")
    {
        return Err("Not the test machine".into());
    }
    mounted("devtmpfs", "/dev", "devtmpfs", 0)?;
    // SAFETY: bind only the guest serial console to the three standard fds.
    unsafe {
        let fd = open(c"/dev/console".as_ptr(), 2);
        if fd < 0 {
            return Err(io::Error::last_os_error().into());
        }
        for target in 0..=2 {
            if dup2(fd, target) < 0 {
                return Err(io::Error::last_os_error().into());
            }
        }
    }
    let lts_init = has("avh_lts_init=1");
    if lts_init
        && (!cfg!(avh_panel_only)
            || !has("avh_lts_panel=1")
            || !has("avh_panel_lab=1")
            || !has("avh_live=1")
            || has("avh_stock_boot=1"))
    {
        return Err("The Linux 6 init is only for the isolated live panel".into());
    }
    let storage = panel_storage(&cmdline)?;
    let gerda = storage == Storage::Gerda;
    if gerda {
        if !has("avh_lts_panel=1") || !has("avh_panel_lab=1") || !has("root=/dev/mtdblock1") {
            return Err("Unexpected Gerda panel mode".into());
        }
        check_gerda()?;
    }
    let release = fs::read_to_string("/proc/sys/kernel/osrelease")?;
    if has("avh_lts_panel=1") {
        if release.trim() != "6.18.71-avh-lab" || !has("avh_panel_boot=1") || !has("init=init") {
            return Err("Unexpected kernel or mode for the LTS display".into());
        }
        load_display_drivers(storage)?;
    } else if release.trim() != "3.14.19" {
        return Err("Unexpected kernel for the legacy display".into());
    }
    println!("AVH-PANEL kernel {}", release.trim());
    if has("avh_panel_lab=1") {
        let cpus = fs::read_to_string("/proc/cpuinfo")?
            .lines()
            .filter(|s| {
                s.split_once(':')
                    .is_some_and(|(k, _)| k.trim() == "processor")
            })
            .count();
        let expected = if gerda { 1 } else { 2 };
        if cpus != expected {
            return Err(format!("Expected {expected} virtual CPUs, found {cpus}").into());
        }
        println!("AVH-PANEL cpus {cpus}");
    }
    if gerda {
        mounted("/dev/mtdblock1", "/root", "squashfs", 1)?;
        if !fs::read_to_string("/proc/mounts")?
            .lines()
            .any(|line| line.starts_with("/dev/mtdblock1 /root squashfs ro,"))
        {
            return Err("Missing read-only Gerda root".into());
        }
        println!("AVH-GERDA-PANEL-ROOT-PASS");
    } else if storage == Storage::Virtio {
        mounted("/dev/vda", "/root", "squashfs", 1)?;
        if fs::read_to_string("/sys/block/vda/ro")?.trim() != "1"
            || !fs::read_to_string("/proc/mounts")?
                .lines()
                .any(|line| line.starts_with("/dev/vda /root squashfs ro,"))
        {
            return Err("Expected read-only virtio storage".into());
        }
        println!("AVH-VIRTIO-PANEL-ROOT-PASS");
    } else {
        mounted("/dev/mmcblk0", "/root", "squashfs", 1)?;
    }
    mounted("devtmpfs", "/root/dev", "devtmpfs", 0)?;
    mounted("tmpfs", "/root/mnt", "tmpfs", 0)?;
    for (file, content) in [
        ("wireless", &include_bytes!("../out/wireless-armv7")[..]),
        #[cfg(not(avh_panel_only))]
        ("usb-check", include_bytes!("../out/usb-check-armv7")),
        ("video-check", include_bytes!("../out/video-check-armv7")),
        #[cfg(not(avh_panel_only))]
        ("spp-check", include_bytes!("../out/spp-check-armv7")),
        #[cfg(not(avh_panel_only))]
        ("radio-check", include_bytes!("../out/radio-check-armv7")),
        #[cfg(not(avh_panel_only))]
        ("radios", include_bytes!("../out/radios-armv7")),
        #[cfg(not(avh_panel_only))]
        ("avh-bench", include_bytes!("../out/avh-bench-armv7")),
    ] {
        let runtime = Path::new("/root/opt/avh-lab").join(file);
        if runtime.exists() {
            return Err("Test program found in the firmware candidate".into());
        }
        let target = Path::new("/root/mnt").join(file);
        fs::write(&target, content)?;
        fs::set_permissions(target, fs::Permissions::from_mode(0o700))?;
    }
    env::set_current_dir("/root")?;
    // SAFETY: chroot is restricted to the virtual machine's init process.
    if unsafe { chroot(c".".as_ptr()) } < 0 {
        return Err(io::Error::last_os_error().into());
    }
    env::set_current_dir("/")?;
    println!("AVH-LAB mounted AVH runtime read-only with test programs in separate RAM");
    if has("avh_panel_boot=1") && has("init=init") {
        // Keep the actual Panasonic /init intact. Hide the physical modules
        // behind a temporary empty mount so a VExpress kernel never loads a
        // driver written for a different SoC. VFB and virtio are ready.
        mounted("tmpfs", "/lib/modules", "tmpfs", 1)?;
        // Display, input, storage and entropy have already been probed
        // from this kernel's initramfs. The 3.14 /init wrapper otherwise
        // scans an empty module tree once per obsolete module and replaces
        // the kernel random device. Keep that path for the stock boot test.
        let init = if lts_init {
            mounted("proc", "/proc", "proc", 0)?;
            "/sbin/init"
        } else {
            "/init"
        };
        // The observer can operate input devices once init is up. It is not
        // allowed to start the panel. Only rcS discovers the packaged service.
        let _observer = Command::new("/mnt/wireless")
            .arg("startup-client")
            .spawn()?;
        return Err(Command::new(init)
            .env("PATH", "/sbin:/bin:/usr/sbin:/usr/bin")
            .exec()
            .into());
    }
    Err(Command::new("/mnt/wireless")
        .arg("virtual-test")
        .env("AVH_VM_FIXTURES", "/mnt")
        .exec()
        .into())
}
fn main() {
    if let Err(e) = start() {
        eprintln!("AVH-LAB FAIL guest init {e}");
        std::process::exit(1);
    }
}

#[test]
fn live_disk_cannot_replace_nor_or_stock_boot() {
    for (args, storage) in [
        ("root=/dev/mmcblk0", Storage::Mmc),
        ("root=/dev/mmcblk0 avh_lts_init=1", Storage::Mmc),
        ("root=/dev/vda avh_lts_init=1", Storage::Virtio),
        ("root=/dev/mtdblock1 avh_gerda_panel=1", Storage::Gerda),
    ] {
        assert_eq!(panel_storage(args).unwrap(), storage);
    }
    for args in [
        "",
        "root=/dev/vda",
        "root=/dev/mtdblock1",
        "root=/dev/mmcblk0 avh_gerda_panel=1",
        "root=/dev/vda avh_lts_init=1 avh_gerda_panel=1",
        "root=/dev/vda avh_lts_init=1 root=/dev/mmcblk0",
        "root=/dev/vdaa avh_lts_init=1",
    ] {
        assert!(panel_storage(args).is_err(), "{args}");
    }
}

#[test]
fn disk_wait_is_bounded_and_only_retries_transient_device_errors() {
    let mut errors = [2, 6].into_iter();
    let mut waits = 0;
    wait_disk(
        || {
            errors
                .next()
                .map_or(Ok(()), |n| Err(io::Error::from_raw_os_error(n)))
        },
        || waits += 1,
    )
    .unwrap();
    assert_eq!(waits, 2);
    for (code, count) in [(2, 150), (6, 150), (5, 0), (13, 0), (19, 0), (22, 0)] {
        let mut waits = 0;
        let result = wait_disk(|| Err(io::Error::from_raw_os_error(code)), || waits += 1);
        assert_eq!(result.unwrap_err().raw_os_error(), Some(code));
        assert_eq!(waits, count);
    }
}
