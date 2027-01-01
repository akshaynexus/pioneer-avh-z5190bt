//! Second Linux 6 boot. Use the normal Bluetooth and Wi-Fi paths, but feed
//! a synthetic phone to the independently built receiver instead of USB.
use super::{
    bluetooth, fs, radios, save, serial, station, thread, wireless, Client, Command, Duration,
    Path, Read, Report, Result, Service, Stdio, TcpStream,
};
use avh_receiver::panel::PanelLease;
use avh_state::boot::Command as PanelControl;
use std::{
    os::{fd::OwnedFd, unix::net::UnixDatagram},
    time::Instant,
};

const ROOT: &str = "/mnt/livi";
const LAB: &str = "/mnt/livi/avh-projection-lab";
const APP: &str = "/mnt/livi/avh-receiver";
const STATUS: &str = "/tmp/projected.status";
const BOARD: &str = "/tmp/projected.json";
const INPUT_READY: &str = "/mnt/livi/receiver/input-ready";

pub(super) fn requested() -> Result<bool> {
    Ok(fs::read_to_string("/proc/cmdline")?
        .split_ascii_whitespace()
        .any(|v| v == "avh_lts_projection=1"))
}

pub(super) fn phone(tcp: TcpStream) -> Result<()> {
    tcp.set_nodelay(true)?;
    // stdin belongs to the Wi-Fi station, in a different network namespace
    // from the receiver. Keep its WPA process alive until the session ends.
    let exit = Command::new(LAB)
        .args(["--lab-phone", ROOT])
        .stdin(Stdio::from(OwnedFd::from(tcp)))
        .status()?;
    if !exit.success() {
        return Err("Wireless phone did not finish AAP".into());
    }
    Ok(())
}

// Use a separate, VM-only controller peer. The receiver and its ALSA child
// have no test acknowledgements and cannot read back the simulated ring.
fn audio_peer(app: &str) -> Result<Service> {
    Ok(Service(
        Command::new("/mnt/livi/avh-phone-audio")
            .args(["--peer", app])
            .stdin(Stdio::from(fs::File::open("/mnt/livi/stereo.raw")?))
            .spawn()?,
    ))
}

fn report() -> Option<Report> {
    Report::decode(&fs::read(STATUS).ok()?)
}

fn exercise_input(touch: &mut fs::File, android: bool) -> Result<Vec<u8>> {
    let reference = fs::read("/mnt/livi/live.rgb565")?;
    if reference.len() != 840 * 480 * 2 {
        return Err("Wrong projection reference dimensions".into());
    }
    let mut frame = vec![0; reference.len()];
    let mut phone_frame = || {
        fs::File::open("/dev/fb0")
            .and_then(|mut fb| fb.read_exact(&mut frame))
            .is_ok()
            && frame == reference
    };
    super::wait_for(
        || {
            (!android || Path::new(INPUT_READY).exists())
                && PanelControl::Status
                    .request()
                    .is_ok_and(|s| s.contains("display=projection "))
                && phone_frame()
        },
        "live phone pixels, input channel and exclusive Material display",
    )?;
    // The black bar at x=8 must never become a tap on the phone. The peer
    // checks its very first event is x=384, then checks release and key up.
    super::paneltest::tap(touch, 8, 200)?;
    super::paneltest::tap(touch, 404, 200)?;
    super::paneltest::next_track(touch)?;
    if android {
        save("/mnt/livi/receiver/presented", "")?;
    }
    Ok(reference)
}

fn wait_home(reference: &[u8]) -> Result<()> {
    let mut frame = vec![0; reference.len()];
    super::wait_for(
        || {
            PanelControl::Status
                .request()
                .is_ok_and(|s| s.contains("display=framebuffer page=Home "))
                && fs::File::open("/dev/fb0")
                    .and_then(|mut fb| fb.read_exact(&mut frame))
                    .is_ok()
                && frame != reference
        },
        "Material home after phone disconnect",
    )
}

