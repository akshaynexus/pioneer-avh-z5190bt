//! A DNS-SD controller fixture inside the second hwsim station. It only
//! accepts the ordinary HTTP control request. No media negotiation, phone
//! identity, MFi service, certificates or real Bluetooth devices are involved.
use super::{require_guest, Result};
use std::{
    io::{self, Read, Write},
    net::{Ipv4Addr, Ipv6Addr, TcpListener, UdpSocket},
    time::Duration,
};
fn name(labels: &[&str]) -> Vec<u8> {
    let mut out = Vec::new();
    for l in labels {
        out.push(l.len() as u8);
        out.extend(l.as_bytes())
    }
    out.push(0);
    out
}
fn record(buf: &mut Vec<u8>, key: &[u8], kind: u16, data: &[u8]) {
    buf.extend(key);
    buf.extend(kind.to_be_bytes());
    let class: u16 = if kind == 12 { 1 } else { 0x8001 };
    buf.extend(class.to_be_bytes());
    buf.extend(30u32.to_be_bytes());
    buf.extend((data.len() as u16).to_be_bytes());
    buf.extend(data);
}
fn answer(ip: Ipv4Addr, v6: Ipv6Addr, paired: bool, port: u16) -> Vec<u8> {
    let service = name(&["_carplay-ctrl", "_tcp", "local"]);
    let label = if paired { "Selected" } else { "Other" };
    let instance = name(&[label, "_carplay-ctrl", "_tcp", "local"]);
    let host = name(&[label, "local"]);
    let mut packet = vec![0, 0, 0x84, 0, 0, 0, 0, 5, 0, 0, 0, 0];
    record(&mut packet, &service, 12, &instance);
    let mut srv = vec![0, 0, 0, 0];
    srv.extend(port.to_be_bytes());
    srv.extend(&host);
    record(&mut packet, &instance, 33, &srv);
    let mac = if paired {
        "00:AA:01:01:00:01"
    } else {
        "02:00:00:00:01:77"
    };
    let mut txt = Vec::new();
    for entry in [format!("id={mac}"), "srcvers=220.68".into()] {
        txt.push(entry.len() as u8);
        txt.extend(entry.as_bytes());
    }
    record(&mut packet, &instance, 16, &txt);
    record(&mut packet, &host, 1, &ip.octets());
    record(&mut packet, &host, 28, &v6.octets());
    packet
}
pub fn receive(ip: Ipv4Addr) -> Result<()> {
    require_guest()?;
    // PID 1 checked mac80211_hwsim before assigning the PHY. The parent
    // sysfs mount no longer exposes wlan2 after the namespace transfer.
    if std::process::id() == 1
        || std::fs::read_link("/proc/self/ns/net")? == std::fs::read_link("/proc/1/ns/net")?
        || ip.octets()[..3] != [192, 168, 50]
        || !std::path::Path::new("/tmp/avh-virtual-serial").is_file()
    {
        return Err("Requires a virtual guest station".into());
    }
    let v6 = avh_receiver::wifi::link_local("wlan2")?;
    let open = || -> Result<TcpListener> {
        let listener = TcpListener::bind(("::", 0))?;
        listener.set_nonblocking(true)?;
        Ok(listener)
    };
    let selected = open()?;
    let other = open()?;
    let ads = [
        answer(ip, v6, false, other.local_addr()?.port()),
        answer(ip, v6, true, selected.local_addr()?.port()),
    ];
    let announce = UdpSocket::bind((ip, 5353))?;
    announce.set_multicast_ttl_v4(255)?;
    for i in 0..120 {
        if i % 5 == 0 {
            for bytes in ads.iter().take(if i < 15 { 1 } else { 2 }) {
                announce.send_to(bytes, "224.0.0.251:5353")?;
            }
        }
        if other.accept().is_ok() {
            return Err("An unrelated controller received a connection".into());
        }
        match selected.accept() {
            Ok((mut s, _)) => {
                s.set_read_timeout(Some(Duration::from_secs(3)))?;
                let mut req = Vec::new();
                while req.len() < 4096 && !req.ends_with(b"\r\n\r\n") {
                    let mut c = [0; 1];
                    s.read_exact(&mut c)?;
                    req.push(c[0]);
                }
                if !req.starts_with(b"GET /ctrl-int/1/connect HTTP/1.")
                    || !req.ends_with(b"\r\n\r\n")
                {
                    return Err("Unexpected controller request".into());
                }
                s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")?;
                println!(
                    "AVH-LAB Pioneer connected to the chosen virtual CarPlay controller over Wi-Fi"
                );
                return Ok(());
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100))
            }
            Err(e) => return Err(e.into()),
        }
    }
    Err("No Pioneer control request reached the selected virtual station".into())
}
