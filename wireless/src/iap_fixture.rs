//! Closed VExpress guest. Exercise rejection via the production receiver, then
//! test network setup separately. No certificate or auth response is emulated.
use super::{require_guest, Result};
use avh_receiver::aoa::{ready, wait};
use livi_setup_codecs::{
    link::{Event, LinkConfig, LinkEngine, CONTROL_SESSION_ID},
    messages::wifi::{
        AccessoryWiFiConfigurationInformation as Info,
        RequestAccessoryWiFiConfigurationInformation as Request,
    },
    CsmMessage,
};
use std::{
    fs::File,
    io::{Read, Write},
    os::fd::AsRawFd,
    time::{Duration, Instant},
};

/// Stop at the first certificate request. A guest without the receiver chip
/// must never return a certificate or the wireless network details.
pub fn request_certificate(bt: &mut File) -> Result<()> {
    use livi_setup_codecs::messages::{
        authentication::RequestAuthenticationCertificate,
        identification::{IdentificationAccepted, IdentificationInformation, StartIdentification},
    };
    require_guest()?;
    let mut link = LinkEngine::new(LinkConfig {
        max_outgoing: 4,
        control_version: 2,
        ..Default::default()
    });
    let clock = Instant::now();
    let ticks = || clock.elapsed().as_millis() as u64;
    link.start(false, ticks());
    let mut started = false;
    let mut requested = false;
    while clock.elapsed() < Duration::from_secs(16) {
        link.advance_time(ticks());
        while let Some(event) = link.poll_event() {
            match event {
                Event::Writable(true) if !started => {
                    link.send(CONTROL_SESSION_ID, StartIdentification {}.encode(), ticks());
                    started = true;
                }
                Event::Control(frame) if started && !requested => {
                    let info = IdentificationInformation::decode(&frame)?;
                    if info.wireless_car_play_transport_component.is_none()
                        || info.name != "Guest"
                        || info.model_identifier != "Lab"
                        || info.manufacturer != "Test"
                        || info.serial_number != "VM"
                        || info.firmware_version != "8.1.1"
                        || info.hardware_version != "2.3.4"
                    {
                        return Err("Incorrect wireless iAP2 identification".into());
                    }
                    link.send(
                        CONTROL_SESSION_ID,
                        IdentificationAccepted {}.encode(),
                        ticks(),
                    );
                    link.send(
                        CONTROL_SESSION_ID,
                        RequestAuthenticationCertificate {}.encode(),
                        ticks(),
                    );
                    requested = true;
                }
                Event::Control(_) => return Err("Unexpected data on unprovisioned link".into()),
                Event::Dead { .. } if requested => return Ok(()),
                Event::Dead { .. } => return Err("Link closed before certificate request".into()),
                _ => (),
            }
        }
        if let Err(error) = bt.write_all(&link.take_output()) {
            if requested
                && matches!(
                    error.kind(),
                    std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::BrokenPipe
                )
            {
                return Ok(());
            }
            return Err(error.into());
        }
        let mut fds = [ready(bt.as_raw_fd(), libc::POLLIN)];
        if wait(&mut fds, 50)? {
            let mut buf = [0; 2048];
            let n = match bt.read(&mut buf) {
                Ok(0) if requested => return Ok(()),
                Ok(0) => return Err("Accessory identification did not complete".into()),
                Err(e) if requested && e.kind() == std::io::ErrorKind::ConnectionReset => {
                    return Ok(())
                }
                other => other?,
            };
            link.feed(&buf[..n], ticks());
        }
    }
    Err("Timed out waiting for accessory authentication rejection".into())
}
pub fn settings(bt: &mut File, reply: Option<Vec<u8>>) -> Result<Vec<u8>> {
    require_guest()?;
    if (std::process::id() == 1) != reply.is_some() {
        return Err("Expected guest-local station or init".into());
    }
    let mut link = LinkEngine::new(LinkConfig {
        max_outgoing: 4,
        control_version: 2,
        ..Default::default()
    });
    let clock = Instant::now();
    let ticks = || clock.elapsed().as_millis() as u64;
    let mut asked = false;
    link.start(false, ticks());
    while clock.elapsed() < Duration::from_secs(8) {
        link.advance_time(ticks());
        while let Some(e) = link.poll_event() {
            match e {
                Event::Writable(true) if !asked && reply.is_none() => {
                    link.send(CONTROL_SESSION_ID, Request {}.encode(), ticks());
                    asked = true;
                }
                Event::Control(frame) => {
                    if let Some(response) = reply {
                        Request::decode(&frame)?;
                        link.send(CONTROL_SESSION_ID, response, ticks());
                        bt.write_all(&link.take_output())?;
                        return Ok(vec![]);
                    }
                    if !asked {
                        return Err("Unexpected guest reply".into());
                    }
                    Info::decode(&frame)?;
                    bt.write_all(&link.take_output())?;
                    return Ok(frame);
                }
                Event::Dead { .. } => return Err("Virtual accessory link closed".into()),
                _ => (),
            }
        }
        bt.write_all(&link.take_output())?;
        let mut fds = [ready(bt.as_raw_fd(), libc::POLLIN)];
        if wait(&mut fds, 50)? {
            let mut buf = [0; 2048];
            let n = bt.read(&mut buf)?;
            if n == 0 {
                return Err("Virtual profile closed".into());
            }
            link.feed(&buf[..n], ticks());
        }
    }
    Err("Accessory link framing timed out".into())
}
