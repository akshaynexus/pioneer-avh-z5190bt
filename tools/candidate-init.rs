//! Separate VExpress initramfs. Only runs as PID 1 with the test command
//! line. The emulated storage is a read-only slice of the packaged .avh.
//! Fixture binaries live in tmpfs and never become part of that file.
use std::{
    env,
    ffi::{c_char, c_int, c_ulong, c_void, CString},
    fs, io,
    os::unix::{fs::PermissionsExt, process::CommandExt},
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
fn mounted(source: &str, point: &str, kind: &str, flags: c_ulong) -> Result<()> {
    let (a, b, c) = (
        CString::new(source)?,
        CString::new(point)?,
        CString::new(kind)?,
    );
    // SAFETY: valid C strings and no filesystem-specific mount arguments.
    if unsafe { mount(a.as_ptr(), b.as_ptr(), c.as_ptr(), flags, std::ptr::null()) } < 0 {
        return Err(format!("Mount {point} failed: {}", io::Error::last_os_error()).into());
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
    if !has("avh_container_test=1")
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
    for _ in 0..150 {
        if Path::new("/dev/mmcblk0").exists() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    mounted("/dev/mmcblk0", "/root", "squashfs", 1)?;
    mounted("devtmpfs", "/root/dev", "devtmpfs", 0)?;
    mounted("tmpfs", "/root/mnt", "tmpfs", 0)?;
    for (file, content) in [
        ("wireless", &include_bytes!("../out/wireless-armv7")[..]),
        ("usb-check", include_bytes!("../out/usb-check-armv7")),
        ("video-check", include_bytes!("../out/video-check-armv7")),
        ("spp-check", include_bytes!("../out/spp-check-armv7")),
        ("radio-check", include_bytes!("../out/radio-check-armv7")),
        ("radios", include_bytes!("../out/radios-armv7")),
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
        // driver written for a different SoC. VFB and virtio are built in.
        mounted("tmpfs", "/lib/modules", "tmpfs", 1)?;
        // The observer can operate input devices once init is up. It is not
        // allowed to start the panel. Only rcS discovers the packaged service.
        let _observer = Command::new("/mnt/wireless")
            .arg("startup-client")
            .spawn()?;
        return Err(Command::new("/init")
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
