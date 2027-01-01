//! A private frame lease for a local Linux compositor. The writer keeps its
//! original shared mapping. Seals forbid truncation, growth and new writers.
//! The owner requests only slots whose previous frame is no longer in use.
use super::{Area, Regions};
use avh_state::{panel_packet, surface::Event, uyvy};
use std::{
    io::{self, Read, Write},
    os::{fd::AsRawFd, unix::net::UnixStream},
    time::Duration,
};

const SLOTS: usize = 3;
// Each consumer slot has an independent lifetime. Align even on 64 KiB pages.
const STRIDE: usize = uyvy::SIZE.next_multiple_of(65536);
const LENGTH: usize = STRIDE * SLOTS;
const _: () = assert!(uyvy::SIZE + panel_packet::DAMAGE_BYTES <= STRIDE);

// Each retained GStreamer buffer can skip a different number of frames.
// Remember the union of changes since each slot was last handed out.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Slot {
    Invalid,
    Current,
    Dirty(Regions),
}

impl Slot {
    fn changed(self, changes: Option<Regions>) -> Self {
        let Some(new) = changes else {
            return Self::Invalid;
        };
        let old = match self {
            Self::Invalid => return Self::Invalid,
            Self::Current => return Self::Dirty(new),
            Self::Dirty(old) if old == new => return self,
            Self::Dirty(old) => old,
        };
        // Only combine slider regions from the same page. Their horizontal
        // bounds are multiples of four, including at the gain limits.
        fn union(Area(x, y, w, h): Area, Area(a, b, c, d): Area) -> Area {
            let left = x.min(a);
            let top = y.min(b);
            Area(
                left,
                top,
                (x + w).max(a + c) - left,
                (y + h).max(b + d) - top,
            )
        }
        use Regions::{Curve, Slider};
        match (old, new) {
            (Curve([g, r]), Curve([h, s])) => Self::Dirty(Curve([union(g, h), union(r, s)])),
            (Slider([u, g, r]), Curve([h, s])) | (Curve([h, s]), Slider([u, g, r])) => {
                Self::Dirty(Slider([u, union(g, h), union(r, s)]))
            }
            (Slider([u, g, r]), Slider([v, h, s])) => {
                Self::Dirty(Slider([union(u, v), union(g, h), union(r, s)]))
            }
            _ => Self::Invalid,
        }
    }
}

pub(super) struct Channel {
    socket: UnixStream,
    mapping: *mut u8,
    pending: [u8; 6],
    filled: usize,
    slots: [Slot; SLOTS],
    sequence: u32,
    pub(super) resumed: bool,
}

