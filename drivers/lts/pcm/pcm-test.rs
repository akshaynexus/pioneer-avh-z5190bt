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
    // The ARM copy routine clears the newly entered slot before START.
    let mut copy = [0u8; 8192];
    File::open("/dev/gerda-peer0")
        .unwrap()
        .read_exact(&mut copy)
        .unwrap();
    assert_eq!(&copy[..6656], &data);
    assert_eq!(&copy[6656..], &[0u8; 1536]);
    empty(isc, 0);
    command(&play, 0x4142).unwrap();
    // A command other than PAUSE satisfies the stock stop-result test.
    ack(isc, 0, 0xffffbbbb, 0);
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

// Keep the drain blocking so ALSA enforces its normal timeout. By the
// time it returns every slot and END must be available without polling.
fn phone_drains(isc: &File, reference: &mut &[u8]) {
    for (device, frames) in [(2, 1), (0, 512), (2, 513), (0, 2048)] {
        assert_eq!(word(reference), device);
        assert_eq!(word(reference), frames);
        let mut play = pcm_flags(0, device, 0).unwrap();
        params(&play, 48000, 2, 2).unwrap();
        manual_start(&play, 512);
        ack(isc, 0, 0xffffbbbb, 0);
        command(&play, 0x4140).unwrap();
        assert_eq!(packet(isc, 0)[..4], 0xffffbbbbu32.to_le_bytes());
        let data: Vec<u8> = (0..frames * 4).map(|n| (n % 249 + 1) as u8).collect();
        play.write_all(&data).unwrap();
        empty(isc, 0);
        command(&play, 0x4144).unwrap();
        let slots = frames.div_ceil(512) as usize;
        for _ in 0..=slots {
            let (expected, rest) = reference.split_at(28);
            *reference = rest;
            assert_eq!(packet(isc, 0), expected);
        }
        empty(isc, 0);
        let mut actual = vec![0xff; slots * 2048];
        File::open("/dev/gerda-peer0")
            .unwrap()
            .read_exact(&mut actual)
            .unwrap();
        assert_eq!(&actual[..data.len()], data);
        assert!(actual[data.len()..].iter().all(|&b| b == 0));
    }
    println!("Gerda PCM: 12 stock drain packets matched across one frame, a period, a tail and a full ring");
}

