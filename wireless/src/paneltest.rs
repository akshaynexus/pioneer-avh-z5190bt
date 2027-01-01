//! QEMU-only virtual display and synthetic touchscreen. The parent already
//! verified the guest machine and init path. No host devices are mapped in.
use crate::{require_guest, wait_for, Result, Service};
use avh_state::Settings;
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    os::{fd::AsRawFd, unix::fs::FileExt},
    path::Path,
    process::{Command, Stdio},
};
fn guard() -> Result<()> {
    require_guest()?;
    if std::process::id() != 1
        || fs::read_to_string("/sys/class/graphics/fb0/name")?.trim() != "Virtual FB"
    {
        return Err("Requires a VExpress virtual test framebuffer in guest init".into());
    }
    Ok(())
}
pub fn configure() -> Result<()> {
    guard()?;
    configure_virtual()
}
pub(super) fn configure_virtual() -> Result<()> {
    let fb = File::options().read(true).write(true).open("/dev/fb0")?;
    let mut v = [0u32; 64];
    // SAFETY: 256 bytes suffice for Linux fb_var_screeninfo. The guest has no
    // physical display. Only the virtual driver's packed memory geometry changes.
    if unsafe { libc::ioctl(fb.as_raw_fd(), 0x4600, v.as_mut_ptr()) } < 0 {
        return Err(io::Error::last_os_error().into());
    }
    v[..8].copy_from_slice(&[840, 480, 840, 480, 0, 0, 16, 0]);
    v[18] = 0;
    v[21] = 128;
    if unsafe { libc::ioctl(fb.as_raw_fd(), 0x4601, v.as_mut_ptr()) } < 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(())
}
fn control(f: &File, request: u32, arg: i32) -> io::Result<()> {
    // SAFETY: only the uinput creation and event selection commands below,
    // using small integer arguments and an open guest virtual device.
    if unsafe { libc::ioctl(f.as_raw_fd(), request as _, arg) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
pub(super) fn tap(device: &mut File, x: i32, y: i32) -> io::Result<()> {
    emit(
        device,
        &[
            (3u16, 0u16, x),
            (3, 1, y),
            (1, 330, 1),
            (0, 0, 0),
            (1, 330, 0),
            (0, 0, 0),
        ],
    )
}
pub(super) fn next_track(device: &mut File) -> io::Result<()> {
    emit(device, &[(1, 163, 1), (0, 0, 0), (1, 163, 0), (0, 0, 0)])
}
pub(super) fn emit(device: &mut File, events: &[(u16, u16, i32)]) -> io::Result<()> {
    let mut bytes = vec![];
    for &(ty, code, val) in events {
        bytes.extend([0; std::mem::size_of::<libc::input_event>() - 8]);
        bytes.extend(ty.to_ne_bytes());
        bytes.extend(code.to_ne_bytes());
        bytes.extend(val.to_ne_bytes());
    }
    device.write_all(&bytes)
}
const TOUCH_NAME: &[u8] = b"AVH virtual panel";
pub(super) fn make_touch() -> Result<File> {
    let mut d = File::options().write(true).open("/dev/uinput")?;
    for (command, code) in [
        (100, 1),
        (100, 3),
        (101, 330),
        (101, 163),
        (103, 0),
        (103, 1),
    ] {
        control(&d, 0x40045500 + command, code)?
    }
    let name = TOUCH_NAME;
    // Linux 3.14 uses the original 1116-byte uinput_user_dev ABI.
    let mut desc = [0u8; 1116];
    desc[..name.len()].copy_from_slice(name);
    desc[80..82].copy_from_slice(&6u16.to_ne_bytes());
    desc[92..96].copy_from_slice(&839i32.to_ne_bytes());
    desc[96..100].copy_from_slice(&479i32.to_ne_bytes());
    d.write_all(&desc)?;
    control(&d, 0x5501, 0)?;
    Ok(d)
}
pub fn touch() -> Result<()> {
    guard()?;
    let mut d = make_touch()?;
    let name = TOUCH_NAME;
    let mut event = None;
    wait_for(
        || {
            for i in 0..24 {
                let path = format!("/sys/class/input/event{i}/device/name");
                if fs::read_to_string(path).is_ok_and(|v| v.trim().as_bytes() == name) {
                    let node = format!("/dev/input/event{i}");
                    if Path::new(&node).exists() {
                        event = Some(node);
                        return true;
                    }
                }
            }
            false
        },
        "virtual input registration",
    )?;
    const SETTINGS: &str = "/tmp/panel/evdev.json";
    let event = event.ok_or("No virtual input device")?;
    let mut panel = Service(
        Command::new("./avh-panel")
            .args(["framebuffer", "/dev/fb0", &event, SETTINGS])
            .spawn()?,
    );
    wait_for(|| Path::new(SETTINGS).is_file(), "panel preferences")?;
    let mut audio = Service(
        Command::new("./avh-audio")
            .args(["stream", SETTINGS, "48000", "4.1"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?,
    );
    let mut input = audio.0.stdin.take().ok_or("Missing PCM input")?;
    let mut output = audio.0.stdout.take().ok_or("Missing PCM output")?;
    let mut process = || -> Result<[i16; 5]> {
        // A periodic low-frequency signal on both stereo channels.
        let mut buf = [0u8; 256 * 10];
        for amplitude in [8192i16, -8192] {
            input.write_all(&amplitude.to_le_bytes().repeat(512))?;
            output.read_exact(&mut buf)?;
        }
        Ok(std::array::from_fn(|i| {
            buf.as_chunks::<10>()
                .0
                .iter()
                .map(|b| i16::from_le_bytes([b[2 * i], b[2 * i + 1]]).saturating_abs())
                .max()
                .unwrap()
        }))
    };
    let before = process()?;
    if before[2] != 0 || [0, 1, 3, 4].iter().any(|&i| before[i] < 100) {
        return Err("Unexpected initial channel output".into());
    }
    tap(&mut d, 44, 144)?; // EQ
    tap(&mut d, 497, 264)?; // Bass slider +2 dB
    tap(&mut d, 44, 237)?; // Subwoofer
    tap(&mut d, 297, 42)?; // enable
    tap(&mut d, 676, 200)?; // gain +1 dB
    tap(&mut d, 44, 330)?; // Display
    tap(&mut d, 741, 42)?; // night
    wait_for(
        || Settings::load(SETTINGS).is_ok_and(|s| s.mixer.night()),
        "virtual display taps",
    )?;
    let c = Settings::load(SETTINGS)?.mixer;
    if c.curve() != [2, 2, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0] || c.trim() != 1 || !c.sub() {
        return Err("Touch adjustments diverged".into());
    }
    let fb = File::open("/dev/fb0")?;
    // The kernel text cursor can overwrite x=0 y=0. Check three distinct
    // regions, including the final scan lines, away from the cursor.
    let samples = [
        (420, 90, 0x111318u32),
        (12, 206, 0x1d2129),
        (400, 475, 0x111318),
    ];
    let expected = samples.map(|(_, _, c)| {
        let scale = |v: u32, max: u32| (((v & 255) * max + 127) / 255) as u16;
        scale(c >> 16, 31) | (scale(c >> 8, 63) << 5) | (scale(c, 31) << 11)
    });
    let mut actual = [0; 3];
    wait_for(
        || {
            for (i, (x, y, _)) in samples.iter().enumerate() {
                let mut pixel = [0u8; 2];
                if fb.read_exact_at(&mut pixel, 2 * (y * 840 + x)).is_err() {
                    return false;
                }
                actual[i] = u16::from_le_bytes(pixel);
            }
            actual == expected
        },
        "BGR565 display output",
    )
    .map_err(|e| format!("{e}. Got {actual:x?}, expected {expected:x?}"))?;
    let mut amplitude = 0;
    for _ in 0..26 {
        amplitude = process()?[2];
        if amplitude > 250 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    if amplitude <= 250 {
        return Err("PCM worker did not follow live controls".into());
    }
    println!("AVH-LAB live PCM 4.1 sub channel changed from silent to active after panel taps");
    tap(&mut d, 44, 423)?; // Settings
    tap(&mut d, 244, 123)?; // Sound
    tap(&mut d, 538, 110)?; // Fader & balance
    tap(&mut d, 334, 112)?; // Left
    tap(&mut d, 672, 180)?; // Rear
    tap(&mut d, 786, 39)?; // Pin for next time
    wait_for(
        || {
            Settings::load(SETTINGS).is_ok_and(|s| {
                s.value("balance") == -15 && s.value("fader") == 15 && s.favorites == ["stage"]
            })
        },
        "fader, balance and favorite via evdev",
    )?;
    let rear_with_sub =
        |[fl, fr, lfe, rl, rr]: [i16; 5]| fl == 0 && fr == 0 && lfe > 250 && rl > 100 && rr == 0;
    let mut peaks = [0; 5];
    for _ in 0..48 {
        peaks = process()?;
        if rear_with_sub(peaks) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(12));
    }
    if !rear_with_sub(peaks) {
        return Err(format!("Expected rear left and sub only. Got {peaks:?}").into());
    }
    println!("AVH-LAB pinned fader and balance changed live PCM to rear left and sub only");
    drop(input);
    if !audio.0.wait()?.success() {
        return Err("Live audio process failed".into());
    }
    panel.0.kill()?;
    panel.0.wait()?;
    println!("AVH-LAB Linux evdev taps fed native EQ, sub and night parameters into framebuffer and saved settings");
    Ok(())
}
