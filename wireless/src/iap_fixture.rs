//! Exercise the link-layer framing and Wi-Fi configuration codecs only, inside
//! the closed VExpress VM. No identity, certificate or auth response is emulated.
//! Deliberately separate from the production state machine in avh-receiver.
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