// Compare all sends plus the two pieces of a write that straddles the
// controller's last usable slot. The ALSA ring has a different boundary.
fn playback_wrap(isc: &File, reference: &[u8]) {
    const PERIOD: u32 = 24577;
    const STRIDE: usize = 98304;
    const BASE: u32 = 0xa5b00000;
    let mut expected = reference.chunks_exact(28);
    let play = pcm(1, 4).unwrap();
    params_period(&play, 48000, 2, 2, PERIOD).unwrap();
    manual_start(&play, PERIOD);
    ack(isc, 1, 0xffffbbbb, 0);
    command(&play, 0x4140).unwrap();
    packet(isc, 1);
    let reply = |slot: u32| {
        ack(isc, 1, BASE + (slot % 10) * STRIDE as u32, STRIDE as u32);
        wait_for_position(&play, (slot + 1) * (STRIDE as u32 / 4));
    };
    let filler = vec![0xa5u8; 2 * STRIDE];
    (&play).write_all(&filler).unwrap();
    for _ in 0..2 {
        assert_eq!(packet(isc, 1), expected.next().unwrap());
    }
    command(&play, 0x4142).unwrap();
    for slot in 2..9 {
        reply(slot - 2);
        (&play).write_all(&filler[..STRIDE]).unwrap();
        assert_eq!(next_packet(isc, 1), expected.next().unwrap());
    }
    reply(7);
    let data: Vec<u8> = (0..2 * STRIDE + 512).map(|v| (v % 251) as u8).collect();
    (&play).write_all(&data).unwrap();
    for _ in 0..2 {
        assert_eq!(next_packet(isc, 1), expected.next().unwrap());
    }
    let mut ring = vec![0; 10 * STRIDE];
    File::open("/dev/gerda-peer1")
        .unwrap()
        .read_exact(&mut ring)
        .unwrap();
    assert_eq!(&ring[9 * STRIDE..], &data[..STRIDE]);
    assert_eq!(&ring[..STRIDE + 512], &data[STRIDE..]);
    assert!(ring[STRIDE + 512..2 * STRIDE].iter().all(|b| *b == 0));
    assert!(ring[2 * STRIDE..9 * STRIDE].iter().all(|b| *b == 0xa5));
    for slot in 8..11 {
        reply(slot);
    }
    // DRAIN cannot post an incomplete device 4 slot. Bound the wait,
    // observe an empty queue across several timer ticks and issue DROP.
    assert_eq!(
        command(&play, 0x4144).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    std::thread::sleep(Duration::from_millis(40));
    empty(isc, 1);
    command(&play, 0x4143).unwrap();
    assert_eq!(packet(isc, 1), expected.next().unwrap());
    assert!(expected.next().is_none());
    empty(isc, 1);
    println!("Gerda PCM: device 4 matched 12 stock packets across ring wrap, short drain and drop");
}

fn word(input: &mut &[u8]) -> u32 {
    let (value, rest) = input.split_at(4);
    *input = rest;
    u32::from_le_bytes(value.try_into().unwrap())
}

// Read ALSA's last notification without HWSYNC. Forcing a pointer update here
// would mask a driver that advances its own cursor but forgets to notify ALSA.
fn wait_for_position(file: &File, expected: u32) {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let mut sync = [0u32; 33]; // ARM snd_pcm_sync_ptr32
        sync[0] = 6; // return appl_ptr and avail_min
        assert_eq!(
            unsafe { ioctl(file.as_raw_fd(), 0xc0844123, sync.as_mut_ptr()) },
            0
        );
        assert_eq!(
            sync[1], 3,
            "stream stopped at {} before {expected}",
            sync[3]
        );
        if sync[3] == expected {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "hw_ptr {} expected {expected}",
            sync[3]
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn mono_replies(isc: &File, reference: &mut &[u8]) {
    let mut play = pcm(1, 4).unwrap();
    params(&play, 48000, 2, 1).unwrap();
    manual_start(&play, 512);
    ack(isc, 1, 0xffffbbbb, 0);
    command(&play, 0x4140).unwrap();
    packet(isc, 1);
    play.write_all(&[0x7b; 2048]).unwrap();
    for addr in [0xa5b00000, 0xa5b00400] {
        let pkt = packet(isc, 1);
        assert_eq!(&pkt[..4], &u32::to_le_bytes(addr));
        assert_eq!(&pkt[4..8], &1024u32.to_le_bytes());
    }
    for _ in 0..4 {
        ack(isc, 1, word(reference), word(reference));
    }
    command(&play, 0x4142).unwrap();
    let pos = word(reference);
    wait_for_position(&play, pos);
    command(&play, 0x4143).unwrap();
    assert_eq!(packet(isc, 1)[..4], 0xffffccccu32.to_le_bytes());
    empty(isc, 1);
    // DROP leaves ALSA in SETUP. A stale PREPARE cannot release the
    // previous stream. No new negotiation is sent on a failed fence.
    ack(isc, 1, 0xffffbbbb, 0);
    assert_eq!(
        command(&play, 0x4140).unwrap_err().raw_os_error(),
        Some(110)
    );
    empty(isc, 1);
    ack(isc, 1, 0xffffcccc, 0);
    ack(isc, 1, 0xffffbbbb, 0);
    command(&play, 0x4140).unwrap();
    assert_eq!(packet(isc, 1)[..4], 0xffffbbbbu32.to_le_bytes());
    empty(isc, 1);
    println!("Gerda PCM: device 4 mono position matched {pos} words across four replies");
}

// Use one open descriptor through a repeat prepare, XRUN and restart.
// A controller responds to the old stream's STOP or END, never to a second
// PREPARE. Data queued ahead of that reply belongs to the old stream.
fn recovery(isc: &File, mut record: &[u8]) {
    let (id, device) = (word(&mut record), word(&mut record));
    let mut file = pcm(id, device).unwrap();
    let rate = word(&mut record);
    let format = word(&mut record);
    let channels = word(&mut record);
    params(&file, rate, format, channels).unwrap();
    let (setup, stop) = record.split_at(28);
    let capture = id >= 3;
    let base: u32 = if capture { 0xa5d00000 } else { 0xa5a00000 };
    if !capture {
        manual_start(&file, 512);
    }
    ack(isc, id, 0xffffbbbb, 0);
    command(&file, 0x4140).unwrap();
    assert_eq!(packet(isc, id), setup);
    if !capture {
        file.write_all(&[0xa5; 2048]).unwrap();
    }
    command(&file, 0x4140).unwrap();
    empty(isc, id);
    if capture {
        ack(isc, id, 0xffffaaaa, 0);
        command(&file, 0x4142).unwrap();
        assert_eq!(packet(isc, id)[..4], 0xffffaaaau32.to_le_bytes());
        ack(isc, id, base, 1024);
        wait_for_position(&file, 512);
        file.read_exact(&mut [0; 64]).unwrap();
        command(&file, 0x4148).unwrap(); // SNDRV_PCM_IOCTL_XRUN
    } else {
        // One frame is shorter than a timer tick. Let ALSA detect the underrun.
        file.write_all(&[0x39; 4]).unwrap();
        command(&file, 0x4142).unwrap();
    }
    assert_eq!(next_packet(isc, id), stop);
    if id == 0 && device == 2 {
        // An unrelated command cannot release the old playback window.
        ack(isc, id, 0xffffbbbb, 0);
        assert_eq!(
            command(&file, 0x4140).unwrap_err().raw_os_error(),
            Some(110)
        );
        empty(isc, id);
    }
    ack(isc, id, base + 1024, 1024);
    let stop_command = u32::from_le_bytes(stop[..4].try_into().unwrap());
    ack(isc, id, stop_command, 0);
    command(&file, 0x4140).unwrap();
    empty(isc, id);
    if capture {
        let pattern: Vec<u8> = (0..1024).map(|n| (n % 251) as u8).collect();
        File::options()
            .write(true)
            .open("/dev/gerda-peer3")
            .unwrap()
            .write_all(&pattern)
            .unwrap();
        ack(isc, id, 0xffffaaaa, 0);
        command(&file, 0x4142).unwrap();
        assert_eq!(packet(isc, id)[..4], 0xffffaaaau32.to_le_bytes());
        ack(isc, id, base, 1024);
        wait_for_position(&file, 512);
        let mut copy = [0; 1024];
        file.read_exact(&mut copy).unwrap();
        assert_eq!(copy[..], pattern);
        assert_eq!(packet(isc, id)[..4], base.to_le_bytes());
        command(&file, 0x4143).unwrap();
        assert_eq!(packet(isc, id), stop);
    } else {
        file.write_all(&[1, 2, 3, 4]).unwrap();
        if let Err(e) = command(&file, 0x4144) {
            assert_eq!(e.kind(), io::ErrorKind::WouldBlock);
        }
        assert_eq!(next_packet(isc, id)[..4], base.to_le_bytes());
        assert_eq!(next_packet(isc, id)[..4], 0xffffeeeeu32.to_le_bytes());
        let mut copy = [0; 2048];
        File::open("/dev/gerda-peer0")
            .unwrap()
            .read_exact(&mut copy)
            .unwrap();
        assert_eq!(&copy[..4], &[1, 2, 3, 4]);
        assert_eq!(&copy[4..], &[0; 2044]);
    }
    empty(isc, id);
}

fn capture(isc: &File, reference: &mut &[u8]) -> u32 {
    let period = word(reference);
    let channels = word(reference);
    let steps = word(reference);
    let mut cap = pcm(3, 0).unwrap();
    params_period(&cap, 48000, 6, channels, period).unwrap();
    ack(isc, 3, 0xffffbbbb, 0);
    command(&cap, 0x4140).unwrap();
    packet(isc, 3);
    // Prepare the fixture before START. A delayed first short reply can make
    // ALSA infer that the hardware has already wrapped the capture buffer.
    let data: Vec<u8> = (0..512 * 1024).map(|i| (i % 251) as u8).collect();
    OpenOptions::new()
        .write(true)
        .open("/dev/gerda-peer3")
        .unwrap()
        .write_all(&data)
        .unwrap();
    ack(isc, 3, 0xffffaaaa, 0);
    command(&cap, 0x4142).unwrap();
    let start = packet(isc, 3);
    let stride = u32::from_le_bytes(start[24..].try_into().unwrap()) as usize;
    assert_eq!(stride, ((period * channels * 4 + 63) & !63) as usize);
    let window = 512 * 1024 / stride * stride;
    let mut offset = 0;
    let mut frames = 0;
    let mut packets = 0;
    for _ in 0..steps {
        let addr = word(reference);
        let len = word(reference);
        let pos = word(reference);
        let n = word(reference) as usize;
        let count = word(reference);
        if len != 0 {
            ack(isc, 3, addr, len);
            frames += len / (4 * channels);
        }
        assert_eq!(frames % (4 * period), pos);
        wait_for_position(&cap, frames);
        let mut copy = vec![0; n];
        cap.read_exact(&mut copy).unwrap();
        let first = n.min(window - offset);
        assert_eq!(&copy[..first], &data[offset..offset + first]);
        assert_eq!(&copy[first..], &data[..n - first]);
        offset = (offset + n) % window;
        for _ in 0..count {
            let (expected, rest) = reference.split_at(28);
            *reference = rest;
            assert_eq!(packet(isc, 3), expected);
        }
        packets += count;
        empty(isc, 3);
    }
    command(&cap, 0x4143).unwrap();
    assert_eq!(packet(isc, 3)[..4], 0xffffeeeeu32.to_le_bytes());
    packets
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
    pcm_flags(id, dev, 0x800) // O_NONBLOCK
}

fn pcm_flags(id: u32, dev: u32, flags: i32) -> io::Result<File> {
    let path = format!(
        "/dev/snd/pcmC{}D{dev}{}",
        number(id),
        if id < 3 { "p" } else { "c" }
    );
    OpenOptions::new()
        .read(id >= 3)
        .write(id < 3)
        .custom_flags(flags)
        .open(path)
}

fn main() {
    let isc = OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/isc")
        .unwrap();
    let reference = fs::read("/pcm.ref").unwrap();
    let (reference, traffic) = reference.split_at(920 * 48);
    let (played, rest) = traffic.split_at(10 * 28);
    let (wrapped, mut remaining) = rest.split_at(12 * 28);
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
    playback_wrap(&isc, wrapped);
    phone_drains(&isc, &mut remaining);
    mono_replies(&isc, &mut remaining);

    let mut cap = pcm(3, 0).unwrap();
    params(&cap, 48000, 6, 1).unwrap();
    ack(&isc, 3, 0xffffbbbb, 0);
    command(&cap, 0x4140).unwrap();
    packet(&isc, 3);
    let (rest, expected_start) = remaining.split_at(remaining.len() - 28);
    remaining = rest;
    // On attempt 50, only the corresponding START can arm the timer.
    for _ in 0..50 {
        ack(&isc, 3, 0xffffbbbb, 0);
    }
    assert_eq!(command(&cap, 0x4142).unwrap_err().raw_os_error(), Some(16));
    assert_eq!(packet(&isc, 3), expected_start);
    empty(&isc, 3);
    for _ in 0..49 {
        ack(&isc, 3, 0xffffbbbb, 0);
    }
    ack(&isc, 3, 0xffffaaaa, 0);
    command(&cap, 0x4142).unwrap();
    let start = packet(&isc, 3);
    assert_eq!(start, expected_start);
    println!("Gerda PCM: capture START failure and final-attempt acknowledgment matched");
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
    assert_eq!(capture(&isc, &mut remaining), 4);
    assert_eq!(capture(&isc, &mut remaining), 9);
    println!("Gerda PCM: 13 stock capture packets matched, short replies and controller ring wrap");
    assert_eq!(remaining.len(), 3 * (48 + 28));
    for record in remaining.chunks_exact(48 + 28) {
        recovery(&isc, record);
    }
    println!("Gerda PCM: repeat prepare and XRUN recovery matched on both phone outputs and mono capture");
    println!("AVH-PCM-PASS");
}
