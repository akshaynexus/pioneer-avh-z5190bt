//! In-guest integration test on the ARM VExpress kernels. There is no connection
//! to an external network or phone. The startup test uses a separate guest.
mod boot;
mod controller;
mod discovery;
mod handoff;
mod iap_fixture;
mod paneltest;
mod projection;
mod radios;
mod serial;
use avh_receiver::bluetooth;
use avh_receiver::{aoa, carplay, wifi::AccessPoint};
use avh_state::wireless::{self, Report};
use handoff::{Client, Join, AP_IP, FREQ, SSID};
use livi_setup_codecs::nl80211;
use std::{
    env, fs,
    io::{self, Read, Write},
    net::{SocketAddrV6, TcpStream},
    os::unix::fs::OpenOptionsExt,
    path::Path,
    process::{self, Child, Command, Stdio},
    thread,
    time::Duration,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const ROOT: &str = "/opt/avh-lab";
const ANDROID_TCP: &str = "/tmp/android-transport-ready";
fn fixture(name: &str) -> std::path::PathBuf {
    let in_ram = env::var_os("AVH_VM_FIXTURES").is_some_and(|v| v == "/mnt");
    Path::new(if in_ram { "/mnt" } else { ROOT }).join(name)
}
struct Service(Child);
impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn run(cmd: &str, args: &[&str]) -> Result<String> {
    let out = Command::new(cmd).args(args).output()?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.status.success() {
        return Err(format!(
            "{cmd} exited {}. {} {}",
            out.status,
            String::from_utf8_lossy(&out.stderr),
            stdout
        )
        .into());
    }
    Ok(stdout)
}
fn save(path: &str, value: &str) -> Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(value.as_bytes())?;
    Ok(())
}
fn wait_for<F: FnMut() -> bool>(mut f: F, why: &str) -> Result<()> {
    for _ in 0..120 {
        if f() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err(format!("Timed out during {why}").into())
}
fn wifi_status(iface: &str) -> String {
    run(
        "/usr/sbin/wpa_cli",
        &["-p", "/tmp/control", "-i", iface, "status"],
    )
    .unwrap_or_default()
}
fn require_guest() -> Result<()> {
    let compatible = fs::read("/proc/device-tree/compatible")?;
    if !compatible
        .split(|b| *b == 0)
        .any(|s| s == b"arm,vexpress,v2p-ca9")
        || !fs::read_to_string("/proc/cmdline")?.contains("init=/opt/avh-lab/wireless virtual-test")
    {
        return Err("Requires the isolated AVH test guest".into());
    }
    Ok(())
}
fn setup_guest() -> Result<()> {
    if process::id() != 1 || env::args().nth(1).as_deref() != Some("virtual-test") {
        return Err("Expected guest init".into());
    }
    run("/bin/mount", &["-t", "proc", "proc", "/proc"])?;
    run("/bin/mount", &["-t", "sysfs", "sysfs", "/sys"])?;
    require_guest()?;
    for dir in ["/tmp", "/var"] {
        run("/bin/mount", &["-t", "tmpfs", "tmpfs", dir])?;
    }
    fs::create_dir_all("/dev/pts")?;
    run("/bin/mount", &["-t", "devpts", "devpts", "/dev/pts"])?;
    save("/tmp/avh-virtual-serial", "")?;
    fs::create_dir_all("/var/run")?;
    fs::create_dir_all("/tmp/control")?;
    env::set_current_dir(ROOT)?;
    if fs::read_to_string("/proc/cmdline")?.contains("avh_container_test=1") {
        if !fs::read_to_string("/proc/mounts")?
            .lines()
            .any(|s| s.contains(" / squashfs ro,"))
        {
            return Err("Expected the packaged read-only filesystem".into());
        }
        let installer = "/mnt/avh-bench";
        for op in ["install", "verify", "install"] {
            run(installer, &[op])?;
        }
        for name in [
            "avh-panel",
            "avh-receiver",
            "avh-wired-mfi",
            "avh-audio",
            "libavh-spp.so",
            "libavh-video.so",
            "avh-video.h",
            "airplay-server",
            "airplay-info",
        ] {
            if fs::read(Path::new("/tmp/avh-811-test").join(name))? != fs::read(name)? {
                return Err("Bench installer and packaged runtime differ".into());
            }
        }
        run(
            "/tmp/avh-811-test/avh-receiver",
            &["validate", "/tmp/avh-811-test/example-board.json"],
        )?;
        run(installer, &["uninstall"])?;
        if Path::new("/tmp/avh-811-test").exists() {
            return Err("Bench directory not removed".into());
        }
        println!(
            "AVH-LAB ARM bench install, verify, repeat and removal passed with packaged binaries"
        );
    }
    for iface in ["wlan0", "wlan1", "wlan2"] {
        let path = fs::canonicalize(format!("/sys/class/net/{iface}/device/driver"))?;
        println!("AVH-LAB {iface} driver {}", path.display());
        if path.file_name().is_none_or(|x| x != "mac80211_hwsim") {
            return Err("Expected simulated radios".into());
        }
    }
    Ok(())
}
fn wlan(nic: &str, j: &Join, ap: bool) -> Result<Service> {
    let mode = if ap {
        "mode=2\nfrequency"
    } else {
        "mode=0\nscan_freq"
    };
    let cfg = format!("/tmp/{nic}.conf");
    let text=format!("ctrl_interface=/tmp/control\nnetwork={{\nssid=\"{}\"\n{mode}={FREQ}\nkey_mgmt=WPA-PSK\nproto=RSN\npairwise=CCMP\ngroup=CCMP\npsk=\"{}\"\n}}\n",j.ssid,j.key);
    save(&cfg, &text)?;
    let log = fs::File::create_new(format!("/tmp/{nic}.log"))?;
    let mut process = Service(
        Command::new("/usr/sbin/wpa_supplicant")
            .args(["-Dnl80211", "-i", nic, "-c", &cfg])
            .stdout(log.try_clone()?)
            .stderr(log)
            .stdin(Stdio::null())
            .spawn()?,
    );
    wait_for(
        || {
            process.0.try_wait().ok().flatten().is_some()
                || wifi_status(nic).contains("wpa_state=COMPLETED")
        },
        nic,
    )?;
    if let Some(status) = process.0.try_wait()? {
        return Err(format!("wpa_supplicant exited {status}").into());
    }
    let status = wifi_status(nic);
    for line in [
        "wpa_state=COMPLETED",
        "freq=5180",
        "pairwise_cipher=CCMP",
        "key_mgmt=WPA2-PSK",
        if ap { "mode=AP" } else { "mode=station" },
    ] {
        if !status.lines().any(|s| s == line) {
            return Err(format!("{nic} missing {line}").into());
        }
    }
    println!(
        "AVH-LAB {nic} {} {FREQ} MHz WPA2-PSK CCMP completed",
        if ap { "AP" } else { "station" }
    );
    Ok(process)
}
fn negotiate_android() -> Result<Vec<u8>> {
    use livi_setup_codecs::{proto, wpp};
    let mut input = io::stdin().lock();
    // The parent supplies a duplex socket as fd 0.
    let mut output = fs::File::from(std::os::fd::AsFd::as_fd(&input).try_clone_to_owned()?);
    let mut frames = Vec::<u8>::new();
    for (request, answer) in [
        (
            wpp::MSG_WIFI_VERSION_REQUEST,
            wpp::frame(wpp::MSG_WIFI_VERSION_RESPONSE, &proto::pb_varint(1, 6)),
        ),
        (
            wpp::MSG_WIFI_START_REQUEST,
            wpp::frame(wpp::MSG_WIFI_INFO_REQUEST, &[]),
        ),
        (wpp::MSG_WIFI_INFO_RESPONSE, vec![]),
    ] {
        let mut h = [0u8; 4];
        input.read_exact(&mut h)?;
        let n = u16::from_be_bytes([h[0], h[1]]) as usize;
        if u16::from_be_bytes([h[2], h[3]]) != request || n > 512 {
            return Err("Wrong WPP order".into());
        }
        let mut body = vec![0u8; n];
        input.read_exact(&mut body)?;
        frames.extend(h);
        frames.extend(body);
        output.write_all(&answer)?;
    }
    Ok(frames)
}
fn client(which: Client) -> Result<()> {
    require_guest()?;
    if process::id() == 1 {
        return Err("Expected a test station".into());
    }
    // SAFETY: this single-threaded guest child has no open network sockets.
    if unsafe { libc::unshare(libc::CLONE_NEWNET) } != 0 {
        return Err(io::Error::last_os_error().into());
    }
    let i = which.phy();
    let nic = format!("wlan{i}");
    save(&format!("/tmp/ready{i}"), "")?;
    let bytes = if which == Client::Android {
        negotiate_android()?
    } else {
        let mut profile =
            fs::File::from(std::os::fd::AsFd::as_fd(&io::stdin()).try_clone_to_owned()?);
        let bytes = iap_fixture::settings(&mut profile, None)?;
        println!("AVH-LAB iAP2 link frames carried guest Wi-Fi messages only, no MFi identity");
        bytes
    };
    let settings = which.decode(&bytes)?;
    println!("AVH-LAB {} settings via RFCOMM", which.name());
    let _wifi = wlan(&nic, &settings, false)?;
    let lease = run(
        "/sbin/udhcpc",
        &[
            "-n",
            "-q",
            "-f",
            "-t",
            "5",
            "-T",
            "1",
            "-i",
            &nic,
            "-s",
            "/bin/true",
        ],
    )?;
    let ip = lease
        .lines()
        .find_map(|line| line.strip_prefix("Lease of ")?.split_whitespace().next())
        .ok_or("No DHCP lease")?;
    let address: std::net::Ipv4Addr = ip.parse()?;
    if address.octets()[..3] != [192, 168, 50] || !(2..=15).contains(&address.octets()[3]) {
        return Err("Unexpected guest address".into());
    }
    run(
        "/sbin/ifconfig",
        &[&nic, ip, "netmask", "255.255.255.0", "up"],
    )?;
    println!("AVH-LAB {} DHCP {ip}", which.name());
    if which == Client::Android {
        use livi_setup_codecs::wpp;
        fs::File::from(std::os::fd::AsFd::as_fd(&io::stdin()).try_clone_to_owned()?)
            .write_all(&wpp::frame(wpp::MSG_WIFI_CONNECTION_STATUS, &[8, 0]))?;
    }
    let port = if which == Client::Apple {
        discovery::resolve(address)?
    } else {
        which.port()
    };
    let mut tcp =
        TcpStream::connect_timeout(&format!("{AP_IP}:{port}").parse()?, Duration::from_secs(5))?;
    if which == Client::Android && projection::requested()? {
        return projection::phone(tcp);
    }
    tcp.set_read_timeout(Some(Duration::from_secs(10)))?;
    if which == Client::Android {
        save(ANDROID_TCP, "")?;
        let mut version = [0u8; 10];
        tcp.read_exact(&mut version)?;
        if version != [0, 3, 0, 6, 0, 1, 0, 1, 0, 7] {
            return Err("AAP version frame mismatch".into());
        }
        tcp.write_all(&[0, 3, 0, 8, 0, 2, 0, 1, 0, 7, 0, 0])?;
        // Keep the socket until the final URB has reached libusb.
        wait_for(
            || Path::new("/tmp/transport-confirmed").is_file(),
            "AAP transfer confirmation",
        )?;
        println!("AVH-LAB Android virtual client received AAP version request over Wi-Fi");
        return Ok(());
    }
    rtsp_options(&mut tcp)?;
    drop(tcp);
    wait_for(
        || avh_receiver::wifi::link_local(&nic).is_ok(),
        "station IPv6 link-local",
    )?;
    let addr = fs::read_to_string("/tmp/avh-ipv6")?.trim().parse()?;
    let name = std::ffi::CString::new(nic)?;
    // SAFETY: the interface name is NUL-terminated and owned for the duration.
    let scope = unsafe { libc::if_nametoindex(name.as_ptr()) };
    if scope == 0 {
        return Err("No IPv6 station interface".into());
    }
    let address = SocketAddrV6::new(addr, port, 0, scope);
    let mut tcp = TcpStream::connect_timeout(&address.into(), Duration::from_secs(5))?;
    tcp.set_read_timeout(Some(Duration::from_secs(5)))?;
    rtsp_options(&mut tcp)?;
    // Hold the IPv6 control connection open until the receiver identifies
    // the accepted socket in its own process. OPTIONS alone is not projection.
    wait_for(
        || Path::new("/tmp/avh-apple-owned").is_file(),
        "receiver recognition of the IPv6 control socket",
    )?;
    drop(tcp);
    println!("AVH-LAB stock AirPlay responded over Wi-Fi IPv4 and IPv6 link-local");
    controller::receive(ip.parse()?)
}
fn rtsp_options(tcp: &mut TcpStream) -> Result<()> {
    tcp.write_all(b"OPTIONS * RTSP/1.0\r\nCSeq: 1\r\n\r\n")?;
    let mut data = Vec::new();
    let mut b = [0; 1];
    while !data.ends_with(b"\r\n\r\n") && data.len() < 4096 {
        tcp.read_exact(&mut b)?;
        data.push(b[0]);
    }
    let text = std::str::from_utf8(&data)?;
    let status = text.lines().next().unwrap_or_default();
    println!(
        "AVH-LAB Pioneer RTSP OPTIONS status {}",
        status.chars().take(28).collect::<String>()
    );
    if !status.starts_with("RTSP/1.0 200")
        || !text.lines().any(|l| l.eq_ignore_ascii_case("CSeq: 1"))
    {
        return Err("AirPlay OPTIONS did not succeed".into());
    }
    Ok(())
}
fn start_apple(addr: std::net::Ipv6Addr) -> Result<avh_receiver::bonjour::PioneerServer> {
    save("/tmp/avh-ipv6", &addr.to_string())?;
    fs::create_dir_all("/tmp/avh-home/Library/Preferences")?;
    env::set_var("GST_REGISTRY", "/tmp/gst_registry");
    env::set_var("HOME", "/tmp/avh-home");
    let mut server = avh_receiver::bonjour::PioneerServer::launch([0, 0xaa, 1, 1, 0, 1])?;
    for _ in 0..160 {
        server.healthy()?;
        if carplay::server_socket_state(&server, Client::Apple.port(), addr, false)? {
            println!("AVH-LAB stock AirPlay server listening on IPv6");
            return Ok(server);
        }
        thread::sleep(Duration::from_millis(150));
    }
    Err("AirPlay listener did not start".into())
}
fn station(which: Client, stream: fs::File) -> Result<Service> {
    let proc = Service(
        Command::new(fixture("wireless"))
            .arg(which.name())
            .stdin(Stdio::from(stream))
            .spawn()?,
    );
    let index = which.phy();
    let path = format!("/tmp/ready{index}");
    wait_for(|| Path::new(&path).exists(), "new station namespace")?;
    if fs::read_link("/proc/self/ns/net")?
        == fs::read_link(format!("/proc/{}/ns/net", proc.0.id()))?
    {
        return Err("Station and AP must have distinct network stacks".into());
    }
    nl80211::assign_simulated_client(index, proc.0.id())?;
    Ok(proc)
}

fn exercise_android(controllers: &radios::Controllers) -> Result<()> {
    const BOARD: &str = "/tmp/avh-hwsim.json";
    const STATUS: &str = "/tmp/avh-android.status";
    // Give the packaged receiver the virtual encrypted RFCOMM socket
    // directly and put the serial relay on the simulated phone's end.
    save(
        BOARD,
        r#"{"ssid":"AVH-Lab","channel":36,"transport":"existing_interface","interface":"wlan0","android_virtual_port":1}"#,
    )?;
    let (socket, peer) = controllers.channel(bluetooth::ANDROID)?;
    let (serial, _relay) = serial::connect(peer)?;
    let mut phone = station(Client::Android, serial)?;
    save("/tmp/avh-virtual-usb", "")?;
    let bus = aoa::Port::available_bus(1)?;
    let mut receiver = Service(
        Command::new("./avh-receiver")
            .args(["android", BOARD])
            .env("AVH_WIRELESS_STATUS", STATUS)
            .stdin(Stdio::from(socket))
            .spawn()?,
    );
    let report = || Report::decode(&fs::read(STATUS).ok()?);
    let expected = |state| {
        Some(Report {
            state,
            configured: 2,
            platform: 2,
            error: 0,
        })
    };
    // USB attachment can only begin after the wireless station has a DHCP
    // lease and a TCP connection. Budget that step separately, using the
    // receiver's WPP deadline. A dead peer must fail immediately.
    let start = std::time::Instant::now();
    while !Path::new(ANDROID_TCP).try_exists()? {
        if let Some(status) = phone.0.try_wait()? {
            return Err(
                format!("Wireless station exited before AAP TCP connect ({status})").into(),
            );
        }
        if let Some(status) = receiver.0.try_wait()? {
            return Err(format!(
                "Android receiver exited during Wi-Fi setup ({status}, {:?})",
                report()
            )
            .into());
        }
        if start.elapsed() > Duration::from_secs(45) {
            return Err(format!(
                "Timed out before Android TCP connect, status {:?}",
                report()
            )
            .into());
        }
        thread::sleep(Duration::from_millis(50));
    }
    // No udev daemon in the guest. Let the virtual host finish enumeration
    // before libusb caches its initial device list.
    wait_for(
        || {
            fs::read_dir("/sys/bus/usb/devices").is_ok_and(|mut devices| {
                devices.any(|entry| {
                    let Ok(entry) = entry else { return false };
                    let attr = |k: &str| {
                        fs::read_to_string(entry.path().join(k))
                            .unwrap_or_default()
                            .trim()
                            .to_string()
                    };
                    attr("idVendor") == "18d1"
                        && attr("idProduct") == "2d00"
                        && attr("bConfigurationValue") == "1"
                })
            })
        },
        "virtual Android accessory enumeration",
    )?;
    if report() != expected(wireless::JOIN) {
        return Err("Wrong Android status before the first AAP payload".into());
    }
    println!("AVH-LAB Android setup crossed the linked ARM SPP relay");
    println!("AVH-LAB local virtual bus {bus} available to Pioneer");
    let mut stock = Service(Command::new(fixture("usb-check")).spawn()?);
    let status = stock.0.wait()?;
    if !status.success() {
        return Err(format!("Pioneer bulk I/O fixture exited {status}").into());
    }
    println!("AVH-LAB stock PipeTransport selected bus, initialized AOA and located endpoints");
    wait_for(
        || report() == expected(wireless::LINK),
        "bidirectional AAP handoff",
    )?;
    save("/tmp/transport-confirmed", "")?;
    if !phone.0.wait()?.success() || !receiver.0.wait()?.success() {
        return Err("Android receiver or virtual station failed".into());
    }
    if report().is_none_or(|r| r.state != wireless::SERVICE) {
        return Err("Stale Android status after the receiver exited".into());
    }
    // VHCI completes detach asynchronously after the receiver closes its socket.
    wait_for(
        || aoa::Port::available_bus(1).is_ok_and(|id| id == bus),
        "virtual Android port release",
    )?;
    println!("AVH-LAB Pioneer libaapsink through VHCI and WLAN passed AAP version exchange");
    println!("AVH-LAB packaged Android receiver confirmed handoff and released the virtual port");
    // Reuse the same port, then simulate disconnect before the first frame.
    // The previous session's teardown must never detach a new owner's port.
    let pending = aoa::Port::attach(1)?;
    if aoa::Port::available_bus(1).is_ok() {
        return Err("Virtual port still available during setup".into());
    }
    drop(pending);
    wait_for(
        || aoa::Port::available_bus(1).is_ok_and(|id| id == bus),
        "aborted Android port release",
    )?;
    println!("AVH-LAB Android port reused and released after early disconnect");
    Ok(())
}

fn exercise_wired_auth(controllers: &radios::Controllers) -> Result<()> {
    use std::os::{fd::OwnedFd, unix::net::UnixStream};
    require_guest()?;
    const BOARD: &str = "/tmp/avh-apple-guest.json";
    const STATUS: &str = "/tmp/avh-apple-guest.status";
    const BUS: &str = "/dev/i2c-3";
    if process::id() != 1 || Path::new(BUS).try_exists()? {
        return Err("Expected isolated guest without a physical accessory bus".into());
    }
    save(
        BOARD,
        r#"{"ssid":"AVH-Lab","channel":36,"transport":"existing_interface","interface":"wlan0",
        "carplay":"pioneer_wired"}"#,
    )?;
    // This boot's public descriptor fixture. No key, certificate or saved response.
    let mut record = [0u8; 266];
    record[..4].copy_from_slice(b"AVI1");
    for (i, field) in ["Guest", "Lab", "Test", "VM"].iter().enumerate() {
        let offset = 4 + 64 * i;
        record[offset..offset + field.len()].copy_from_slice(field.as_bytes());
    }
    record[260..].copy_from_slice(&[8, 1, 1, 2, 3, 4]);
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open("/run/avh-accessory")?
        .write_all(&record)?;
    let (socket, mut phone) = controllers.channel(bluetooth::CARPLAY)?;
    let mut receiver = Service(
        Command::new("./avh-receiver")
            .args(["carplay", BOARD])
            .env("AVH_WIRELESS_STATUS", STATUS)
            .stdin(Stdio::from(socket))
            .spawn()?,
    );
    iap_fixture::request_certificate(&mut phone)?;
    fs::remove_file("/run/avh-accessory")?;
    wait_for(
        || receiver.0.try_wait().is_ok_and(|s| s.is_some()),
        "missing chip rejection",
    )?;
    let status = fs::read_to_string(STATUS)?;
    if receiver.0.wait()?.success()
        || !status.contains("Pioneer authentication bus unavailable")
        || !status.contains(&format!("\"error\":{}", wireless::ERR_ACCESSORY))
    {
        return Err("Missing MFi hardware was not reported by the receiver".into());
    }
    let (socket, _phone) = controllers.channel(bluetooth::CARPLAY)?;
    let result = Command::new("./avh-receiver")
        .args(["carplay", BOARD])
        .env("AVH_WIRELESS_STATUS", STATUS)
        .stdin(Stdio::from(socket))
        .status()?;
    let status = fs::read_to_string(STATUS)?;
    if result.success()
        || !status.contains("Pioneer accessory identity unavailable")
        || !status.contains(&format!("\"error\":{}", wireless::ERR_IDENTITY))
    {
        return Err("Receiver accepted missing wired identity".into());
    }
    println!("AVH-LAB receiver loaded wired accessory fields and rejected missing identity");
    // Exclusive creation in the isolated VM only. A regular file supports
    // flock but cannot service an I2C ioctl, so the genuine 8.11 API must fail.
    let file = fs::File::create_new(BUS)?;
    let reject = |reason| -> Result<()> {
        let (mut socket, remote) = UnixStream::pair()?;
        socket.set_read_timeout(Some(Duration::from_secs(7)))?;
        let mut child = Service(
            Command::new("./avh-wired-mfi")
                .env_clear()
                .stdin(OwnedFd::from(remote))
                .spawn()?,
        );
        let mut result = [0; 3];
        socket.read_exact(&mut result)?;
        if result != [0, 0, reason] || child.0.wait()?.success() {
            return Err("Unexpected wired authentication result".into());
        }
        Ok(())
    };
    file.try_lock()?;
    reject(1)?;
    drop(file);
    reject(3)?;
    fs::remove_file(BUS)?;
    println!(
        "AVH-LAB wired CarPlay rejected absent bus, wired contention and stock certificate failure"
    );
    Ok(())
}

