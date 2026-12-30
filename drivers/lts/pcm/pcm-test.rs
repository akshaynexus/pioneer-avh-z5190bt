// SPDX-License-Identifier: GPL-2.0-only
//! Exercises the real ALSA ioctls and the virtual peer in the ARM guest.
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::time::{Duration, Instant};

extern "C" {
    fn ioctl(fd: i32, op: u32, ...) -> i32;
}

// Linux ARM32 UAPI sound/asound.h.
#[repr(C)]
struct Params {
    flags: u32,
    masks: [[u32; 8]; 8],
    intervals: [[u32; 3]; 21],
    rmask: u32,
    cmask: u32,
    info: u32,
    msbits: u32,
    rate_num: u32,
    rate_den: u32,
    fifo_size: u32,
    rest: [u8; 64],
}
const _: () = assert!(std::mem::size_of::<Params>() == 604);

fn params(file: &File, rate: u32, format: u32, channels: u32) -> io::Result<()> {
    params_period(file, rate, format, channels, 512)
}

fn params_period(
    file: &File,
    rate: u32,
    format: u32,
    channels: u32,
    period: u32,
) -> io::Result<()> {
    let mut p: Params = unsafe { std::mem::zeroed() };
    p.rmask = u32::MAX;
    p.intervals[..12].fill([0, u32::MAX, 0]);
    p.masks[0][0] = 1 << 3; // RW interleaved
    p.masks[1][0] = 1 << format;
    p.masks[2][0] = 1;
    for (n, v) in [(10, channels), (11, rate), (13, period), (15, 4)] {
        p.intervals[n - 8] = [v, v, 4];
    }
    if unsafe { ioctl(file.as_raw_fd(), 0xc25c4111, &mut p) } < 0 {
        return Err(io::Error::last_os_error());
    }
    assert_eq!(p.intervals[3][0], rate);
    Ok(())
}

fn command(file: &File, code: u32) -> io::Result<()> {
    if unsafe { ioctl(file.as_raw_fd(), code, 0u32) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn ack(isc: &File, id: u32, addr: u32, len: u32) {
    let words = [addr, len];
    let tx = [0, 3 + id * 2, words.as_ptr() as u32, 8];
    assert_eq!(
        unsafe { ioctl(isc.as_raw_fd(), 0xc0105c01, tx.as_ptr()) },
        8
    );
}

fn packet(isc: &File, id: u32) -> [u8; 28] {
    let mut data = [0u8; 28];
    let req = [2 + id * 2, data.as_mut_ptr() as u32, 28];
    assert_eq!(
        unsafe { ioctl(isc.as_raw_fd(), 0xc00c5c02, req.as_ptr()) },
        28
    );
    data
}

fn empty(isc: &File, id: u32) {
    let mut data = [0u8; 28];
    let req = [2 + id * 2, data.as_mut_ptr() as u32, 28];
    assert_eq!(
        unsafe { ioctl(isc.as_raw_fd(), 0xc00c5c02, req.as_ptr()) },
        -1
    );
    assert_eq!(io::Error::last_os_error().raw_os_error(), Some(61)); // ENODATA
}

fn next_packet(isc: &File, id: u32) -> [u8; 28] {
    let mut data = [0u8; 28];
    let req = [2 + id * 2, data.as_mut_ptr() as u32, 28];
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match unsafe { ioctl(isc.as_raw_fd(), 0xc00c5c02, req.as_ptr()) } {
            28 => return data,
            -1 if io::Error::last_os_error().raw_os_error() == Some(61)
                && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(2));
            }
            rc => panic!("missing playback packet, rc={rc}, card {id}"),
        }
    }
}

fn manual_start(file: &File, period: u32) {
    let mut sw = [0u32; 26]; // ARM snd_pcm_sw_params
    sw[1] = 1;
    sw[3] = period;
    sw[4] = 1;
    sw[5] = 4 * period + 1;
    sw[6] = 4 * period;
    assert_eq!(
        unsafe { ioctl(file.as_raw_fd(), 0xc0684113, sw.as_mut_ptr()) },
        0
    );
}

