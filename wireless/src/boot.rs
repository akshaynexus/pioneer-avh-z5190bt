//! Observer in the VExpress initramfs. The normal firmware init and rcS
//! must discover and start Material without any help from this program.
use crate::{paneltest, run, wait_for, Result};
use avh_state::{
    boot::{monotonic_ns, Command as Request, INIT, SETTINGS, SOCKET},
    surface::{self, Event, FRAME},
    Settings,
};
use std::{
    fs::{self, File},
    os::unix::fs::FileExt,
    path::Path,
    thread,
    time::Duration,
};

fn test_machine() -> Result<()> {
    let cmd = fs::read_to_string("/proc/cmdline")?;
    let required = [
        "avh_container_test=1",
        "avh_panel_boot=1",
        "init=init",
        "rdinit=/init",
    ];
    // SAFETY: getppid has no arguments or memory effects.
    if unsafe { libc::getppid() } != 1
        || std::process::id() == 1
        || std::env::current_exe()? != Path::new("/mnt/wireless")
        || !required
            .iter()
            .all(|k| cmd.split_ascii_whitespace().any(|s| s == *k))
        || !fs::read("/proc/device-tree/compatible")?
            .split(|b| *b == 0)
            .any(|s| s == b"arm,vexpress,v2p-ca9")
        || !fs::read_to_string("/proc/mounts")?
            .lines()
            .any(|s| s.contains(" / squashfs ro,"))
    {
        return Err("Expected a separate test observer on the isolated VExpress guest".into());
    }
    Ok(())
}
fn surface(event: Event, buf: &mut [u8]) -> Result<bool> {
    Ok(surface::receive(Request::Surface(event).send()?, buf)?)
}
fn status(pattern: &str) -> Result<String> {
    let mut msg = String::new();
    wait_for(
        || {
            if let Ok(s) = Request::Status.request() {
                msg = s;
            }
            msg.contains(pattern)
        },
        pattern,
    )
    .map_err(|e| format!("{e}. Last status {msg:?}"))?;
    Ok(msg)
}
fn framebuffer() -> Result<Vec<u8>> {
    let mut data = vec![0; FRAME / 2];
    File::open("/dev/fb0")?.read_exact_at(&mut data, 0)?;
    Ok(data)
}
fn pack(r: u8, g: u8, b: u8) -> [u8; 2] {
    let scale = |v: u8, m: u16| (v as u16 * m + 127) / 255;
    (scale(r, 31) | (scale(g, 63) << 5) | (scale(b, 31) << 11)).to_le_bytes()
}
fn gst_command() -> Result<std::process::Command> {
    // This observer needs only the video factories, never the receiver's
    // other hardware plug-ins. Scope the registry to its private tmpfs.
    let plugins = Path::new("/mnt/material-plugins");
    fs::create_dir(plugins)?;
    for factory in [
        "app",
        "coreelements",
        "coreindexers",
        "omx",
        "videoparsersbad",
    ] {
        let name = format!("libgst{factory}.so");
        std::os::unix::fs::symlink(
            Path::new("/usr/lib/gstreamer-0.10").join(&name),
            plugins.join(name),
        )?;
    }
    let mut cmd = std::process::Command::new("/mnt/video-check");
    cmd.env("HOME", "/tmp")
        .env("GST_REGISTRY", "/tmp/avh-gst.bin")
        .env("GST_REGISTRY_FORK", "no")
        .env("GST_PLUGIN_SYSTEM_PATH", plugins)
        .env("OMX_BELLAGIO_REGISTRY", "/.omxregister")
        .env("BELLAGIO_SEARCH_PATH", "/usr/lib:/usr/lib/gstreamer-0.10");
    Ok(cmd)
}
fn video(frame: &mut [u8]) -> Result<()> {
    use avh_state::uyvy::{self, SIZE};
    eprintln!("AVH-DISPLAY validating rendered scenes");
    // Capture two scenes independently through the RGBA compositor interface.
    let mut reference = vec![0; 3 * SIZE];
    for (y, start) in [(144, 2 * SIZE), (423, 0)] {
        if !surface(Event::Down(44, y), frame)? {
            return Err("Missing button press frame".into());
        }
        if y == 144 {
            uyvy::convert(frame, &mut reference[SIZE..2 * SIZE])?;
        }
        if !surface(Event::Up(44, y), frame)? {
            return Err("Missing new scene".into());
        }
        uyvy::convert(frame, &mut reference[start..start + SIZE])?;
    }
    if reference[..SIZE] == reference[SIZE..2 * SIZE]
        || reference[2 * SIZE..] == reference[SIZE..2 * SIZE]
        || reference[..SIZE] == reference[2 * SIZE..]
        || surface(Event::Close, frame)?
    {
        return Err("Invalid video reference".into());
    }
    const REF: &str = "/tmp/avh-video-test.ref";
    fs::write(REF, &reference)?;
    let mut worker = crate::Service(gst_command()?.stdin(File::open(REF)?).spawn()?);
    eprintln!(
        "AVH-DISPLAY started original GStreamer worker {}",
        worker.0.id()
    );
    for _ in 0..300 {
        if let Some(exit) = worker.0.try_wait()? {
            fs::remove_file(REF)?;
            if !exit.success() {
                return Err(format!("8.11 video test {exit}").into());
            }
            status("display=released page=Eq ")?;
            return Ok(());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err("8.11 video timeout".into())
}
fn linux_init() -> Result<()> {
    wait_for(
        || fs::read_link("/proc/1/exe").is_ok_and(|p| p == Path::new("/bin/busybox")),
        "BusyBox PID 1",
    )?;
    wait_for(
        || {
            fs::read_to_string("/sys/class/graphics/fb0/name")
                .is_ok_and(|s| s.trim() == "Virtual FB")
        },
        "virtual framebuffer discovery",
    )?;
    if !fs::read_to_string("/proc/mounts")?
        .lines()
        .any(|s| s.contains(" /lib/modules tmpfs ro,"))
    {
        return Err("Missing isolation from physical modules".into());
    }
    // The stock logging script prints its prefix without a newline.
    let cmd = fs::read_to_string("/proc/cmdline")?;
    let has = |item: &str| cmd.split_ascii_whitespace().any(|s| s == item);
    if has("avh_lts_init=1") {
        use std::os::unix::fs::{FileTypeExt, MetadataExt};
        if !has("avh_lts_panel=1")
            || !has("avh_live=1")
            || fs::read_to_string("/proc/sys/kernel/osrelease")?.trim() != "6.18.71-avh-lab"
        {
            return Err("Unexpected kernel for live Linux 6 init".into());
        }
        for (name, minor) in [("/dev/random", 8), ("/dev/urandom", 9)] {
            let node = fs::symlink_metadata(name)?;
            if !node.file_type().is_char_device() || node.rdev() != libc::makedev(1, minor) as u64 {
                return Err(format!("Missing Linux device {name}").into());
            }
        }
        println!("\nAVH-BOOT Linux 6 init handed off to BusyBox with kernel random devices");
    } else {
        if fs::read_link("/dev/random")? != Path::new("/dev/urandom") {
            return Err("Missing Panasonic init side effect".into());
        }
        println!("\nAVH-BOOT original Panasonic init handed off to BusyBox on read-only AVH root");
    }
    Ok(())
}

// This observer lives in the external initramfs. The restored image contains
// no project code, so a response from the Material service is a failure.
fn factory() -> Result<()> {
    linux_init()?;
    for path in [INIT, "/opt/avh-lab", SOCKET] {
        if Path::new(path).try_exists()? {
            return Err(format!("Material residue on the restored filesystem at {path}").into());
        }
    }
    for path in [
        "/etc/init.d/rcS",
        "/etc/init.d/S70autostart",
        "/usr/bin/CDP-IC",
    ] {
        if !Path::new(path).is_file() {
            return Err(format!("Missing factory component {path}").into());
        }
    }
    // Catch the real rcS shell between init's sysinit action and S70. The
    // virtual CPU has no vehicle display, so do not infer UI or audio output.
    let mut init_pid = None;
    wait_for(
        || {
            let Ok(entries) = fs::read_dir("/proc") else {
                return false;
            };
            for item in entries.flatten() {
                let Ok(pid) = item.file_name().to_string_lossy().parse::<u32>() else {
                    continue;
                };
                if fs::read(item.path().join("cmdline"))
                    .is_ok_and(|cmd| cmd.split(|v| *v == 0).any(|arg| arg == b"/etc/init.d/rcS"))
                {
                    init_pid = Some(pid);
                    return true;
                }
            }
            false
        },
        "factory rcS start",
    )?;
    let path = format!("/proc/{}", init_pid.ok_or("No factory rcS")?);
    wait_for(|| !Path::new(&path).exists(), "factory rcS completion")?;
    if Path::new(SOCKET).try_exists()? || fs::read_link("/proc/1/exe")? != Path::new("/bin/busybox")
    {
        return Err("Unexpected service after factory init".into());
    }
    println!("\nAVH-STOCK original rcS completed without the Material service");
    Ok(())
}

fn installed() -> Result<u32> {
    let first = status("display=awaiting-owner page=Home paints=0")?;
    let pid = first
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.strip_prefix("pid="))
        .ok_or("No service process")?
        .parse::<u32>()?;
    if pid <= 1
        || fs::read_link(format!("/proc/{pid}/exe"))? != Path::new("/opt/avh-lab/avh-panel")
        || fs::read(format!("/proc/{pid}/cmdline"))? != b"/opt/avh-lab/avh-panel\0service\0run\0"
    {
        return Err("Unexpected panel executable".into());
    }
    println!("AVH-BOOT rcS launched the installed Material service on Home");
    Ok(pid)
}
fn interactive() -> Result<()> {
    use avh_state::transfer;
    use std::{
        io::{Read, Write},
        os::{fd::OwnedFd, unix::net::UnixStream},
    };
    linux_init()?;
    // Scan the five video factories in parallel with stock rcS. The worker
    // waits for an event. It cannot open a panel session or draw before the
    // installed service and the host have acknowledged the selected profile.
    wait_for(
        || {
            fs::read_to_string("/proc/mounts")
                .is_ok_and(|mounts| mounts.lines().any(|s| s.contains(" /tmp tmpfs rw,")))
        },
        "factory temporary filesystem",
    )?;
    if fs::read_to_string("/proc/cmdline")?
        .split_ascii_whitespace()
        .any(|s| s == "avh_panel_retain=1")
    {
        crate::save("/tmp/avh-video-retain", "")?;
    }
    crate::save("/tmp/avh-video-interactive", "")?;
    let (mut media, child) = UnixStream::pair()?;
    let mut worker = crate::Service(gst_command()?.stdin(OwnedFd::from(child)).spawn()?);
    let pid = installed()?;
    // Linux 3.14 numbers even the empty MMIO slots on VExpress. Match the
    // advertised port name instead of assuming a particular bus index.
    let mut port = None;
    wait_for(
        || {
            for index in 0..8 {
                let path = format!("/dev/vport{index}p1");
                if Path::new(&path).exists()
                    && fs::read_to_string(format!("/sys/class/virtio-ports/vport{index}p1/name"))
                        .is_ok_and(|s| s.trim_end_matches(['\n', '\0']) == "avh.material")
                {
                    port = Some(path);
                    return true;
                }
            }
            false
        },
        "dedicated interactive virtio port",
    )
    .map_err(|e| {
        let nodes = fs::read_dir("/dev")
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|p| p.file_name().into_string().ok())
            .filter(|s| s.starts_with("vport"))
            .collect::<Vec<_>>();
        format!("{e} (ports {nodes:?})")
    })?;
    let mut device = File::options()
        .read(true)
        .write(true)
        .open(port.ok_or("Missing display port")?)?;
    device.write_all(transfer::HELLO)?;
    transfer::receive(&mut device)?.save(SETTINGS)?;
    if let Some(rgb) = transfer::receive_image(&mut device)? {
        fs::write(Path::new(SETTINGS).with_file_name(transfer::IMAGE), rgb)?;
    }
    let loaded = Request::LoadVirtualProfile.request()?;
    if !loaded.contains(&format!(" pid={pid} display=awaiting-owner page=Home ")) {
        return Err("No profile acknowledgement from the running Material service".into());
    }
    println!("AVH-LIVE using the booted Material service through Pioneer GStreamer");
    // Relay complete packets from the GStreamer sink. Interleave a bounded
    // settings snapshot at commit boundaries on the host port only.
    let mut header = [0; 4];
    media.read_exact(&mut header)?;
    if &header != transfer::HELLO {
        return Err("No 8.11 video worker".into());
    }
    let mut bytes = vec![0; avh_state::uyvy::SIZE + 4];
    let profile = fs::read_to_string("/proc/cmdline")?
        .split_ascii_whitespace()
        .any(|s| s == "avh_panel_profile=1");
    let mut perf = [0u64; 5];
    let mut has_base = false;
    let mut snapshots = transfer::ProfileWriter::default();
    loop {
        let event = Event::read(&mut device)?.ok_or("Host display closed unexpectedly")?;
        let begin = profile.then(std::time::Instant::now);
        event.write(&mut media)?;
        media.read_exact(&mut header)?;
        if let Some(t) = begin {
            perf[0] += t.elapsed().as_micros() as u64;
        }
        if matches!(event, Event::Resume | Event::Suspend | Event::Close) {
            has_base = false;
        }
        let (n, _) = avh_state::panel_packet::header(
            u32::from_le_bytes(header),
            avh_state::uyvy::SIZE,
            has_base,
        )
        .ok_or("Unexpected media frame size or missing reference")?;
        has_base |= n != 0;
        bytes[..4].copy_from_slice(&header);
        let begin = profile.then(std::time::Instant::now);
        media.read_exact(&mut bytes[4..4 + n])?;
        if let Some(t) = begin {
            perf[1] += t.elapsed().as_micros() as u64;
        }
        let begin = profile.then(std::time::Instant::now);
        device.write_all(&bytes[..4 + n])?;
        if let Some(t) = begin {
            perf[2] += t.elapsed().as_micros() as u64;
        }
        perf[4] += n as u64;
        if event.commits_profile(n != 0) {
            let begin = profile.then(std::time::Instant::now);
            snapshots.send(&mut device, File::open(SETTINGS)?)?;
            if let Some(t) = begin {
                perf[3] += t.elapsed().as_micros() as u64;
            }
        }
        if event == Event::Close {
            break;
        }
    }
    let exit = worker.0.wait()?;
    if profile {
        println!(
            "AVH-PROFILE {} to_header_us={} to_payload_us={} virtio_us={} settings_us={} bytes={}",
            fs::read_to_string("/tmp/panel-timing")?,
            perf[0],
            perf[1],
            perf[2],
            perf[3],
            perf[4]
        );
    }
    if !exit.success() {
        return Err(format!("Video worker exited {exit}").into());
    }
    let last = Request::Status.request()?;
    if !last.contains(&format!(" pid={pid} display=released ")) {
        return Err("Unexpected panel at exit".into());
    }
    run(INIT, &["stop"])?;
    wait_for(|| !Path::new(SOCKET).exists(), "interactive panel exit")?;
    Ok(())
}
/// Exercise the installed sound pipeline with the exact settings written by
/// the booted UI. The public synthetic test packet lives in the guest observer,
/// outside the firmware image and receiver storage.
fn spatial(frame: &mut [u8]) -> Result<()> {
    const CLIP: &str = "/tmp/local-test.ec3";
    fs::write(
        CLIP,
        include_bytes!("../../fixtures/openjoc/timestamps.ec3"),
    )?;
    let render = || -> Result<Vec<u8>> {
        let result = std::process::Command::new("/opt/avh-lab/avh-audio")
            .args(["monitor", CLIP, SETTINGS])
            .output()?;
        if !result.status.success()
            || result.stdout.len() != 9248 * 4
            || result.stdout.iter().all(|&v| v == 0)
            || !String::from_utf8_lossy(&result.stderr).contains("layout 5.1.4.")
        {
            return Err(format!(
                "Object monitor {} ({} bytes) {}",
                result.status,
                result.stdout.len(),
                String::from_utf8_lossy(&result.stderr)
            )
            .into());
        }
        Ok(result.stdout)
    };
    eprintln!("AVH-AUDIO testing installed ARM object renderer");
    let before = render()?;
    eprintln!("AVH-AUDIO initial render {} bytes", before.len());
    if !surface(Event::Resume, frame)? {
        return Err("No sound settings surface".into());
    }
    let mut tap = |x, y| -> Result<()> {
        surface(Event::Down(x, y), frame)?;
        if !surface(Event::Up(x, y), frame)? {
            return Err(format!("No frame at {x},{y}").into());
        }
        Ok(())
    };
    tap(44, 423)?; // Settings
    tap(601, 118)?; // Spatial audio
    tap(601, 117)?; // JOC speaker render
    tap(335, 316)?; // Height -12 dB
    tap(335, 384)?; // Surround -12 dB
    tap(671, 248)?; // Center +6 dB
    tap(130, 36)?;
    tap(226, 222)?; // Stereo soundstage
    tap(459, 277)?; // Rear lag 3 ms
    let s = Settings::load(SETTINGS)?;
    if !s.dark()
        || s.request() != 100
        || s.value("height_db") != -12
        || s.value("surround_db") != -12
        || s.value("center_db") != 6
        || s.value("rear_lag") != 3
        || !s.mixer.curve().starts_with(&[2])
    {
        return Err(format!("Unexpected spatial controls {:?}", s.details).into());
    }
    eprintln!("AVH-AUDIO checking edited cabin mix");
    if before == render()? {
        return Err("Spatial controls did not change the PCM signal".into());
    }
    tap(44, 423)?;
    tap(601, 192)?; // Display & touch
    tap(226, 120)?; // Brightness
    tap(226, 180)?; // Trigger
    tap(226, 222)?; // Headlights
    for (night, expected) in [(true, 14), (false, 48)] {
        let state = Request::Illumination(night).request()?;
        let actual = Settings::load(SETTINGS)?;
        if actual.value("trigger") != 2
            || actual.step() != expected
            || !actual.dark()
            || !state.contains(&format!(
                " theme=dark level={expected} request={}",
                actual.request()
            ))
        {
            return Err(format!("Illumination signal failed: {state}").into());
        }
    }
    println!("AVH-BOOT illumination switched night 14 and day 48 with dark appearance retained");
    surface(Event::Close, frame)?;
    fs::remove_file(CLIP)?;
    println!(
        "AVH-BOOT dark UI adjusted 5.1.4 JOC and the packaged ARM monitor changed 9248 frames"
    );
    Ok(())
}
/// Run the installed service through the Linux input core and the virtual
/// framebuffer. A file modification wakes the observer. The status reply
/// comes from the same event loop *after* the final scanout write. No fixed
/// sleep or polling interval is included in the timed path.
fn evdev_frames(input: &mut File, pid: u32) -> Result<()> {
    use std::{
        io::{self, Read},
        os::fd::{AsRawFd, FromRawFd},
        time::Instant,
    };
    fn drain(watch: &mut File) -> io::Result<()> {
        let mut buf = [0u8; 1024];
        loop {
            match watch.read(&mut buf) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(_) => (),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(e) => return Err(e),
            }
        }
    }
    fn paints(state: &str) -> Result<u32> {
        Ok(state
            .split_ascii_whitespace()
            .find_map(|w| w.strip_prefix("paints="))
            .ok_or("Missing paint count")?
            .parse()?)
    }
    fn paint_ns(status: &str, issued: u64, complete: u64) -> Result<[u64; 3]> {
        let mut stamps = status
            .split_ascii_whitespace()
            .find_map(|s| s.strip_prefix("paint_ns="))
            .ok_or("No framebuffer timing in virtual service response")?
            .split(',');
        let mut times = [0; 3];
        let mut last = issued;
        for t in &mut times {
            *t = stamps.next().ok_or("Incomplete paint timing")?.parse()?;
            if *t < last || *t > complete {
                return Err("Framebuffer timing outside the observed input interval".into());
            }
            last = *t;
        }
        if stamps.next().is_some() {
            return Err("Unexpected framebuffer timestamp".into());
        }
        Ok(times)
    }
    let args = fs::read_to_string("/proc/cmdline")?;
    let trace = args
        .split_ascii_whitespace()
        .any(|x| x == "avh_panel_pace=1");
    // SAFETY: private nonblocking event descriptor and a static C path.
    // The caller already verified that fb0 is the virtual test display.
    let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
    if fd < 0 {
        return Err(io::Error::last_os_error().into());
    }
    let mut watch = unsafe { File::from_raw_fd(fd) };
    if unsafe { libc::inotify_add_watch(watch.as_raw_fd(), c"/dev/fb0".as_ptr(), libc::IN_MODIFY) }
        < 0
    {
        return Err(io::Error::last_os_error().into());
    }
    let mut poll = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    let mut previous = paints(&Request::Status.request()?)?;
    let mut ack = |start: Instant, page: &str| -> Result<(u128, String)> {
        loop {
            // SAFETY: poll points to a single initialized descriptor.
            let result = unsafe { libc::poll(&mut poll, 1, 3000) };
            if result < 0 {
                return Err(io::Error::last_os_error().into());
            }
            if result == 0
                || poll.revents != libc::POLLIN
                || start.elapsed() > Duration::from_secs(3)
            {
                return Err(format!("No completed framebuffer write for {page}").into());
            }
            drain(&mut watch)?;
            let status = Request::Status.request()?;

            let count = paints(&status)?;
            if count == previous {
                continue;
            }
            if count != previous + 1
                || !status.contains(page)
                || !status.contains("display=framebuffer ")
            {
                return Err(format!("Unexpected response for {page} {status}").into());
            }
            previous = count;
            let us = start.elapsed().as_micros();
            // All writes belonging to this frame preceded the acknowledgment.
            drain(&mut watch)?;
            return Ok((us, status));
        }
    };
    let eq = framebuffer()?;
    let mut sub: Option<Vec<u8>> = None;
    let fb = File::open("/dev/fb0")?;
    let mut stages = [(0u128, 0u128); 24];
    let mut writes = [(0u64, 0u64); 24];
    let mut timings = [0u128; 24];
    for (i, time) in timings.iter_mut().enumerate() {
        let (y, page) = if i % 2 == 0 {
            (237, " page=Sub ")
        } else {
            (144, " page=Eq ")
        };
        let (source, old) = if i % 2 == 0 {
            (" page=Eq ", &eq)
        } else {
            (" page=Sub ", sub.as_ref().ok_or("No subwoofer frame")?)
        };
        let start = Instant::now();
        let issued = trace.then(monotonic_ns).transpose()?;
        paneltest::emit(input, &[(3, 0, 44), (3, 1, y), (1, 330, 1), (0, 0, 0)])?;
        let (down, down_status) = ack(start, source)?;
        // Verify that feedback reached the navigation rail while the
        // finger is still down. No action may commit before release.
        let mut rail = [0u8; 88 * 2];
        let at = y as usize * 1680;
        fb.read_exact_at(&mut rail, at as u64)?;
        if rail == old[at..at + rail.len()] {
            return Err(format!("No visible press at tap {i}").into());
        }
        let release = Instant::now();
        let lifted = trace.then(monotonic_ns).transpose()?;
        paneltest::emit(input, &[(1, 330, 0), (0, 0, 0)])?;
        let (up, up_status) = ack(release, page)?;
        *time = start.elapsed().as_micros();
        stages[i] = (down, up);
        if let (Some(a), Some(b)) = (issued, lifted) {
            let press = paint_ns(&down_status, a, b)?[2] - a;
            let change = paint_ns(&up_status, b, monotonic_ns()?)?[2] - b;
            writes[i] = (press, change);
        }
        // Outside the interval, require that *every* completed paint is
        // pixel-identical to its first appearance and distinct from its peer.
        let pixels = framebuffer()?;
        let expected = if y == 237 {
            if eq == pixels {
                return Err("Subwoofer matched EQ".into());
            }
            &*sub.get_or_insert_with(|| pixels.clone())
        } else {
            &eq
        };
        if pixels != *expected {
            return Err(format!("Unstable framebuffer at tap {i}").into());
        }
    }
    for (i, t) in timings.iter().enumerate() {
        println!("AVH-EVDEV {i} {t}");
        let (down, up) = stages[i];
        println!("AVH-EVDEV-PRESS {i} {down} {up}");
        if trace {
            let (press, release) = writes[i];
            println!("AVH-PAINT-TAP {i} {press} {release}");
        }
    }
    timings.sort_unstable();
    println!(
        "AVH-SCANOUT {} {} {} {}",
        timings.len(),
        timings[11],
        timings[22],
        timings[23]
    );
    // The same 13-position slider as the external viewer. Validate an
    // entire RGB565 scanline at the thumb's centre after every paint. The
    // status acknowledgment follows the last write, even on a busy guest.
    let mut scanline = [0u8; 1680];
    let mut levels = Vec::new();
    let x = |step: usize| (296 + (344 * step + 6) / 12).clamp(298, 638) as i32;
    let mut preview = |step, press: bool| -> Result<()> {
        if press {
            paneltest::emit(
                input,
                &[(3, 0, x(step)), (3, 1, 264), (1, 330, 1), (0, 0, 0)],
            )?;
        } else {
            paneltest::emit(input, &[(3, 0, x(step)), (0, 0, 0)])?;
        }
        Ok(())
    };
    for step in 0..=12 {
        let start = Instant::now();
        preview(step, step == 0)?;
        ack(start, " page=Eq ")?;
        fb.read_exact_at(&mut scanline, 265 * 1680)?;
        if levels.contains(&scanline) {
            return Err("Repeated framebuffer thumb position".into());
        }
        levels.push(scanline);
    }
    let start = Instant::now();
    preview(0, false)?;
    ack(start, " page=Eq ")?;
    // Clock the actual Material process separately from the observer.
    // Sample only at the two boundaries, outside the wall-clock interval.
    let mut clock = 0;
    // SAFETY: pid was checked against the installed executable above.
    let error = unsafe { libc::clock_getcpuclockid(pid.try_into()?, &mut clock) };
    if error != 0 {
        return Err(io::Error::from_raw_os_error(error).into());
    }
    let cpu_us = || -> Result<u128> {
        let mut stamp = std::mem::MaybeUninit::<libc::timespec>::uninit();
        // SAFETY: the syscall writes a complete timespec on success.
        if unsafe { libc::clock_gettime(clock, stamp.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error().into());
        }
        let stamp = unsafe { stamp.assume_init() };
        Ok(Duration::new(stamp.tv_sec.try_into()?, stamp.tv_nsec.try_into()?).as_micros())
    };
    let long = args
        .split_ascii_whitespace()
        .any(|x| x == "avh_panel_endurance=1");
    let mut moves = vec![0u128; if long { 720 } else { 72 }];
    let baseline = cpu_us()?;
    let start = Instant::now();
    for (i, t) in moves.iter_mut().enumerate() {
        let step = 12 - ((i + 1) % 24).abs_diff(12);
        let sample = Instant::now();
        preview(step, false)?;
        ack(sample, " page=Eq ")?;
        fb.read_exact_at(&mut scanline, 265 * 1680)?;
        *t = sample.elapsed().as_micros();
        if scanline != levels[step] {
            return Err(format!("Lost Linux touch move {i}").into());
        }
    }
    let elapsed = start.elapsed().as_micros();
    let service = cpu_us()?
        .checked_sub(baseline)
        .ok_or("Material clock went backwards")?;
    // Run a separate fixed-rate sweep. Both lengths above end at step zero.
    // Every position has a deadline relative to the same clock origin, so
    // one slow frame cannot move later deadlines or silently drop inputs.
    let paced = if trace {
        let mut resolution = std::mem::MaybeUninit::<libc::timespec>::uninit();
        // SAFETY: clock_getres writes the complete timespec on success.
        if unsafe { libc::clock_getres(libc::CLOCK_MONOTONIC, resolution.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error().into());
        }
        let res = unsafe { resolution.assume_init() };
        let tick = Duration::new(res.tv_sec.try_into()?, res.tv_nsec.try_into()?).as_nanos();
        let mut samples = vec![(0u64, 0u64, [0u64; 3]); 240];
        let mut missed = 0;
        let begin = cpu_us()?;
        let epoch = monotonic_ns()?;
        for (i, pair) in samples.iter_mut().enumerate() {
            let due = epoch + i as u64 * 1_000_000_000 / 60;
            if let Some(wait) = due.checked_sub(monotonic_ns()?) {
                std::thread::sleep(Duration::from_nanos(wait));
            }
            let step = 12 - ((i + 1) % 24).abs_diff(12);
            let start = Instant::now();
            let issued = monotonic_ns()?;
            preview(step, false)?;
            let (_, status) = ack(start, " page=Eq ")?;
            fb.read_exact_at(&mut scanline, 265 * 1680)?;
            let completed = monotonic_ns()?;
            if scanline != levels[step] {
                return Err(format!("Incorrect paced framebuffer position {i}").into());
            }
            let times = paint_ns(&status, issued, completed)?;
            *pair = (issued - epoch, completed - epoch, times.map(|t| t - epoch));
            missed += usize::from((completed - epoch) * 60 > (i as u64 + 1) * 1_000_000_000);
        }
        let cpu = cpu_us()?
            .checked_sub(begin)
            .ok_or("Material clock went backwards")?;
        Some((tick, samples, missed, cpu))
    } else {
        None
    };
    let start = Instant::now();
    preview(7, false)?;
    ack(start, " page=Eq ")?;
    let start = Instant::now();
    paneltest::emit(input, &[(1, 330, 0), (0, 0, 0)])?;
    ack(start, " page=Eq ")?;
    if framebuffer()? != eq || Settings::load(SETTINGS)?.mixer.curve()[0] != 2 {
        return Err("Framebuffer sweep failed to restore EQ".into());
    }
    let proc = fs::read_to_string(format!("/proc/{pid}/status"))?;
    let rss_kib = proc
        .lines()
        .find_map(|s| s.strip_prefix("VmRSS:"))
        .and_then(|s| s.split_ascii_whitespace().next())
        .ok_or("Material RSS unavailable")?
        .parse::<u32>()?;
    for (i, t) in moves.iter().enumerate() {
        println!("AVH-EVDEV-MOVE {i} {t}");
    }
    println!("AVH-EVDEV-CPU {service}");
    if let Some((tick, samples, missed, cpu)) = paced {
        for (i, (issue, finish, [dispatch, drawn, written])) in samples.iter().enumerate() {
            println!("AVH-PACED-MOVE {i} {issue} {finish}");
            println!("AVH-PACED-PAINT {i} {dispatch} {drawn} {written}");
        }
        println!("AVH-PACED-60 {} {tick} {missed} {cpu}", samples.len());
    }
    moves.sort_unstable();
    let over = moves.iter().filter(|&&us| us * 60 > 1_000_000).count();
    println!(
        "AVH-EVDEV-FPS {} {elapsed} {} {} {} {} {over} {rss_kib}",
        moves.len(),
        moves.len() as u128 * 1_000_000_000 / elapsed,
        moves[moves.len() / 2 - 1],
        moves[(moves.len() * 95).div_ceil(100) - 1],
        moves[moves.len() - 1]
    );
    Ok(())
}