impl Channel {
    #[cfg(target_os = "linux")]
    pub(super) fn offer(socket: UnixStream) -> io::Result<Self> {
        use std::{fs::File, os::fd::FromRawFd};
        // SAFETY: the name is NUL-terminated and we take sole ownership of
        // the new descriptor before any operation that can fail.
        let fd = unsafe {
            libc::memfd_create(
                c"avh-uyvy".as_ptr(),
                libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let file = unsafe { File::from_raw_fd(fd) };
        file.set_len(LENGTH as u64)?;
        // SAFETY: this is a new, private fixed-size file. Drop unmaps the
        // entire region even when sealing or socket negotiation fails.
        let mapping = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                LENGTH,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd,
                0,
            )
        };
        if mapping == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        let link = Self {
            socket,
            mapping: mapping.cast(),
            pending: [0; 6],
            filled: 0,
            slots: [Slot::Invalid; SLOTS],
            sequence: 0,
            resumed: false,
        };
        let seals =
            libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_FUTURE_WRITE | libc::F_SEAL_SEAL;
        // SAFETY: the live descriptor is still private to this process.
        if unsafe { libc::fcntl(fd, libc::F_ADD_SEALS, seals) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Self::send_fd(&link.socket, fd, 1)?;
        Ok(link)
    }
    #[cfg(not(target_os = "linux"))]
    pub(super) fn offer(_: UnixStream) -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }
    #[cfg(target_os = "linux")]
    pub(super) fn send_fd(socket: &UnixStream, fd: libc::c_int, mut ready: u8) -> io::Result<()> {
        let mut iov = libc::iovec {
            iov_base: std::ptr::addr_of_mut!(ready).cast(),
            iov_len: 1,
        };
        // SAFETY: storage has cmsghdr alignment, holds one descriptor, and
        // stays live until this synchronous sendmsg returns.
        unsafe {
            let mut control = [0usize; 8];
            let mut msg: libc::msghdr = std::mem::zeroed();
            msg.msg_iov = &mut iov;
            msg.msg_iovlen = 1;
            msg.msg_control = control.as_mut_ptr().cast();
            let n = std::mem::size_of_val(&fd) as u32;
            let bytes = libc::CMSG_SPACE(n);
            assert!(bytes as usize <= std::mem::size_of_val(&control));
            msg.msg_controllen = bytes as _;
            let header = libc::CMSG_FIRSTHDR(&msg);
            (*header).cmsg_level = libc::SOL_SOCKET;
            (*header).cmsg_type = libc::SCM_RIGHTS;
            (*header).cmsg_len = libc::CMSG_LEN(n) as _;
            libc::CMSG_DATA(header)
                .cast::<libc::c_int>()
                .write_unaligned(fd);
            if libc::sendmsg(socket.as_raw_fd(), &msg, libc::MSG_NOSIGNAL) != 1 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }
    // A pending priority control always wins over touch. A partial event
    // cannot hold the service while a reverse or suspension request waits.
    pub(super) fn wait(
        &mut self,
        control: &impl AsRawFd,
        timeout: Duration,
    ) -> io::Result<Option<Event>> {
        let mut fds = [control.as_raw_fd(), self.socket.as_raw_fd()].map(|fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        });
        // SAFETY: the two initialized entries and both descriptors remain live.
        let count = unsafe {
            libc::poll(
                fds.as_mut_ptr(),
                2,
                timeout.as_millis().min(i32::MAX as u128) as i32,
            )
        };
        if count < 0 {
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
        if count <= 0 || fds[0].revents != 0 {
            return Ok(None);
        }
        let n = self.socket.read(&mut self.pending[self.filled..])?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.filled += n;
        if self.filled != self.pending.len() {
            return Ok(None);
        }
        self.filled = 0;
        if usize::from(self.pending[5]) >= SLOTS {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Event::read(&self.pending[..5])
    }
    pub(super) fn convert(
        &mut self,
        rgba: &[u8],
        regions: Option<super::Regions>,
    ) -> io::Result<()> {
        let slot = usize::from(self.pending[5]);
        if slot >= SLOTS {
            return Err(io::ErrorKind::InvalidData.into());
        }
        // SAFETY: the lease owns the entire stride, including the padding
        // beyond the advertised UYVY buffer. Other slots stay untouched.
        let stride =
            unsafe { std::slice::from_raw_parts_mut(self.mapping.add(slot * STRIDE), STRIDE) };
        let (dest, padding) = stride.split_at_mut(uyvy::SIZE);
        for state in &mut self.slots {
            *state = state.changed(regions);
        }
        let update = match self.slots[slot] {
            Slot::Dirty(areas) => Some(areas),
            _ => None,
        };
        self.slots[slot] = Slot::Invalid;
        super::convert(rgba, dest, update)?;
        self.slots[slot] = Slot::Current;
        self.sequence = self.sequence.wrapping_add(1);
        let data = padding
            .first_chunk_mut::<{ panel_packet::DAMAGE_BYTES }>()
            .expect("fixed slot size");
        // Only the current transition goes into the mask. The union above
        // additionally covers older updates missed by this particular slot.
        panel_packet::begin_damage(data, self.sequence, regions.is_none());
        if let Some(areas) = regions {
            for &Area(x, y, w, h) in areas.areas() {
                panel_packet::mark_damage(data, x, y, w, h);
            }
        }
        Ok(())
    }
    pub(super) fn reply(&mut self, changed: bool) -> io::Result<()> {
        self.socket.write_all(&[u8::from(changed)])
    }
}
impl Drop for Channel {
    fn drop(&mut self) {
        // SAFETY: ownership begins only on a successful mmap.
        unsafe {
            libc::munmap(self.mapping.cast(), LENGTH);
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
pub(super) mod tests {
    use super::*;
    use std::{fs::File, os::fd::FromRawFd, os::unix::fs::FileExt};

    pub(in crate::surface) fn offered_frame(socket: &UnixStream) -> File {
        let mut tag = 0u8;
        let mut io = libc::iovec {
            iov_base: std::ptr::addr_of_mut!(tag).cast(),
            iov_len: 1,
        };
        let mut control = [0usize; 8];
        // SAFETY: the iovec and control region live through recvmsg. Only a
        // non-truncated SCM_RIGHTS message can transfer descriptor ownership.
        unsafe {
            let mut msg: libc::msghdr = std::mem::zeroed();
            msg.msg_iov = &mut io;
            msg.msg_iovlen = 1;
            msg.msg_control = control.as_mut_ptr().cast();
            msg.msg_controllen = std::mem::size_of_val(&control) as _;
            assert_eq!(
                libc::recvmsg(socket.as_raw_fd(), &mut msg, libc::MSG_CMSG_CLOEXEC),
                1
            );
            assert_eq!(tag, 1);
            assert_eq!(msg.msg_flags & libc::MSG_CTRUNC, 0);
            let header = libc::CMSG_FIRSTHDR(&msg);
            assert!(!header.is_null());
            assert_eq!((*header).cmsg_level, libc::SOL_SOCKET);
            assert_eq!((*header).cmsg_type, libc::SCM_RIGHTS);
            assert_eq!((*header).cmsg_len as u32, libc::CMSG_LEN(4));
            File::from_raw_fd(
                libc::CMSG_DATA(header)
                    .cast::<libc::c_int>()
                    .read_unaligned(),
            )
        }
    }
    #[test]
    fn damage_is_relative_to_each_retained_slot_and_resets_for_new_content() {
        use avh_panel::draw::Area;
        let (writer, reader) = UnixStream::pair().unwrap();
        let mut channel = Channel::offer(writer).unwrap();
        let frame = offered_frame(&reader);
        let mut rgba = vec![0x76; uyvy::SIZE * 2];
        let mut actual = vec![0; uyvy::SIZE];
        let mut expected = vec![0; uyvy::SIZE];
        for i in 0..15 {
            let x = if i < 7 { 0 } else { 352 };
            let regions = if i == 0 || i == 11 {
                rgba.fill(0xa7);
                None
            } else {
                rgba[x * 4..x * 4 + 16].fill(i as u8);
                Some(super::super::Regions::Control(Area(x as i32, 0, 4, 1)))
            };
            let slot = i % SLOTS;
            channel.pending[5] = slot as u8;
            channel.convert(&rgba, regions).unwrap();
            frame
                .read_exact_at(&mut actual, (slot * STRIDE) as u64)
                .unwrap();
            uyvy::convert(&rgba, &mut expected).unwrap();
            assert!(actual == expected, "slot {slot} iteration {i}");
        }
    }
    #[test]
    fn leased_buffers_catch_up_after_multiple_variable_slider_updates() {
        let (writer, reader) = UnixStream::pair().unwrap();
        let mut channel = Channel::offer(writer).unwrap();
        let frame = offered_frame(&reader);
        let mut rgba = vec![0x76; uyvy::SIZE * 2];
        let mut images = vec![vec![0; uyvy::SIZE]; SLOTS];
        let mut actual = vec![0; uyvy::SIZE];
        let mut reference = vec![0; uyvy::SIZE];
        let mut previous = reference.clone();
        let mut output = reference.clone();
        let mut full_scan = reference.clone();
        let mut sequence = None;
        // One slot is held across two Undo changes and a full frame.
        for (i, slot) in [0, 1, 2, 1, 1, 0, 1, 0, 2, 2, 1, 0, 2, 0, 1]
            .into_iter()
            .enumerate()
        {
            let n = i as i32;
            let graph = Area(100, 105 + 4 * n, 280, 44);
            let controls = if i % 4 == 0 {
                Area(228, 241, 580, 48)
            } else {
                Area(288, 249, 520, 32)
            };
            let damage = match i {
                0 | 9 => {
                    rgba.fill(n as u8);
                    None
                }
                3 | 7 | 12 => Some(Regions::Slider([Area(724, 14, 88, 56), graph, controls])),
                _ => Some(Regions::Curve([graph, controls])),
            };
            if let Some(d) = damage {
                for &Area(x, y, w, h) in d.areas() {
                    for row in y..y + h {
                        let at = 4 * (row * 840 + x) as usize;
                        rgba[at..at + 4 * w as usize].fill((11 * i) as u8);
                    }
                }
            }
            channel.pending[5] = slot as u8;
            channel.convert(&rgba, damage).unwrap();
            uyvy::convert(&rgba, &mut reference).unwrap();
            let mut meta = [0; panel_packet::DAMAGE_BYTES];
            frame
                .read_exact_at(&mut meta, (slot * STRIDE + uyvy::SIZE) as u64)
                .unwrap();
            let mask = panel_packet::damage_mask(Some(&meta), &mut sequence);
            assert_eq!(mask.is_some(), i != 0);
            let size = panel_packet::changes_in(&reference, &previous, &mut output, mask);
            assert_eq!(
                size,
                panel_packet::changes(&reference, &previous, &mut full_scan)
            );
            if let Some(n) = size {
                assert_eq!(&output[..n], &full_scan[..n]);
            }
            previous.copy_from_slice(&reference);
            images[slot].copy_from_slice(&reference);
            for (j, expected) in images.iter().enumerate() {
                frame
                    .read_exact_at(&mut actual, (j * STRIDE) as u64)
                    .unwrap();
                assert!(
                    &actual == expected,
                    "slot {j} changed at frame {i}, selected {slot}"
                );
            }
        }
    }
    #[test]
    fn sealed_frame_remains_readable_and_cannot_be_truncated_or_rewritten() {
        let (writer, reader) = UnixStream::pair().unwrap();
        let mut channel = Channel::offer(writer).unwrap();
        let frame = offered_frame(&reader);
        assert_eq!(frame.metadata().unwrap().len(), LENGTH as u64);
        assert!(frame.set_len(0).is_err());
        assert!(frame.set_len((LENGTH + 1) as u64).is_err());
        assert!(frame.write_at(b"bad", 0).is_err());
        let rgba = (0..uyvy::SIZE * 2).map(|x| x as u8).collect::<Vec<_>>();
        channel.convert(&rgba, None).unwrap();
        for slot in 1..SLOTS {
            channel.pending[5] = slot as u8;
            channel
                .convert(&vec![slot as u8; uyvy::SIZE * 2], None)
                .unwrap();
        }
        channel.pending[5] = SLOTS as u8;
        assert!(channel.convert(&rgba, None).is_err());
        drop(channel);
        let mut actual = vec![0; uyvy::SIZE];
        frame.read_exact_at(&mut actual, 0).unwrap();
        let mut expected = vec![0; uyvy::SIZE];
        uyvy::pairs(&rgba, &mut expected);
        assert!(actual == expected);
    }
    #[test]
    fn partial_packets_yield_to_focus_commands_and_disconnect() {
        let (writer, mut reader) = UnixStream::pair().unwrap();
        let (control, mut priority) = UnixStream::pair().unwrap();
        let mut channel = Channel::offer(writer).unwrap();
        let _frame = offered_frame(&reader);
        reader.write_all(&[1, 99]).unwrap();
        assert_eq!(channel.wait(&control, Duration::ZERO).unwrap(), None);
        reader.write_all(&[0, 4, 0, 2]).unwrap();
        priority.write_all(&[1]).unwrap();
        assert_eq!(channel.wait(&control, Duration::ZERO).unwrap(), None);
        (&control).read_exact(&mut [0]).unwrap();
        assert_eq!(
            channel.wait(&control, Duration::ZERO).unwrap(),
            Some(Event::Down(99, 4))
        );
        assert_eq!(channel.pending[5], 2);
        reader.write_all(&[1, 99, 0, 4, 0, 3]).unwrap();
        assert_eq!(
            channel.wait(&control, Duration::ZERO).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        reader.write_all(&[1, 255, 255, 0, 0, 0]).unwrap();
        assert_eq!(
            channel.wait(&control, Duration::ZERO).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        drop(reader);
        assert_eq!(
            channel.wait(&control, Duration::ZERO).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
    }
}