fn playback(isc: &File, reference: &[u8]) {
    let mut expected = reference.chunks_exact(28);
    let data: Vec<u8> = (0..6656).map(|i| (i % 251) as u8).collect();
    let mut play = pcm(0, 0).unwrap();
    params(&play, 8000, 2, 2).unwrap();
    manual_start(&play, 512);
    ack(isc, 0, 0xffffbbbb, 0);
    command(&play, 0x4140).unwrap();
    packet(isc, 0);
    // Leave nonzero data behind to prove final padding replaces stale bytes.
    play.write_all(&[0xa5; 8192]).unwrap();
    empty(isc, 0);
    command(&play, 0x4143).unwrap();
    ack(isc, 0, 0xffffbbbb, 0);
    command(&play, 0x4140).unwrap();
    packet(isc, 0);
    play.write_all(&data).unwrap();
    empty(isc, 0);
    command(&play, 0x4142).unwrap();
    assert_eq!(unsafe { ioctl(play.as_raw_fd(), 0x40044145, 1u32) }, 0);
    assert_eq!(packet(isc, 0), expected.next().unwrap());
    std::thread::sleep(Duration::from_millis(80));
    empty(isc, 0);
    command(&play, 0x40044145).unwrap();
    assert_eq!(next_packet(isc, 0), expected.next().unwrap());
    ack(isc, 0, 0xa5a00000, 2048);
    // O_NONBLOCK reports EAGAIN until the pending drain completes.
    if let Err(e) = command(&play, 0x4144) {
        assert_eq!(e.kind(), io::ErrorKind::WouldBlock);
    }
    for _ in 0..4 {
        assert_eq!(next_packet(isc, 0), expected.next().unwrap());
    }
    empty(isc, 0);
    let mut copy = [0u8; 8192];
    File::open("/dev/gerda-peer0")
        .unwrap()
        .read_exact(&mut copy)
        .unwrap();
    assert_eq!(&copy[..6656], &data);
    assert_eq!(&copy[6656..], &[0u8; 1536]);

    // Device 4 queues two completed slots from copy. Only a pointer
    // update after START may submit the third slot.
    let mut play = pcm(1, 4).unwrap();
    params_period(&play, 48000, 2, 2, 513).unwrap();
    manual_start(&play, 513);
    ack(isc, 1, 0xffffbbbb, 0);
    command(&play, 0x4140).unwrap();
    packet(isc, 1);
    play.write_all(&data[..512]).unwrap();
    empty(isc, 1);
    play.write_all(&data[512..6144]).unwrap();
    for _ in 0..2 {
        assert_eq!(packet(isc, 1), expected.next().unwrap());
    }
    empty(isc, 1);
    command(&play, 0x4142).unwrap();
    assert_eq!(next_packet(isc, 1), expected.next().unwrap());
    empty(isc, 1);
    File::open("/dev/gerda-peer1")
        .unwrap()
        .read_exact(&mut copy[..6144])
        .unwrap();
    assert_eq!(&copy[..6144], &data[..6144]);
    command(&play, 0x4143).unwrap();
    assert_eq!(packet(isc, 1), expected.next().unwrap());
    assert!(expected.next().is_none());
    println!("Gerda PCM: 10 stock playback packets matched, pause, restart, padded drain and device 4 prefetch");
}

fn fragments(isc: &File, reference: &[u8]) {
    let data: Vec<u8> = (0..8448).map(|i| (i % 251) as u8).collect();
    let mut cap = pcm(3, 0).unwrap();
    params_period(&cap, 48000, 6, 1, 513).unwrap();
    ack(isc, 3, 0xffffbbbb, 0);
    command(&cap, 0x4140).unwrap();
    packet(isc, 3);
    command(&cap, 0x4142).unwrap();
    packet(isc, 3);
    OpenOptions::new()
        .write(true)
        .open("/dev/gerda-peer3")
        .unwrap()
        .write_all(&data)
        .unwrap();
    // One short ACK followed by a multi-period batch. Reads release whole
    // controller slots only, including the read crossing the ALSA ring end.
    ack(isc, 3, 0xa5d00000, 512);
    ack(isc, 3, 0xa5d00200, 5824);
    let mut expected = reference.chunks_exact(28);
    let mut offset = 0;
    for (n, count) in [(512, 0), (1600, 1), (4224, 2), (2112, 1)] {
        if offset == 6336 {
            ack(isc, 3, 0xa5d00000 + offset as u32, 2112);
        }
        let mut copy = vec![0; n];
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match cap.read(&mut copy) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(2))
                }
                read => {
                    assert_eq!(read.unwrap(), n);
                    break;
                }
            }
        }
        assert_eq!(copy, &data[offset..offset + n]);
        offset += n;
        for _ in 0..count {
            assert_eq!(packet(isc, 3), expected.next().unwrap());
        }
        empty(isc, 3);
    }
    assert!(expected.next().is_none());
    command(&cap, 0x4143).unwrap();
    packet(isc, 3);

    println!("Gerda PCM: fragmented capture matched 4 stock packets");
}

