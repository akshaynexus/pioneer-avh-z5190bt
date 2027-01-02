//! iAP2 link and CarPlay handoff to an existing AirPlay receiver.
//! Authentication is delegated to a real, provisioned accessory coprocessor.
//! No software identity, fallback success, network signing service or stored
//! phone credentials are supplied.
use super::{
    aoa::{ready, wait},
    bonjour::{PioneerServer, PublicService},
    require,
    wifi::{self, AccessPoint, Network},
    Result,
};
use iap2_mfi::{AuthCoprocessor, I2cCoprocessor};
use livi_setup_codecs::{
    frame_header,
    link::{Event, LinkConfig, LinkEngine, LinkPacketHeader, CONTROL_SESSION_ID},
    messages::{authentication::*, car_play::*, identification::*, wifi::*},
    CsmMessage,
};
use std::{
    fs,
    io::{self, Read, Write},
    net::Ipv6Addr,
    os::fd::AsRawFd,
    time::{Duration, Instant},
};

/// Explicit protocol selection. An incomplete modern service never triggers
/// a fallback. Both paths use the accessory's actual identity and MFi chip.
pub enum Handoff {
    Invitation(PublicService),
    PioneerBonjour { peer: [u8; 6] },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Authentication {
    Dedicated(u32),
    PioneerWired,
}
impl Handoff {
    fn port(&self) -> u16 {
        match self {
            Self::Invitation(s) => s.port,
            Self::PioneerBonjour { .. } => 7000,
        }
    }
}
pub struct Endpoint {
    pub name: String,
    pub model: String,
    pub manufacturer: String,
    pub serial: String,
    pub hardware: String,
    pub firmware: String,
    pub bt_mac: [u8; 6],
    pub handoff: Handoff,
}
impl Endpoint {
    pub fn validate(&self) -> Result<()> {
        require(
            self.bt_mac != [0; 6] && self.bt_mac != [255; 6],
            "Invalid Bluetooth address",
        )?;
        for field in [
            &self.name,
            &self.model,
            &self.manufacturer,
            &self.serial,
            &self.hardware,
            &self.firmware,
        ] {
            require(
                !field.is_empty() && field.len() <= 128 && field.chars().all(|c| !c.is_control()),
                "Invalid or missing accessory metadata",
            )?;
        }
        match &self.handoff {
            Handoff::Invitation(s) => require(
                s.complete() && s.port > 0,
                "Incomplete local service announcement",
            )?,
            Handoff::PioneerBonjour { peer } => require(
                *peer != self.bt_mac && *peer != [0; 6] && *peer != [255; 6],
                "Invalid Bluetooth controller address",
            )?,
        }
        Ok(())
    }
    fn identify(&self, ap: &Network) -> Vec<u8> {
        let ids = |list: &[u16]| list.iter().flat_map(|id| id.to_be_bytes()).collect();
        IdentificationInformation {
            name: self.name.clone(),
            model_identifier: self.model.clone(),
            manufacturer: self.manufacturer.clone(),
            serial_number: self.serial.clone(),
            firmware_version: self.firmware.clone(),
            hardware_version: self.hardware.clone(),
            messages_sent_by_accessory: ids(match self.handoff {
                Handoff::Invitation(_) => &[0x5703, 0x4301],
                Handoff::PioneerBonjour { .. } => &[0x5703],
            }),
            messages_received_from_accessory: ids(match self.handoff {
                Handoff::Invitation(_) => &[0x4e0d, 0x4e0e, 0x5702, 0x4300],
                Handoff::PioneerBonjour { .. } => &[0x4e0d, 0x4e0e, 0x5702],
            }),
            power_providing_capability: PowerProvidingCapability::None,
            maximum_current_drawn_from_device: 0,
            supported_external_accessory_protocol: vec![],
            app_match_team_id: None,
            current_language: "en".into(),
            supported_language: vec!["en".into()],
            serial_transport_component: vec![],
            usb_device_transport_component: vec![],
            usb_host_transport_component: vec![],
            bluetooth_transport_component: vec![BluetoothTransportComponent {
                id: 0,
                name: "Bluetooth".into(),
                supports_iap2_connection: true,
                bluetooth_transport_mac: self.bt_mac.to_vec(),
            }],
            vehicle_information_component: None,
            vehicle_status_component: None,
            location_information_component: None,
            wireless_car_play_transport_component: Some(WirelessCarPlayTransportComponent {
                id: 1,
                name: ap.ssid.clone(),
                supports_iap2_connection: true,
                supports_car_play: true,
            }),
            route_guidance_display_component: vec![],
        }
        .encode()
    }
    fn invitation(service: &PublicService, ap: &Network, addr: Ipv6Addr) -> Vec<u8> {
        CarPlayStartSession {
            wired_attributes: None,
            wireless_attributes: Some(CarPlayStartSessionWirelessAttributes {
                wifi_ssid: Some(ap.ssid.clone()),
                passphrase: Some(ap.key.clone()),
                channel: Some(ap.channel),
                ip_address: vec![addr.to_string()],
                security_type: Some(SecurityType::WpaWpa2 as u8),
            }),
            port: Some(u32::from(service.port)),
            device_identifier: Some(service.device_id.clone()),
            public_key: Some(service.public_key.clone()),
            source_version: Some(service.source_version.clone()),
        }
        .encode()
    }
}

/// Pioneer may keep usb0 after the cable is gone, and reading the link state
/// fails while the device is down. Only a live link is a wired session.
fn wired_link(carrier: &str) -> bool {
    fs::read(carrier).is_ok_and(|state| state.first() == Some(&b'1'))
}

/// Only accept a local IPv6 listener, not an address in a settings file.
/// Check for a live connection separately from an invitation or TCP listener.
pub fn socket_state(port: u16, address: Ipv6Addr, established: bool) -> Result<bool> {
    let table = fs::read_to_string("/proc/net/tcp6")?;
    Ok(has_socket(&table, port, address, established))
}
fn has_socket(table: &str, port: u16, address: Ipv6Addr, established: bool) -> bool {
    table.lines().any(|s| {
        let mut f = s.split_ascii_whitespace().skip(1);
        let Some((ip, p)) = f.next().and_then(|s| s.split_once(':')) else {
            return false;
        };
        if u16::from_str_radix(p, 16) != Ok(port) || ip.len() != 32 || !ip.is_ascii() {
            return false;
        }
        let mut octets = [0; 16];
        for i in 0..4 {
            let Ok(word) = u32::from_str_radix(&ip[i * 8..][..8], 16) else {
                return false;
            };
            octets[i * 4..][..4].copy_from_slice(&word.to_ne_bytes());
        }
        let addr = Ipv6Addr::from(octets);
        (addr == address || (!established && addr.is_unspecified()))
            && f.nth(1) == Some(if established { "01" } else { "0A" })
    })
}

fn owned_socket(
    table: &str,
    port: u16,
    address: Ipv6Addr,
    established: bool,
    owns: impl Fn(u64) -> Result<bool>,
) -> Result<bool> {
    for row in table
        .lines()
        .filter(|row| has_socket(row, port, address, established))
    {
        let inode = row
            .split_ascii_whitespace()
            .nth(9)
            .and_then(|v| v.parse::<u64>().ok());
        if let Some(id) = inode.filter(|&id| id != 0) {
            if owns(id)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// The listener and its accepted connection must belong to the same
/// provisioned helper. A wired session can use this port at the same time.
pub fn server_socket_state(
    server: &PioneerServer,
    port: u16,
    address: Ipv6Addr,
    established: bool,
) -> Result<bool> {
    owned_socket(
        &fs::read_to_string("/proc/net/tcp6")?,
        port,
        address,
        established,
        |id| server.owns(id),
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Identity {
    #[default]
    Unknown,
    Sent,
    Accepted,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Proof {
    #[default]
    None,
    Certificate,
    Answered,
    Accepted,
}
/// The phone chooses whether it identifies or authenticates the accessory
/// first. Neither replaces the other: network details wait for both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Phase {
    identity: Identity,
    proof: Proof,
    invited: bool,
}
impl Phase {
    fn authenticated(&self) -> bool {
        self.identity == Identity::Accepted && self.proof == Proof::Accepted
    }
}

/// Parameter numbers in a rejection, each a field of IdentificationInformation.
fn rejected_fields(frame: &[u8]) -> String {
    let mut fields = Vec::new();
    let mut rest = frame.get(6..).unwrap_or_default();
    while let [a, b, c, d, ..] = *rest {
        let len = usize::from(u16::from_be_bytes([a, b]));
        if len < 4 || len > rest.len() {
            break;
        }
        fields.push(u16::from_be_bytes([c, d]).to_string());
        rest = &rest[len..];
    }
    fields.join(", ")
}

fn respond(
    frame: &[u8],
    phase: &mut Phase,
    device: &Endpoint,
    net: &Network,
    addr: Ipv6Addr,
    auth: &mut dyn AuthCoprocessor,
) -> Result<Option<Vec<u8>>> {
    let (kind, _) = frame_header(frame)?;
    let answer = match kind {
        StartIdentification::MSG_ID if phase.identity != Identity::Accepted => {
            StartIdentification::decode(frame)?;
            phase.identity = Identity::Sent;
            device.identify(net)
        }
        IdentificationAccepted::MSG_ID if phase.identity == Identity::Sent => {
            IdentificationAccepted::decode(frame)?;
            phase.identity = Identity::Accepted;
            return Ok(None);
        }
        IdentificationRejected::MSG_ID => {
            return Err(format!(
                "iPhone declined accessory identification (fields {})",
                rejected_fields(frame)
            )
            .into())
        }
        RequestAuthenticationCertificate::MSG_ID
            if matches!(phase.proof, Proof::None | Proof::Certificate) =>
        {
            RequestAuthenticationCertificate::decode(frame)?;
            let certificate = auth.read_certificate()?;
            require(
                !certificate.is_empty() && certificate.len() <= 8192,
                "Accessory certificate unavailable",
            )?;
            phase.proof = Proof::Certificate;
            AuthenticationCertificate { certificate }.encode()
        }
        RequestAuthenticationChallengeResponse::MSG_ID if phase.proof == Proof::Certificate => {
            let req = RequestAuthenticationChallengeResponse::decode(frame)?;
            require(
                !req.challenge.is_empty() && req.challenge.len() <= iap2_mfi::CHALLENGE_MAX,
                "Invalid iAP2 challenge",
            )?;
            let response = auth.generate_challenge_response(&req.challenge)?;
            require(
                !response.is_empty() && response.len() <= 2048,
                "Accessory authorization failed",
            )?;
            phase.proof = Proof::Answered;
            AuthenticationResponse { response }.encode()
        }
        AuthenticationSucceeded::MSG_ID if phase.proof == Proof::Answered => {
            AuthenticationSucceeded::decode(frame)?;
            phase.proof = Proof::Accepted;
            return Ok(None);
        }
        AuthenticationFailed::MSG_ID => {
            AuthenticationFailed::decode(frame)?;
            return Err(iap2_mfi::MfiError::AuthFailed { error_code: None }.into());
        }
        RequestAccessoryWiFiConfigurationInformation::MSG_ID if phase.authenticated() => {
            RequestAccessoryWiFiConfigurationInformation::decode(frame)?;
            if matches!(device.handoff, Handoff::PioneerBonjour { .. }) {
                phase.invited = true;
            }
            net.apple_configuration()
        }
        CarPlayAvailability::MSG_ID if phase.authenticated() => {
            let offer = CarPlayAvailability::decode(frame)?;
            let enabled = offer.wireless_attributes.and_then(|w| w.available);
            require(
                enabled == Some(true),
                "iPhone did not offer wireless CarPlay",
            )?;
            let Handoff::Invitation(service) = &device.handoff else {
                return Ok(None);
            };
            require(
                socket_state(service.port, addr, false)?,
                "Local AirPlay service stopped",
            )?;
            phase.invited = true;
            Endpoint::invitation(service, net, addr)
        }
        WirelessCarPlayUpdate::MSG_ID if phase.authenticated() => {
            require(
                WirelessCarPlayUpdate::decode(frame)?.status == WirelessCarPlayStatus::Available,
                "Wireless CarPlay unavailable",
            )?;
            return Ok(None);
        }
        DeviceTransportIdentifierNotification::MSG_ID => return Ok(None),
        0x1d00..=0x1d03 | 0xaa00..=0xaa05 | 0x5702 | 0x4300 | 0x4e0d => {
            return Err("Out-of-sequence iAP2 message".into())
        }
        _ => return Ok(None),
    };
    Ok(Some(answer))
}

#[derive(Default)]
struct Frames(Vec<u8>);
impl Frames {
    fn push(&mut self, data: &[u8]) -> Result<()> {
        require(
            self.0.len() + data.len() <= 131070,
            "Control frame buffer full",
        )?;
        self.0.extend(data);
        Ok(())
    }
    fn next(&mut self) -> Result<Option<Vec<u8>>> {
        if self.0.len() < 6 {
            return Ok(None);
        }
        let len = u16::from_be_bytes([self.0[2], self.0[3]]) as usize;
        require(
            self.0[..2] == [0x40, 0x40] && len >= 6,
            "Invalid control header",
        )?;
        if self.0.len() < len {
            return Ok(None);
        }
        Ok(Some(self.0.drain(..len).collect()))
    }
}

/// The Bluetooth bootstrap can disappear while the phone switches to Wi-Fi.
/// LinkEngine::send can queue data behind the peer's ACK window, so the
/// protocol phase alone cannot tell us if the handoff reached RFCOMM.
struct Bootstrap {
    open: bool,
    sent: bool,
    expected: u16,
}

impl Bootstrap {
    fn new(handoff: &Handoff) -> Self {
        Self {
            open: true,
            sent: false,
            expected: match handoff {
                Handoff::PioneerBonjour { .. } => AccessoryWiFiConfigurationInformation::MSG_ID,
                Handoff::Invitation(_) => CarPlayStartSession::MSG_ID,
            },
        }
    }

    fn offer_in(&self, mut output: &[u8]) -> bool {
        // Inspect only the already framed outbound control message ID. Link
        // output may contain ACKs or retransmissions before the actual offer.
        while let Some(header) = output.first_chunk::<9>().and_then(LinkPacketHeader::parse) {
            let len = usize::from(header.length);
            if len < 9 || len > output.len() {
                break;
            }
            if header.session_id == CONTROL_SESSION_ID
                && len >= 16
                && frame_header(&output[9..len - 1]).is_ok_and(|(kind, _)| kind == self.expected)
            {
                return true;
            }
            output = &output[len..];
        }
        false
    }

    fn disconnected(&self, error: &io::Error) -> bool {
        self.sent
            && matches!(
                error.kind(),
                io::ErrorKind::ConnectionReset
                    | io::ErrorKind::ConnectionAborted
                    | io::ErrorKind::NotConnected
                    | io::ErrorKind::BrokenPipe
            )
    }

    fn send(&mut self, bt: &mut impl Write, output: &[u8], invited: bool) -> io::Result<()> {
        match bt.write_all(output) {
            Ok(()) => {
                if !self.sent && invited {
                    self.sent = self.offer_in(output);
                }
            }
            Err(e) if self.disconnected(&e) => self.open = false,
            Err(e) => return Err(e),
        }
        Ok(())
    }

    fn receive(&mut self, bt: &mut impl Read, buf: &mut [u8]) -> io::Result<usize> {
        match bt.read(buf) {
            Ok(0) => self.open = false,
            Ok(n) => return Ok(n),
            Err(e) if self.disconnected(&e) => self.open = false,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => (),
            Err(e) => return Err(e),
        }
        Ok(0)
    }
}

/// The RFCOMM channel can close after Wi-Fi handoff. Keep the AP up until the
/// actual receiver connection closes. A TCP connection alone does not imply
/// successful CarPlay projection.
pub fn run<B: Read + Write + AsRawFd>(
    ap: &mut AccessPoint,
    bt: &mut B,
    device: &Endpoint,
    authentication: Authentication,
    connected: impl FnMut(),
) -> Result<()> {
    run_with_media(ap, bt, device, authentication, connected, None)
}

/// An owned receiver may accept the invited phone only once the authenticated
/// Bluetooth handoff has actually been written. Its callback reports a
/// presented frame. External receivers retain the legacy TCP observation.
pub fn run_with_media<B: Read + Write + AsRawFd>(
    ap: &mut AccessPoint,
    bt: &mut B,
    device: &Endpoint,
    authentication: Authentication,
    mut connected: impl FnMut(),
    mut media: Option<&mut dyn FnMut() -> Result<bool>>,
) -> Result<()> {
    device.validate()?;
    require(
        media.is_none() || matches!(device.handoff, Handoff::Invitation(_)),
        "A local receiver requires an explicit invitation",
    )?;
    let addr = wifi::link_local(ap.interface())?;
    let port = device.handoff.port();
    let existing = socket_state(port, addr, false)?;
    require(
        !socket_state(port, addr, true)?,
        "A CarPlay connection is already open on this interface",
    )?;
    match device.handoff {
        Handoff::Invitation(_) => require(existing, "Start the authorized AirPlay receiver first")?,
        Handoff::PioneerBonjour { .. } => require(
            !existing,
            "A different CarPlay media runtime is already listening",
        )?,
    }
    let mut controller = None;
    let mut pending_network = None;
    let mut listening = false;
    // The wired path delegates to CoreUtils only when the phone asks for proof.
    // Keep the dedicated-bus integration separate. Never probe the shared bus.
    let mut hardware: Box<dyn AuthCoprocessor> = match authentication {
        Authentication::PioneerWired => Box::new(crate::wired_mfi::Wired::default()),
        Authentication::Dedicated(bus) => Box::new(I2cCoprocessor::open(bus, -1)?),
    };
    let mut link = LinkEngine::new(LinkConfig {
        max_outgoing: 4,
        control_version: 2,
        ..LinkConfig::default()
    });
    let now = Instant::now();
    let ticks = || now.elapsed().as_millis() as u64;
    link.start(false, ticks());
    let mut phase = Phase::default();
    let mut frames = Frames::default();
    let mut data = [0u8; 4096];
    let mut bootstrap = Bootstrap::new(&device.handoff);
    let mut last_check = 0u64;
    let mut last_connection = None;
    loop {
        // A cable may arrive between authentication and the media handoff,
        // or after the Bluetooth channel has closed. Leave the USB owner alone.
        if authentication == Authentication::PioneerWired
            && (wired_link("/sys/class/net/usb0/carrier")
                || std::path::Path::new("/tmp/avh-bypass").try_exists()?)
        {
            return Err(iap2_mfi::MfiError::Io("Wired CarPlay or bypass active".into()).into());
        }
        if bootstrap.open {
            link.advance_time(ticks());
            while let Some(event) = link.poll_event() {
                match event {
                    Event::Control(bytes) => {
                        frames.push(&bytes)?;
                        while let Some(msg) = frames.next()? {
                            if let Some(response) = respond(
                                &msg,
                                &mut phase,
                                device,
                                &ap.network,
                                addr,
                                hardware.as_mut(),
                            )? {
                                if let Handoff::PioneerBonjour { peer } = device.handoff {
                                    // Only the authenticated Wi-Fi request transitions us to
                                    // Invited. Launch before issuing the ephemeral network data.
                                    if phase.invited && controller.is_none() {
                                        controller =
                                            Some(PioneerServer::launch_on(peer, ap.interface())?);
                                    }
                                    // A successful spawn does not establish that the stock
                                    // runtime could bind the AP. Continue servicing iAP2 ACKs
                                    // while withholding settings until it owns the listener.
                                    if phase.invited && !listening {
                                        pending_network = Some(response);
                                        continue;
                                    }
                                }
                                link.send(CONTROL_SESSION_ID, response, ticks());
                            }
                        }
                    }
                    Event::Dead { .. } => {
                        bootstrap.open = false;
                        break;
                    }
                    _ => (),
                }
            }
            if bootstrap.open {
                bootstrap.send(bt, &link.take_output(), phase.invited)?;
            }
        }
        require(
            bootstrap.open || bootstrap.sent,
            "iAP2 disconnected before handoff",
        )?;
        let t = ticks();
        if t >= last_check + 500 {
            ap.healthy()?;
            let live = if let Some(server) = controller.as_mut() {
                server.healthy()?;
                if let Some(response) = pending_network.take() {
                    listening = server_socket_state(server, port, addr, false)?;
                    if listening {
                        link.send(CONTROL_SESSION_ID, response, ticks());
                        bootstrap.send(bt, &link.take_output(), phase.invited)?;
                    } else {
                        pending_network = Some(response);
                    }
                    false
                } else {
                    bootstrap.sent && listening && server_socket_state(server, port, addr, true)?
                }
            } else if let Some(pump) = media.as_mut() {
                bootstrap.sent && pump()?
            } else {
                bootstrap.sent && socket_state(port, addr, true)?
            };
            if live {
                if last_connection.is_none() {
                    connected();
                    println!("CarPlay transport connected");
                }
                last_connection = Some(t);
            }
            if last_connection.is_some_and(|v| t > v + 4000) {
                return Ok(());
            }
            last_check = t;
        }
        require(
            last_connection.is_some() || now.elapsed() < Duration::from_secs(90),
            "CarPlay session did not connect",
        )?;
        let ms = link
            .next_deadline()
            .map_or(500, |v| v.saturating_sub(t).min(500)) as i32;
        let mut fd = [ready(
            if bootstrap.open { bt.as_raw_fd() } else { -1 },
            libc::POLLIN,
        )];
        if wait(&mut fd, if bootstrap.open { ms } else { 500 })? {
            let n = bootstrap.receive(bt, &mut data)?;
            if n != 0 {
                link.feed(&data[..n], ticks());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn links() -> (LinkEngine, LinkEngine) {
        let link = || {
            LinkEngine::new(LinkConfig {
                max_outgoing: 1,
                control_version: 2,
                ..LinkConfig::default()
            })
        };
        let (mut a, mut b) = (link(), link());
        a.start(false, 0);
        b.start(false, 0);
        for _ in 0..3 {
            let (left, right) = (a.take_output(), b.take_output());
            a.feed(&right, 0);
            b.feed(&left, 0);
        }
        assert!(a.writable() && b.writable());
        (a, b)
    }

    #[test]
    fn queued_handoff_waits_for_the_actual_packet_and_complete_write() {
        let mut bt = Bootstrap::new(&Handoff::PioneerBonjour { peer: [1; 6] });
        let (mut radio, mut phone) = links();
        let offer = AccessoryWiFiConfigurationInformation {
            ssid: Some("Test".into()),
            passphrase: None,
            channel: 36,
            security_type: SecurityType::WpaWpa2,
        }
        .encode();
        // Fill the peer's ACK window, leaving the offer queued.
        for _ in 0..2 {
            radio.send(CONTROL_SESSION_ID, StartIdentification {}.encode(), 0);
        }
        radio.send(CONTROL_SESSION_ID, offer, 0);
        assert!(!radio.writable());
        let mut wire = Vec::new();
        bt.send(&mut wire, &radio.take_output(), true).unwrap();
        assert!(!bt.sent);
        phone.feed(&wire, 0);
        phone.advance_time(600);
        radio.feed(&phone.take_output(), 600);
        let packet = radio.take_output();
        assert!(bt.offer_in(&packet));
        let mut short = vec![0; packet.len() - 1];
        assert!(bt.send(&mut short.as_mut_slice(), &packet, true).is_err());
        assert!(!bt.sent);
        bt.send(&mut io::sink(), &packet, true).unwrap();
        assert!(bt.sent);
    }

    #[test]
    fn only_the_selected_handoff_may_outlive_its_bluetooth_connection() {
        use std::os::unix::net::UnixStream;
        let mut bootstrap = Bootstrap::new(&Handoff::Invitation(PublicService {
            port: 7000,
            device_id: String::new(),
            public_key: String::new(),
            source_version: String::new(),
        }));
        let (mut radio, _) = links();
        let (mut channel, peer) = UnixStream::pair().unwrap();
        radio.send(
            CONTROL_SESSION_ID,
            AccessoryWiFiConfigurationInformation {
                ssid: None,
                passphrase: None,
                channel: 36,
                security_type: SecurityType::WpaWpa2,
            }
            .encode(),
            0,
        );
        bootstrap
            .send(&mut channel, &radio.take_output(), true)
            .unwrap();
        assert!(!bootstrap.sent);
        radio.send(
            CONTROL_SESSION_ID,
            CarPlayStartSession {
                wired_attributes: None,
                wireless_attributes: None,
                port: Some(7000),
                device_identifier: None,
                public_key: None,
                source_version: None,
            }
            .encode(),
            0,
        );
        let packet = radio.take_output();
        bootstrap.send(&mut channel, &packet, false).unwrap();
        assert!(!bootstrap.sent);
        bootstrap.send(&mut channel, &packet, true).unwrap();
        assert!(bootstrap.sent);
        drop(peer);
        bootstrap.send(&mut channel, b"late ACK", true).unwrap();
        assert!(!bootstrap.open);
        let mut early = Bootstrap::new(&Handoff::PioneerBonjour { peer: [1; 6] });
        assert!(early.send(&mut channel, &packet, true).is_err());
    }

    #[test]
    fn post_handoff_reset_retires_only_the_bluetooth_transport() {
        struct Reset(io::ErrorKind);
        impl Read for Reset {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(self.0.into())
            }
        }
        let mut bt = Bootstrap::new(&Handoff::PioneerBonjour { peer: [1; 6] });
        let mut reset = Reset(io::ErrorKind::ConnectionReset);
        assert!(bt.receive(&mut reset, &mut [0]).is_err());
        bt.sent = true;
        assert!(bt
            .receive(&mut Reset(io::ErrorKind::InvalidInput), &mut [0])
            .is_err());
        assert!(bt.open);
        assert_eq!(bt.receive(&mut reset, &mut [0]).unwrap(), 0);
        assert!(!bt.open);
    }

    #[test]
    fn no_wifi_or_invitations_before_hardware_authorization() {
        let device = Endpoint {
            name: "Test".into(),
            model: "Lab".into(),
            manufacturer: "Lab".into(),
            serial: "test".into(),
            hardware: "test".into(),
            firmware: "test".into(),
            bt_mac: [2, 1, 1, 1, 1, 1],
            handoff: Handoff::Invitation(PublicService {
                device_id: String::new(),
                source_version: String::new(),
                public_key: String::new(),
                port: 7000,
            }),
        };
        assert!(device.validate().is_err());
        let net = Network {
            ssid: "Isolated".into(),
            channel: 36,
            bssid: "02:00:00:00:00:01".into(),
            key: "Test only".into(),
        };
        let addr = "fe80::1".parse::<Ipv6Addr>().unwrap();
        let mut auth = iap2_mfi::NoCoprocessor;
        let mut phase = Phase::default();
        let mut feed = |frame: Vec<u8>| respond(&frame, &mut phase, &device, &net, addr, &mut auth);
        assert!(feed(RequestAccessoryWiFiConfigurationInformation {}.encode()).is_err());
        assert!(feed(AuthenticationSucceeded {}.encode()).is_err());
        let identity = feed(StartIdentification {}.encode()).unwrap().unwrap();
        assert!(IdentificationInformation::decode(&identity).is_ok());
        assert!(feed(IdentificationAccepted {}.encode()).unwrap().is_none());
        assert!(feed(RequestAuthenticationCertificate {}.encode()).is_err());
        assert!(feed(RequestAccessoryWiFiConfigurationInformation {}.encode()).is_err());
        assert!(feed(
            CarPlayAvailability {
                wired_attributes: None,
                wireless_attributes: Some(CarPlayAvailabilityWirelessAttributes {
                    available: Some(true),
                    bluetooth_transport_identifier: None
                })
            }
            .encode()
        )
        .is_err());
        assert!(!phase.authenticated());
    }
    #[test]
    fn an_idle_wired_interface_does_not_block_wireless() {
        let path = std::env::temp_dir().join(format!("avh-carrier-{}", std::process::id()));
        let file = path.to_str().unwrap();
        assert!(!wired_link(file));
        for (state, live) in [("0\n", false), ("1\n", true), ("", false)] {
            fs::write(&path, state).unwrap();
            assert_eq!(wired_link(file), live);
        }
        fs::remove_file(&path).unwrap();
    }
    #[test]
    fn rejection_names_the_declined_fields() {
        let frame = [0x40, 0x40, 0, 14, 0x1d, 3, 0, 4, 0, 6, 0, 4, 0, 24];
        assert_eq!(rejected_fields(&frame), "6, 24");
        assert_eq!(rejected_fields(&frame[..11]), "6");
        assert_eq!(rejected_fields(&[]), "");
    }
    #[test]
    fn network_details_wait_for_phone_confirmation_after_the_hardware_reply() {
        for identify_first in [true, false] {
            both_proofs_in_order(identify_first);
        }
    }
    fn both_proofs_in_order(identify_first: bool) {
        // Test the control message order with opaque, non-credential bytes.
        // This fixture isn't available to the receiver or the Linux VM.
        struct TestChip;
        impl AuthCoprocessor for TestChip {
            fn protocol_major(&mut self) -> std::result::Result<u8, iap2_mfi::MfiError> {
                unreachable!()
            }
            fn read_certificate(&mut self) -> std::result::Result<Vec<u8>, iap2_mfi::MfiError> {
                Ok(vec![1, 2])
            }
            fn generate_challenge_response(
                &mut self,
                input: &[u8],
            ) -> std::result::Result<Vec<u8>, iap2_mfi::MfiError> {
                assert_eq!(input, &[42; 20]);
                Ok(vec![3, 4])
            }
        }
        let device = Endpoint {
            name: "Receiver".into(),
            model: "Lab".into(),
            manufacturer: "Test".into(),
            serial: "VM".into(),
            hardware: "1".into(),
            firmware: "1".into(),
            bt_mac: [2, 1, 1, 1, 1, 1],
            handoff: Handoff::PioneerBonjour {
                peer: [2, 1, 1, 1, 1, 2],
            },
        };
        let net = Network {
            ssid: "Lab".into(),
            channel: 36,
            bssid: "02:00:00:00:00:01".into(),
            key: "Test only".into(),
        };
        let mut phase = Phase::default();
        let mut feed = |msg: Vec<u8>| {
            respond(
                &msg,
                &mut phase,
                &device,
                &net,
                "fe80::1".parse().unwrap(),
                &mut TestChip,
            )
        };
        let request = RequestAccessoryWiFiConfigurationInformation {}.encode();
        let identify = [
            StartIdentification {}.encode(),
            IdentificationAccepted {}.encode(),
        ];
        if identify_first {
            for msg in &identify {
                feed(msg.clone()).unwrap();
            }
        }
        let cert = feed(RequestAuthenticationCertificate {}.encode())
            .unwrap()
            .unwrap();
        assert_eq!(
            AuthenticationCertificate::decode(&cert)
                .unwrap()
                .certificate,
            [1, 2]
        );
        assert!(feed(request.clone()).is_err());
        let challenge = RequestAuthenticationChallengeResponse {
            challenge: vec![42; 20],
        }
        .encode();
        let response = feed(challenge.clone()).unwrap().unwrap();
        assert_eq!(
            AuthenticationResponse::decode(&response).unwrap().response,
            [3, 4]
        );
        assert!(feed(challenge).is_err());
        assert!(feed(request.clone()).is_err());
        feed(AuthenticationSucceeded {}.encode()).unwrap();
        if !identify_first {
            assert!(feed(request.clone()).is_err());
            for msg in identify {
                feed(msg).unwrap();
            }
        }
        assert_eq!(feed(request).unwrap().unwrap(), net.apple_configuration());
        assert!(phase.authenticated() && phase.invited);
    }
    #[test]
    fn fragments_and_pipelining() {
        let a = StartIdentification {}.encode();
        let b = IdentificationAccepted {}.encode();
        for i in 0..a.len() {
            let mut f = Frames::default();
            f.push(&a[..i]).unwrap();
            assert!(f.next().unwrap().is_none());
            f.push(&a[i..]).unwrap();
            f.push(&b).unwrap();
            assert_eq!(f.next().unwrap(), Some(a.clone()));
            assert_eq!(f.next().unwrap(), Some(b.clone()));
            assert!(f.next().unwrap().is_none());
        }
        let mut f = Frames::default();
        f.push(b"@@\0\x05\0\0").unwrap();
        assert!(f.next().is_err());
    }
    #[test]
    fn only_active_ipv6_transport_counts() {
        let addr = "fe80::1".parse::<Ipv6Addr>().unwrap();
        let network = addr
            .octets()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|v| format!("{:08X}", u32::from_ne_bytes(*v)))
            .collect::<String>();
        let table = format!("0: {:032X}:1B58 peer 0A\n1: {network}:1B58 peer 01\n", 0);
        assert!(has_socket(&table, 7000, addr, false));
        assert!(has_socket(&table, 7000, addr, true));
        assert!(!has_socket(&table, 7001, addr, true));
        assert!(!has_socket(&table, 7000, "fe80::2".parse().unwrap(), true));
        let sockets = format!(
            "0: {:032X}:1B58 peer 0A q timer rt uid t 17\n1: {network}:1B58 peer 01 q timer rt uid t 23\n",
            0
        );
        assert!(owned_socket(&sockets, 7000, addr, false, |id| Ok(id == 17)).unwrap());
        assert!(!owned_socket(&sockets, 7000, addr, true, |id| Ok(id == 17)).unwrap());
        assert!(owned_socket(&sockets, 7000, addr, true, |id| Ok(id == 23)).unwrap());
        assert!(!owned_socket(&sockets, 7000, addr, false, |id| Ok(id == 23)).unwrap());
    }
}