// Isolated media exercise after both Android sessions have torn down. Never
// publish a wireless link for this test or supply an accessory identity.
fn carplay_media(touch: &mut fs::File) -> Result<()> {
    // The projection-only boot skips the general network suite, which
    // normally raises loopback for its Bonjour tests.
    super::run("/sbin/ifconfig", &["lo", "127.0.0.1", "up"])?;
    let owner = Path::new(ROOT).join("receiver");
    let mut program = Command::new(LAB);
    let (events, log) = UnixDatagram::pair()?;
    events.set_nonblocking(true)?;
    let mut display = PanelLease::acquire(&owner, "carplay", &mut program)?;
    let mut controller = audio_peer("carplay")?;
    let mut decoder = Service(
        program
            .arg("--lab-cp-media")
            .arg(&owner)
            .stdout(Stdio::from(OwnedFd::from(log)))
            .spawn()?,
    );
    let mut data = [0; 256];
    let start = Instant::now();
    loop {
        if let Some(status) = decoder.0.try_wait()? {
            return Err(
                format!("CarPlay lab decoder stopped before presentation ({status})").into(),
            );
        }
        if start.elapsed() > Duration::from_secs(15) {
            return Err("Missing CarPlay media presentation".into());
        }
        match events.recv(&mut data) {
            Ok(n) if &data[..n] == b"AVH-PROJECTION-FRAME\n" => break,
            Ok(_) => (),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                display.pump(false)?;
                thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(e.into()),
        }
    }
    display.pump(true)?;
    let reference = exercise_input(touch, false)?;
    if !decoder.0.wait()?.success()
        || !controller.0.wait()?.success()
        || owner.join("cp-control.sock").try_exists()?
    {
        return Err("CarPlay media, HID or audio teardown failed".into());
    }
    drop(display);
    wait_home(&reference)?;
    if report().is_none_or(|r| r.state != wireless::SERVICE) {
        return Err("Lab media changed wireless phone status".into());
    }
    println!("AVH-CP-MATERIAL-MEDIA-PASS");
    Ok(())
}

