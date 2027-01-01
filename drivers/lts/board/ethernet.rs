// SPDX-License-Identifier: GPL-2.0-only
// One LAN9118 and a private socket pair, no host interfaces or forwarding.
use std::io::{self, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};

const GUEST: [u8; 6] = [2, 0, 0, 0, 0, 1];
const PEER: [u8; 6] = [2, 0, 0, 0, 0, 2];
const LENGTHS: [usize; 20] = [
    1, 2, 3, 4, 17, 18, 19, 20, 63, 64, 65, 127, 255, 511, 1024, 1468, 1469, 1470, 1471, 1472,
];
const PACKETS: usize = LENGTHS.len() * 4;

fn send(stream: &mut UnixStream, frame: &[u8]) -> io::Result<()> {
    stream.write_all(&(frame.len() as u32).to_be_bytes())?;
    stream.write_all(frame)
}

fn arp(frame: &[u8]) -> io::Result<[u8; 60]> {
    if frame.len() < 42
        || (frame[..6] != [0xff; 6] && frame[..6] != PEER)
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
    reply[21] = 2;
    reply[22..28].copy_from_slice(&PEER);
    reply[28..32].copy_from_slice(&frame[38..42]);
    reply[32..42].copy_from_slice(&frame[22..32]);
    Ok(reply)
}

fn checksum(data: &[u8], mut sum: u32) -> u16 {
    for chunk in data.chunks(2) {
        sum += u32::from(u16::from_be_bytes([
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
        ]));
    }
    while sum > 0xffff {
        sum = (sum >> 16) + (sum & 0xffff);
    }
    !(sum as u16)
}

fn udp(frame: &mut [u8], seq: usize) -> io::Result<usize> {
    let n = LENGTHS[seq % LENGTHS.len()];
    let end = 42 + n;
    if !(end..=end.max(60)).contains(&frame.len())
        || frame[..6] != PEER
        || frame[6..12] != GUEST
        || frame[12..15] != [8, 0, 0x45]
        || frame[16..18] != ((n + 28) as u16).to_be_bytes()
        || frame[20] & !0x40 != 0
        || frame[21] != 0
        || frame[23] != 17
        || frame[26..34] != [192, 0, 2, 1, 192, 0, 2, 2]
        || frame[34..36] != 31999u16.to_be_bytes()
        || frame[36..38] != 32000u16.to_be_bytes()
        || frame[38..40] != ((n + 8) as u16).to_be_bytes()
        || checksum(&frame[14..34], 0) != 0
    {
        return Err(io::Error::other(format!(
            "invalid IPv4/UDP header for datagram {seq}, {} bytes",
            frame.len()
        )));
    }
    let pseudo = 17 + 8 + n as u32;
    if frame[40..42] == [0, 0] || checksum(&frame[26..end], pseudo) != 0 {
        return Err(io::Error::other(format!("bad UDP checksum at {seq}")));
    }
    for (i, byte) in frame[42..end].iter_mut().enumerate() {
        if *byte != (seq + i * 37 + (i >> 8)) as u8 {
            return Err(io::Error::other(format!(
                "TX mismatch at datagram {seq}, byte {i}"
            )));
        }
        *byte ^= 0xa5;
    }
    // Address swaps preserve the original IPv4 checksum. Recompute UDP
    // over the changed payload, including an odd final byte and pseudo-header.
    frame[..12].rotate_left(6);
    frame[26..34].rotate_left(4);
    frame[34..38].rotate_left(2);
    frame[40..42].fill(0);
    let check = checksum(&frame[26..end], pseudo);
    let check = if check == 0 { 0xffff } else { check };
    frame[40..42].copy_from_slice(&check.to_be_bytes());
    Ok(end)
}

fn exchange(stream: &mut UnixStream) -> io::Result<()> {
    let mut frame = [0u8; 1536];
    let (mut probes, mut packets) = (0, 0);
    let mut seen = [false; PACKETS];
    while packets < PACKETS {
        let mut prefix = [0u8; 4];
        stream.read_exact(&mut prefix).map_err(|e| {
            io::Error::other(format!(
                "LAN9118 peer stopped after {packets} UDP packets and {probes} probes ({e})"
            ))
        })?;
        let length = u32::from_be_bytes(prefix) as usize;
        if !(14..=frame.len()).contains(&length) {
            return Err(io::Error::other("invalid Ethernet frame length"));
        }
        stream.read_exact(&mut frame[..length])?;
        match &frame[12..14] {
            [8, 6] => {
                send(stream, &arp(&frame[..length])?)?;
                probes += 1;
            }
            [8, 0] => {
                // Neighbor resolution can reorder the initial burst. Each
                // sequence must arrive once, within its own four-packet burst.
                let seq = usize::from(
                    *frame[..length]
                        .get(42)
                        .ok_or_else(|| io::Error::other("missing UDP sequence"))?,
                );
                if seq >= PACKETS || seq / 4 != packets / 4 || seen[seq] {
                    return Err(io::Error::other(format!(
                        "unexpected or duplicate UDP sequence {seq} at packet {packets}"
                    )));
                }
                let end = udp(&mut frame[..length], seq)?;
                seen[seq] = true;
                frame[end..end.max(60)].fill(0);
                send(stream, &frame[..end.max(60)])?;
                packets += 1;
            }
            [0x86, 0xdd] => (), // Neighbor discovery stays on this link.
            _ => return Err(io::Error::other("unexpected Ethernet type")),
        }
    }
    if probes < 3 {
        return Err(io::Error::other("missing LAN9118 probes"));
    }
    Ok(())
}
fn main() -> io::Result<()> {
    let (mut peer, nic) = UnixStream::pair()?;
    let mut qemu = Command::new("qemu-system-arm")
        .args(std::env::args_os().skip(1))
        .args(["-global", "lan9118.mode_16bit=1"])
        .args(["-nic", "socket,model=lan9118,mac=02:00:00:00:00:01,fd=0"])
        .stdin(Stdio::from(OwnedFd::from(nic)))
        .spawn()?;
    // Three probes and 80 UDP exchanges on each of two independently loaded MDIO/PHY stacks.
    let result = (1..=2).try_for_each(|pass| {
        exchange(&mut peer).map_err(|e| io::Error::other(format!("module load {pass} ({e})")))
    });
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
