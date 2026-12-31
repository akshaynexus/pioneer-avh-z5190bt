// A single LAN9118 on an anonymous socket pair. Reply to the guest's
// arping only. No host interfaces, listeners, forwarding or DNS.
use std::io::{self, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};

const GUEST: [u8; 6] = [2, 0, 0, 0, 0, 1];
const PEER: [u8; 6] = [2, 0, 0, 0, 0, 2];

fn exchange(stream: &mut UnixStream) -> io::Result<()> {
    let mut frame = [0u8; 1536];
    loop {
        // QEMU's stream socket backend prefixes each frame with a BE length.
        let mut prefix = [0u8; 4];
        stream.read_exact(&mut prefix)?;
        let length = u32::from_be_bytes(prefix) as usize;
        if !(14..=frame.len()).contains(&length) {
            return Err(io::Error::other("invalid Ethernet frame length"));
        }
        stream.read_exact(&mut frame[..length])?;
        if frame[12..14] != [8, 6] {
            continue; // Ignore IPv6 neighbor discovery.
        }
        if length < 42
            || frame[..6] != [0xff; 6]
            || frame[6..12] != GUEST
            || frame[14..22] != [0, 1, 8, 0, 6, 4, 0, 1]
            || frame[22..28] != GUEST
            || frame[28..32] != [192, 0, 2, 1]
            || frame[38..42] != [192, 0, 2, 2]
        {
            return Err(io::Error::other("unexpected ARP request"));
        }
        let mut reply = [0u8; 60];
        reply[..6].copy_from_slice(&GUEST);
        reply[6..12].copy_from_slice(&PEER);
        reply[12..21].copy_from_slice(&frame[12..21]);
        reply[21] = 2; // ARP reply
        reply[22..28].copy_from_slice(&PEER);
        reply[28..32].copy_from_slice(&frame[38..42]);
        reply[32..42].copy_from_slice(&frame[22..32]);
        stream.write_all(&(reply.len() as u32).to_be_bytes())?;
        return stream.write_all(&reply);
    }
}

fn main() -> io::Result<()> {
    let (mut peer, nic) = UnixStream::pair()?;
    let mut qemu = Command::new("qemu-system-arm")
        .args(std::env::args_os().skip(1))
        .args(["-global", "lan9118.mode_16bit=1"])
        .args(["-nic", "socket,model=lan9118,mac=02:00:00:00:00:01,fd=0"])
        .stdin(Stdio::from(OwnedFd::from(nic)))
        .spawn()?;
    // Three probes on each of two independently loaded MDIO/PHY stacks.
    let result = (0..6).try_for_each(|_| exchange(&mut peer));
    if result.is_err() {
        let _ = qemu.kill();
    }
    let status = qemu.wait()?;
    result?;
    if !status.success() {
        return Err(io::Error::other(format!("QEMU failed with {status}")));
    }
    Ok(())
}