pub(super) fn exercise(controllers: &radios::Controllers) -> Result<()> {
    if Path::new("/dev/i2c-3").try_exists()? || Path::new("/tmp/avh-virtual-usb").try_exists()? {
        return Err("Expected a guest without I2C or virtual USB ownership".into());
    }
    if !Command::new(LAB)
        .args(["--lab-identities", ROOT])
        .status()?
        .success()
    {
        return Err("Failed to prepare per-boot test identities".into());
    }
    super::paneltest::configure()?;
    let mut touch = super::paneltest::make_touch()?;
    let mut material = Service(
        Command::new("/opt/avh-lab/avh-panel")
            .args(["service", "run"])
            .env("AVH_WIRELESS_STATUS", STATUS)
            .spawn()?,
    );
    let home = || {
        PanelControl::Status
            .request()
            .is_ok_and(|s| s.contains("display=framebuffer page=Home "))
    };
    super::wait_for(home, "Material home before wireless handoff")?;
    save(
        BOARD,
        r#"{"ssid":"AVH-Lab","channel":36,"transport":"existing_interface","interface":"wlan0",
        "projection":{"state":"/mnt/livi/receiver","android_auto":true,"material_panel":true}}"#,
    )?;
    let check = Command::new(APP)
        .args(["check-projection", BOARD])
        .output()?;
    let info: serde_json::Value = serde_json::from_slice(&check.stdout)?;
    if !check.status.success()
        || info["wifi"] != "RadioDetected"
        || info["android_auto"] != "identity_loaded"
        || info["android_usb"] != "unconfigured"
        || info["carplay"] != "helper_absent"
        || info["material"] != "responding"
        || info["android_auto_enabled"] != true
        || info["carplay_enabled"] != false
        || Path::new("/mnt/livi/receiver/identity.json").exists()
        || Path::new("/mnt/livi/receiver/pairings.json").exists()
        || Path::new("/mnt/livi/receiver/accessory-id").exists()
        || Path::new(STATUS).exists()
    {
        return Err("Unexpected or state-changing projection readiness report".into());
    }
    println!("AVH-PROJECTION-READINESS-PASS");
    let (socket, peer) = controllers.channel(bluetooth::ANDROID)?;
    let (serial, _relay) = serial::connect(peer)?;
    let mut controller = audio_peer("android-auto")?;
    let mut phone = station(Client::Android, serial)?;
    let mut receiver = Service(
        Command::new(APP)
            .args(["android", BOARD])
            .env("AVH_WIRELESS_STATUS", STATUS)
            .stdin(Stdio::from(socket))
            .spawn()?,
    );
    let start = Instant::now();
    let mut joined = false;
    loop {
        if start.elapsed() > Duration::from_secs(70)
            || receiver.0.try_wait()?.is_some()
            || phone.0.try_wait()?.is_some()
        {
            return Err(format!("No wireless video frame, status {:?}", report()).into());
        }
        if let Some(r) = report() {
            joined |= r.state == wireless::JOIN;
            if r == (Report {
                state: wireless::LINK,
                configured: 2,
                platform: 2,
                error: 0,
            }) {
                break;
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    if !joined {
        return Err("Missing joining state before first frame".into());
    }
    let reference = exercise_input(&mut touch, true)?;
    if !phone.0.wait()?.success() || !receiver.0.wait()?.success() {
        return Err("Wireless Android Auto shutdown failed".into());
    }
    if !controller.0.wait()?.success() {
        return Err("Wi-Fi phone audio never reached the controller".into());
    }
    if report().is_none_or(|r| r.state != wireless::SERVICE) {
        return Err("Stale wireless Android Auto status".into());
    }
    wait_home(&reference)?;
    println!("AVH-MATERIAL-PROJECTION-INPUT-PASS");
    println!("AVH-WIRELESS-ANDROID-PASS");
    // Reuse the authenticated test identities but require fresh frame,
    // focus, touch and teardown evidence after switching to the USB cable.
    for name in ["input-ready", "presented"] {
        fs::remove_file(Path::new(ROOT).join("receiver").join(name))?;
    }
    fs::create_dir("/tmp/avh-usb")?;
    super::run(
        "/bin/mount",
        &["-t", "configfs", "configfs", "/tmp/avh-usb"],
    )?;
    let mut controller = audio_peer("android-auto")?;
    let attached = Instant::now();
    let mut cable = Service(
        Command::new(LAB)
            .args(["--lab-usb-material", ROOT])
            .spawn()?,
    );
    // Unlike the wireless session there is no LINK report on USB. The
    // previous phone's marker was removed above. Wait for this peer's
    // input channel before timing focus and pixels. Its 50 s session
    // deadline still covers enumeration, negotiation, input and teardown.
    while !Path::new(INPUT_READY).try_exists()? {
        if let Some(status) = cable.0.try_wait()? {
            return Err(format!("USB phone exited before opening input ({status})").into());
        }
        if attached.elapsed() >= Duration::from_secs(50) {
            return Err("USB phone did not open the input channel".into());
        }
        thread::sleep(Duration::from_millis(20));
    }
    println!(
        "USB phone input ready after {} ms",
        attached.elapsed().as_millis()
    );
    let reference = exercise_input(&mut touch, true)?;
    if !cable.0.wait()?.success() || !controller.0.wait()?.success() {
        return Err("Wired Android Auto shutdown failed".into());
    }
    wait_home(&reference)?;
    println!("AVH-USB-MATERIAL-RETURN-PASS");
    carplay_media(&mut touch)?;
    PanelControl::Stop.request()?;
    if !material.0.wait()?.success() {
        return Err("Material did not stop cleanly after projection".into());
    }
    // An explicit local CarPlay profile must stop at the missing hardware
    // authorization helper, even with a valid virtual Bluetooth connection.
    const APPLE: &str = "/tmp/guest-accessory.json";
    const CP_STATUS: &str = "/tmp/guest-accessory.status";
    save(
        APPLE,
        r#"{"ssid":"AVH-Lab","channel":36,"transport":"existing_interface","interface":"wlan0",
        "carplay":{"authentication":"pioneer_wired","name":"Guest","model":"Lab","manufacturer":"Test",
            "serial":"VM","hardware":"VM","firmware":"VM"},
        "projection":{"state":"/mnt/livi/receiver","carplay":true}}"#,
    )?;
    let (socket, _peer) = controllers.channel(bluetooth::CARPLAY)?;
    let result = Command::new(APP)
        .args(["carplay", APPLE])
        .env("AVH_WIRELESS_STATUS", CP_STATUS)
        .stdin(Stdio::from(socket))
        .status()?;
    // A stopped process intentionally decodes as SERVICE. Check its final
    // reason separately without treating it as a currently connected phone.
    let snapshot = fs::read_to_string(CP_STATUS)?;
    let last = Report::decode(snapshot.as_bytes());
    if result.success()
        || last.is_none_or(|r| r.state != wireless::SERVICE)
        || !snapshot.contains(&format!("\"error\":{}", wireless::ERR_MFI_HELPER))
        || !snapshot.contains("Check the local CarPlay MFi helper")
    {
        return Err(format!("Unexpected guest CarPlay authentication status {last:?}").into());
    }
    println!("AVH-WIRELESS-CARPLAY-AUTH-PASS");

    // The VM has no accessory on the physical bus. A legitimate profile
    // alone must never trigger discovery, pairing or a connected state.
    const STATE: &str = "/mnt/livi/receiver";
    const PROFILE: &str = "/mnt/livi/receiver/pioneer-mfi.json";
    if Path::new("/dev/i2c-3").try_exists()? || !Path::new("/mnt/livi/avh-wired-mfi").is_file() {
        return Err("Expected the installed adapter and a virtual board without I2C3".into());
    }
    save(PROFILE, r#"{"i2c_address":16}"#)?;
    let check = Command::new(APP)
        .args(["check-projection", APPLE])
        .output()?;
    let report: serde_json::Value = serde_json::from_slice(&check.stdout)?;
    let info = Command::new("/mnt/livi/avh-projection")
        .args(["carplay-info", STATE])
        .output()?;
    fs::remove_file(PROFILE)?;
    if !check.status.success()
        || report["carplay_enabled"] != true
        || report["carplay"] != "pioneer_unavailable"
        || info.status.success()
        || !info.stdout.is_empty()
    {
        return Err("Local Pioneer profile incorrectly indicated CarPlay availability".into());
    }
    for item in ["identity.json", "pairings.json", "accessory-id"] {
        if Path::new(STATE).join(item).try_exists()? {
            return Err("CarPlay created identity state without hardware".into());
        }
    }
    println!("AVH-CARPLAY-PIONEER-NO-CHIP-PASS");
    Ok(())
}