fn number(id: u32) -> usize {
    (0..8)
        .find(|n| {
            fs::read_to_string(format!("/proc/asound/card{n}/id"))
                .is_ok_and(|s| s.trim() == format!("gerda{id}"))
        })
        .expect("missing gerda card")
}

fn pcm(id: u32, dev: u32) -> io::Result<File> {
    let path = format!(
        "/dev/snd/pcmC{}D{dev}{}",
        number(id),
        if id < 3 { "p" } else { "c" }
    );
    OpenOptions::new()
        .read(id >= 3)
        .write(id < 3)
        .custom_flags(0x800)
        .open(path)
}

fn main() {
    let isc = OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/isc")
        .unwrap();
    let reference = fs::read("/pcm.ref").unwrap();
    assert_eq!(reference.len(), 920 * 48 + 14 * 28);
    let (reference, fragmented) = reference.split_at(920 * 48);
    let (fragmented, played) = fragmented.split_at(4 * 28);
    let mut endpoints = 0;
    for rec in reference.chunks_exact(48) {
        let word = |offset: usize| u32::from_le_bytes(rec[offset..offset + 4].try_into().unwrap());
        let (id, dev, rate, format, channels) = (word(0), word(4), word(8), word(12), word(16));
        let f = pcm(id, dev).unwrap();
        if (rate, format, channels) == (8000, 2, 1) {
            let devices = if id < 2 { 5 } else { 4 };
            assert_eq!(
                pcm(id, (dev + 1) % devices).unwrap_err().raw_os_error(),
                Some(16)
            );
            endpoints += 1;
        }
        params(&f, rate, format, channels).unwrap();
        ack(&isc, id, 0xffffbbbb, 0);
        command(&f, 0x4140).unwrap();
        assert_eq!(
            packet(&isc, id),
            &rec[20..],
            "id={id} dev={dev} {rate} Hz format={format} ch={channels}"
        );
    }
    assert_eq!(endpoints, 22);
    for id in 0..5 {
        assert!(pcm(id, if id < 2 { 5 } else { 4 }).is_err());
        for (rate, format, channels) in [(43000, 2, 2), (48000, 10, 2), (48000, 2, 3)] {
            assert!(params(&pcm(id, 0).unwrap(), rate, format, channels).is_err());
        }
        if id >= 3 {
            for rate in [11025, 12000, 22050, 88200, 96000, 176400, 192000] {
                assert!(params(&pcm(id, 0).unwrap(), rate, 2, 1).is_err());
            }
        }
    }
    println!("Gerda PCM: {endpoints} endpoints, 920 stock prepare packets matched");
    let data: Vec<u8> = (0..2048).map(|n| (n % 251) as u8).collect();
    let mut copy = vec![0u8; 2048];
    playback(&isc, played);

    let mut cap = pcm(3, 0).unwrap();
    params(&cap, 48000, 6, 1).unwrap();
    ack(&isc, 3, 0xffffbbbb, 0);
    command(&cap, 0x4140).unwrap();
    packet(&isc, 3);
    command(&cap, 0x4142).unwrap();
    let start = packet(&isc, 3);
    assert_eq!(start[..4], 0xffffaaaau32.to_le_bytes());
    assert_eq!(&start[16..], &[0, 12, 1, 4, 2, 0, 0, 1, 0, 8, 0, 0]);
    OpenOptions::new()
        .write(true)
        .open("/dev/gerda-peer3")
        .unwrap()
        .write_all(&data)
        .unwrap();
    ack(&isc, 3, 0xa5d00000, 2048);
    copy.fill(0);
    let begin = Instant::now();
    loop {
        match cap.read(&mut copy) {
            Err(e)
                if e.kind() == io::ErrorKind::WouldBlock
                    && begin.elapsed() < Duration::from_secs(2) =>
            {
                std::thread::sleep(Duration::from_millis(2))
            }
            read => {
                assert_eq!(read.unwrap(), data.len());
                break;
            }
        }
    }
    assert_eq!(data, copy);
    assert_eq!(packet(&isc, 3)[..8], [0, 0, 208, 165, 0, 8, 0, 0]);
    command(&cap, 0x4143).unwrap();
    assert_eq!(packet(&isc, 3)[..4], 0xffffeeeeu32.to_le_bytes());
    drop(cap);
    fragments(&isc, fragmented);
    println!("AVH-PCM-PASS");
}