fn observe() -> Result<()> {
    linux_init()?;
    let pid = installed()?;
    paneltest::configure_virtual()?;
    let mut d = paneltest::make_touch()?;
    status("display=framebuffer page=Home paints=1")?;
    let home = framebuffer()?;
    for (x, y, color) in [
        (20, 204, pack(0x1d, 0x21, 0x29)),
        (24, 42, pack(0x25, 0x47, 0x79)),
        (420, 475, pack(0x11, 0x13, 0x18)),
    ] {
        let offset = 2 * (y * 840 + x);
        if home[offset..offset + 2] != color {
            return Err(format!("Unexpected Home pixel at {x},{y}").into());
        }
    }
    // Compare the actual framebuffer with a second delivery of the same
    // scene. Ignore the live clock and any console cursor in the upper left.
    Request::Release.request()?;
    let mut frame = vec![0; FRAME];
    if !surface(Event::Resume, &mut frame)? {
        return Err("No rendered Home scene".into());
    }
    let mut pixels = 0;
    for (i, (p, q)) in home
        .as_chunks::<2>()
        .0
        .iter()
        .zip(frame.as_chunks::<4>().0)
        .enumerate()
    {
        let (x, y) = (i % 840, i / 840);
        if y < 80 && (x < 16 || (470..620).contains(&x)) {
            continue;
        }
        if *p != pack(q[0], q[1], q[2]) {
            return Err(format!("Pixel mismatch at {x},{y}").into());
        }
        pixels += 1;
    }
    if pixels < 385000 {
        return Err("Insufficient coverage".into());
    }
    println!("AVH-BOOT Material Home verified on the 840x480 framebuffer against RGBA output");
    surface(Event::Close, &mut frame)?;
    let event = (0u8..64)
        .find(|i| {
            fs::read_to_string(format!("/sys/class/input/event{i}/device/name"))
                .is_ok_and(|s| s.trim() == "AVH virtual panel")
        })
        .ok_or("No virtual touchscreen")?;
    Request::Framebuffer(0, event).request()?;
    paneltest::tap(&mut d, 44, 144)?;
    status("display=framebuffer page=Eq ")?;
    paneltest::tap(&mut d, 497, 264)?;
    wait_for(
        || Settings::load(SETTINGS).is_ok_and(|s| s.mixer.curve()[0] == 2),
        "running service EQ",
    )?;
    if framebuffer()? == home {
        return Err("No new framebuffer after touch".into());
    }
    println!("AVH-BOOT virtual touch opened EQ and set bass to +2 dB");
    if fs::read_to_string("/proc/cmdline")?
        .split_ascii_whitespace()
        .any(|s| s == "avh_panel_lab=1")
    {
        evdev_frames(&mut d, pid)?;
    }
    let old = run(INIT, &["suspend"])?;
    if !old.contains("display=suspended page=Eq ") || surface(Event::Resume, &mut frame)? {
        return Err("Priority suspension failed".into());
    }
    paneltest::tap(&mut d, 44, 237)?;
    thread::sleep(Duration::from_millis(160));
    if Request::Status.request()? != old {
        return Err("Input reached a suspended screen".into());
    }
    run(INIT, &["resume"])?;
    status("display=framebuffer page=Eq ")?;
    paneltest::tap(&mut d, 44, 237)?;
    status("display=framebuffer page=Sub ")?;
    println!("AVH-BOOT suspend blocked input and output until resume");
    run(INIT, &["release"])?;
    status("display=released page=Sub ")?;
    if !surface(Event::Resume, &mut frame)? {
        return Err("Owner failed to acquire surface".into());
    }
    let sub = frame.clone();
    surface(Event::Down(44, 423), &mut frame)?;
    if !surface(Event::Up(44, 423), &mut frame)? || sub == frame {
        return Err("No settings output".into());
    }
    let after = status("display=surface page=Settings ")?;
    if !after.contains(&format!(" pid={pid} ")) {
        return Err("Owner handoff did not preserve the UI session".into());
    }
    println!("AVH-BOOT owner received Settings after handoff in the same session");
    video(&mut frame)?;
    println!("AVH-BOOT Pioneer GStreamer UYVY Settings and EQ frames matched the video sink caps and source pixels");
    spatial(&mut frame)?;
    run(INIT, &["stop"])?;
    wait_for(
        || !Path::new(SOCKET).exists() && !Path::new(&format!("/proc/{pid}/exe")).exists(),
        "service exit",
    )?;
    println!("AVH-BOOT packaged stop hook released the panel");
    Ok(())
}
pub(super) fn check() -> Result<()> {
    // /proc and /sys are mounted by the original inittab after we spawn.
    wait_for(
        || Path::new("/proc/device-tree/compatible").exists(),
        "original filesystem mounts",
    )?;
    test_machine()?;
    let args = fs::read_to_string("/proc/cmdline")?;
    let arg = |key: &str| args.split_ascii_whitespace().any(|s| s == key);
    let (prefix, outcome) = match (arg("avh_live=1"), arg("avh_stock_boot=1")) {
        (true, false) => ("AVH-LIVE", interactive()),
        (false, true) => ("AVH-STOCK", factory()),
        (false, false) => ("AVH-BOOT", observe()),
        _ => return Err("A factory boot cannot start Material".into()),
    };
    match outcome {
        Ok(()) => println!("{prefix} PASS"),
        Err(e) => println!("{prefix} FAIL {e}"),
    }
    test_machine()?;
    crate::drain_console()?;
    run("/sbin/poweroff", &["-f"])?;
    Ok(())
}