fn exercise_apple(ap: &mut AccessPoint, controllers: &radios::Controllers) -> Result<()> {
    let addr = ap.wait_link_local()?;
    let mut server = start_apple(addr)?;
    let (socket, peer) = controllers.channel(bluetooth::IAP2)?;
    let (mut bt, _relay) = serial::connect(socket)?;
    let mut proc = station(Client::Apple, peer)?;
    iap_fixture::settings(&mut bt, Some(ap.network.apple_configuration()))?;
    wait_for(
        || carplay::server_socket_state(&server, Client::Apple.port(), addr, true).unwrap_or(false),
        "Pioneer server ownership of the IPv6 control connection",
    )?;
    server.healthy()?;
    ap.healthy()?;
    save("/tmp/avh-apple-owned", "")?;
    println!("AVH-LAB Pioneer helper owned the listener and accepted IPv6 connection");
    if !proc.0.wait()?.success() {
        return Err("Station failed".into());
    }
    wait_for(
        || {
            carplay::server_socket_state(&server, Client::Apple.port(), addr, true)
                .is_ok_and(|live| !live)
        },
        "CarPlay control socket release",
    )?;
    server.healthy()?;
    println!("AVH-LAB iAP2 setup crossed the linked ARM SPP relay");
    check_apple_service()
}
fn test_panel() -> Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new().mode(0o700).create("/tmp/panel")?;
    let path = "/tmp/panel/control";
    let gateway = avh_state::connection::Gateway::new(false, true);
    let _control = gateway.listen(path.into())?;
    paneltest::configure()?;
    let mut panel = Command::new("./avh-panel");
    panel
        .arg("selftest")
        .env("AVH_CONTROL", path)
        .env("AVH_TEST_ADMISSION", "1");
    panel.arg("/dev/fb0");
    let r = panel.output()?;
    print!("{}", String::from_utf8_lossy(&r.stdout));
    if !r.status.success() || !String::from_utf8_lossy(&r.stdout).contains("changed and restored") {
        return Err(format!(
            "ARM panel test failed. {}",
            String::from_utf8_lossy(&r.stderr)
        )
        .into());
    }
    print!(
        "{}",
        run(
            "./avh-receiver",
            &["validate", "android-board.example.json"]
        )?
    );
    paneltest::touch()?;
    Ok(())
}
fn virtual_test() -> Result<()> {
    setup_guest()?;
    let release = fs::read_to_string("/proc/sys/kernel/osrelease")?;
    let release = release.trim();
    let preloaded = match release {
        "3.14.19" => false,
        "6.18.71-avh-lab"
            if fs::read_to_string("/proc/cmdline")?
                .split_ascii_whitespace()
                .any(|arg| arg == "avh_lts_wireless=1") =>
        {
            true
        }
        _ => return Err("Unknown guest kernel or missing radio setup".into()),
    };
    if !fs::read_to_string("/proc/mounts")?
        .lines()
        .any(|s| s.contains(" / squashfs ro,"))
    {
        return Err("Expected a read-only SquashFS guest".into());
    }
    println!("AVH-LAB booted from read-only SquashFS on {release}");
    test_panel()?;
    // The files inside this SquashFS were built against 3.14. On 6.18 the
    // matching initramfs has already loaded these before switching root.
    if !preloaded {
        for file in ["brcmutil.ko", "brcmfmac.ko", "usbip-core.ko", "vhci-hcd.ko"] {
            run("/sbin/insmod", &[file])?;
        }
    }
    let modules = fs::read_to_string("/proc/modules")?;
    if !["brcmfmac ", "brcmutil ", "usbip_core ", "vhci_hcd "]
        .iter()
        .all(|name| modules.lines().any(|s| s.starts_with(name)))
    {
        return Err("Could not verify module registration".into());
    }
    println!(
        "AVH-LAB Broadcom modules registered on upstream guest kernel, no SDIO device attached"
    );
    print!(
        "{}",
        run(fixture("radio-check").to_str().unwrap(), &["/sys"])?
    );
    println!(
        "AVH-LAB stock {}",
        run("/usr/sbin/wpa_supplicant", &["-v"])?
            .lines()
            .next()
            .unwrap_or("unknown")
    );
    let list = nl80211::listing()?;
    let capable = list
        .lines()
        .filter(|l| l.starts_with("chan 36 5180 ok "))
        .count();
    println!("AVH-LAB nl80211 found {capable} virtual radios supporting channel 36");
    if capable != 3 {
        return Err("Unexpected virtual band map".into());
    }
    let controllers = radios::Controllers::start()?;
    if preloaded && projection::requested()? {
        return projection::exercise(&controllers);
    }
    exercise_android(&controllers)?;
    exercise_wired_auth(&controllers)?;
    let mut ap = AccessPoint::start(SSID, handoff::CHANNEL)?;
    println!(
        "AVH-LAB receiver AP on {} MHz WPA2-PSK CCMP completed",
        ap.network.frequency()
    );
    let _discovery = discovery::advertise()?;
    println!("Guest mDNS responder opened its local socket");
    run("/sbin/ifconfig", &["lo", "127.0.0.1", "up"])?;
    exercise_apple(&mut ap, &controllers)?;
    println!("AVH-LAB setup-message and virtual network tests only. No phone sessions.");
    Ok(())
}
fn check_apple_service() -> Result<()> {
    let service = avh_receiver::bonjour::PublicService::resolve("CarPlay")?;
    if service.port != Client::Apple.port() {
        return Err("Local and wireless AirPlay port mismatch".into());
    }
    println!("AVH-LAB local DNS-SD port={} device_id_bytes={} public_key_bytes={} source_version_bytes={} complete={}",
        service.port,service.device_id.len(),service.public_key.len(),service.source_version.len(),service.complete());
    Ok(())
}
// Console writes reach the emulated PL011 asynchronously. Drain the tty
// before poweroff so the last result line and the kernel reboot message
// cannot be concatenated under load. Keep the host's exact marker checks.
fn drain_console() -> io::Result<()> {
    use std::io::IsTerminal;
    let mut output = io::stdout().lock();
    output.flush()?;
    if output.is_terminal() {
        loop {
            // SAFETY: stdout is a live terminal descriptor. No user buffer
            // is passed to the driver and nobody can close it under the lock.
            if unsafe { libc::tcdrain(libc::STDOUT_FILENO) } == 0 {
                break;
            }
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    if process::id() != 1 {
        if env::args().nth(1).as_deref() == Some("startup-client") {
            return boot::check();
        }
        for mode in [Client::Apple, Client::Android] {
            if env::args().nth(1).as_deref() == Some(mode.name()) {
                return client(mode);
            }
        }
        println!("In-guest test executable. Use the workbench VM command.");
        return Ok(());
    }
    println!("AVH-LAB entering isolated wireless tests");
    match virtual_test() {
        Ok(()) => println!("AVH-LAB PASS"),
        Err(e) => {
            println!("AVH-LAB FAIL {e}");
            for log in ["wlan1", "wlan2", "mdns"] {
                if let Ok(data) = fs::read_to_string(format!("/tmp/{log}.log")) {
                    for line in data.lines().rev().take(7) {
                        if !line.to_ascii_lowercase().contains("psk=") {
                            println!("{line}")
                        }
                    }
                }
            }
        }
    }
    if Path::new("/sbin/poweroff").is_file() {
        let _ = drain_console();
        let _ = run("/sbin/poweroff", &["-f"]);
    }
    loop {
        thread::park()
    }
}
