//! Wireless Projection Protocol on a paired RFCOMM stream. Start listening
//! before sending the endpoint. Route AAP unchanged to the local wired sink.
use super::{
    aoa::{self, ready, wait},
    require,
    wifi::{AccessPoint, Network, IP},
    Result,
};
use livi_setup_codecs::{proto, wpp};
use std::{
    io::{Read, Write},
    net::{IpAddr, TcpListener, TcpStream},
    os::fd::AsRawFd,
    time::{Duration, Instant},
};
pub const PORT: u16 = 5277;

#[derive(Default)]
struct Bootstrap {
    offered: bool,
    replied: bool,
}
impl Bootstrap {
    fn offer(&mut self) -> Vec<u8> {
        if self.offered {
            return vec![];
        }
        self.offered = true;
        wpp::wifi_start_request(IP, PORT)
    }
    fn receive(&mut self, net: &Network, kind: u16, body: &[u8]) -> Result<Vec<u8>> {
        match kind {
            wpp::MSG_WIFI_VERSION_RESPONSE => Ok(self.offer()),
            wpp::MSG_WIFI_INFO_REQUEST => {
                let mut out = self.offer();
                out.extend(wpp::wifi_info_response(&net.ssid, &net.key, &net.bssid));
                self.replied = true;
                Ok(out)
            }
            wpp::MSG_WIFI_CONNECTION_STATUS => {
                if !body.is_empty() {
                    require(
                        proto::varint_field(body, 1) == Some(0),
                        "Phone rejected Wi-Fi setup",
                    )?;
                }
                Ok(vec![])
            }
            wpp::MSG_WIFI_START_RESPONSE => Ok(vec![]),
            wpp::MSG_PING => Ok(wpp::pong(body)),
            _ => Err(format!("Unexpected WPP message {kind}").into()),
        }
    }
}

/// Caller supplies the authorized Bluetooth profile stream. In the VM that
/// stream is private IPC. On a receiver it is an encrypted RFCOMM socket.
pub fn accept<B: Read + Write + AsRawFd>(ap: &mut AccessPoint, bt: &mut B) -> Result<TcpStream> {
    let listener = TcpListener::bind((IP, PORT))?;
    listener.set_nonblocking(true)?;
    let mut state = Bootstrap::default();
    let start = Instant::now();
    let mut parser = wpp::FrameReader::default();
    let mut bytes = [0u8; 2048];
    let mut open = true;
    bt.write_all(&wpp::wifi_version_request(u16::from(ap.network.channel)))?;
    while start.elapsed() < Duration::from_secs(45) {
        ap.healthy()?;
        if !state.offered && start.elapsed() > Duration::from_secs(3) {
            bt.write_all(&state.offer())?;
        }
        let mut fds = [
            ready(if open { bt.as_raw_fd() } else { -1 }, libc::POLLIN),
            ready(listener.as_raw_fd(), libc::POLLIN),
        ];
        if !wait(&mut fds, 300)? {
            continue;
        }
        if fds[0].revents != 0 {
            let n = bt.read(&mut bytes)?;
            if n == 0 {
                require(
                    state.replied,
                    "Phone closed the pairing link before receiving settings",
                )?;
                open = false;
            } else {
                parser.push(&bytes[..n]);
                while let Some((id, body)) = parser.next_frame() {
                    require(body.len() <= 8192, "Excessive WPP message size")?;
                    bt.write_all(&state.receive(&ap.network, id, &body)?)?;
                }
            }
        }
        if fds[1].revents & libc::POLLIN != 0 {
            let (s, peer) = listener.accept()?;
            if state.replied && matches!(peer.ip(),IpAddr::V4(a) if AccessPoint::accepts(a)) {
                s.set_nodelay(true)?;
                return Ok(s);
            }
        }
    }
    Err("Android Auto did not connect to the advertised access point".into())
}

pub fn project<B: Read + Write + AsRawFd>(
    ap: &mut AccessPoint,
    bt: &mut B,
    port: u8,
) -> Result<aoa::Counts> {
    let phone = accept(ap, bt)?;
    aoa::Port::attach(port)?.project_monitored(phone, || ap.healthy())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wpp_negotiates_then_serves_wifi_and_pings() {
        let net = Network {
            ssid: "Test".into(),
            bssid: "02:11:11:11:11:11".into(),
            channel: 149,
            key: "8".repeat(32),
        };
        let mut s = Bootstrap::default();
        assert_eq!(
            s.receive(&net, 5, &[]).unwrap(),
            wpp::wifi_start_request(IP, PORT)
        );
        assert!(s.receive(&net, 5, &[]).unwrap().is_empty());
        let offer = s.receive(&net, 2, &[]).unwrap();
        assert!(offer == wpp::wifi_info_response(&net.ssid, &net.key, &net.bssid));
        assert!(s.replied);
        assert_eq!(s.receive(&net, 8, &[1, 2]).unwrap(), wpp::pong(&[1, 2]));
        assert!(s.receive(&net, 6, &[8, 2]).is_err());
        assert!(s.receive(&net, 6, &[8, 0]).is_ok());
    }
}
