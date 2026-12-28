//! Isolated guest discovery of Pioneer’s actual AirPlay service.
use super::{Client, Result, Service, AP_IP};
use std::{
    fs,
    net::{Ipv4Addr, UdpSocket},
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};

fn daemon(program: &str, args: &[&str], path: &str) -> Result<Service> {
    let out = fs::File::create_new(path)?;
    Ok(Service(
        Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stderr(out.try_clone()?)
            .stdout(out)
            .spawn()?,
    ))
}
pub fn advertise() -> Result<Service> {
    let mut mdns = daemon("/usr/sbin/mdnsd", &["-debug"], "/tmp/mdns.log")?;
    super::wait_for(
        || Path::new("/var/run/mdnsd").exists() || mdns.0.try_wait().ok().flatten().is_some(),
        "mDNS responder",
    )?;
    if let Some(exit) = mdns.0.try_wait()? {
        return Err(format!("mdnsd exited {exit}").into());
    }
    Ok(mdns)
}
const ID: u16 = 0x7117;
fn query() -> Vec<u8> {
    let mut q = Vec::from(ID.to_be_bytes());
    q.extend([0, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    for label in ["CarPlay", "_airplay", "_tcp", "local"] {
        q.push(label.len() as u8);
        q.extend(label.as_bytes());
    }
    q.extend([0, 0, 33, 0, 1]);
    q
}
fn u16_at(b: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        b.get(offset..offset + 2)?.try_into().ok()?,
    ))
}
fn skip_name(b: &[u8], mut cursor: usize) -> Option<usize> {
    loop {
        let n = *b.get(cursor)?;
        cursor += 1;
        if n == 0 {
            return Some(cursor);
        }
        if n & 0xc0 == 0xc0 {
            return b.get(cursor).map(|_| cursor + 1);
        }
        if n >= 64 {
            return None;
        }
        cursor += n as usize;
    }
}
fn port(b: &[u8]) -> Option<u16> {
    if u16_at(b, 0)? != ID || u16_at(b, 2)? & 0x800f != 0x8000 {
        return None;
    }
    let mut p = 12;
    for _ in 0..u16_at(b, 4)? {
        p = skip_name(b, p)? + 4
    }
    for _ in 0..u16_at(b, 6)? {
        p = skip_name(b, p)?;
        let len = u16_at(b, p + 8)? as usize;
        b.get(p..p + 10 + len)?;
        if u16_at(b, p)? == 33 && len >= 7 {
            return u16_at(b, p + 14);
        }
        p += 10 + len;
    }
    None
}
pub fn resolve(ip: Ipv4Addr) -> Result<u16> {
    // A single known service instance, using a legacy unicast response (RFC 6762 `6.7).
    super::run(
        "/sbin/route",
        &["add", "-host", "224.0.0.251", "dev", "wlan2"],
    )?;
    let socket = UdpSocket::bind((ip, 0))?;
    socket.set_multicast_ttl_v4(255)?;
    socket.set_read_timeout(Some(Duration::from_millis(600)))?;
    let mut data = [0u8; 1536];
    for _ in 0..8 {
        socket.send_to(&query(), "224.0.0.251:5353")?;
        if let Ok((len, from)) = socket.recv_from(&mut data) {
            if from.ip().to_string() == AP_IP && from.port() == 5353 {
                if let Some(found) = port(&data[..len]) {
                    if found == Client::Apple.port() {
                        println!(
                            "AVH-LAB stock AirPlay Bonjour lookup across encrypted Wi-Fi passed"
                        );
                        return Ok(found);
                    }
                }
            }
        }
    }
    Err("AirPlay DNS-SD service did not respond".into())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_srv() {
        let mut r = query();
        r[2] = 0x84;
        r[7] = 1;
        r.extend([
            0xc0, 12, 0, 33, 0, 1, 0, 0, 0, 10, 0, 8, 0, 0, 0, 0, 0x1b, 0x58, 0xc0, 12,
        ]);
        assert_eq!(port(&r), Some(7000));
        for n in 0..r.len() {
            assert_eq!(port(&r[..n]), None)
        }
        r[0] = 0;
        assert_eq!(port(&r), None);
    }
}
