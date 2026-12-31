//! One nonblocking video lane per projection lease. The decoder writes a
//! single packed frame, posts a byte and waits for the display owner to copy
//! it. No framebuffer descriptor or display mode crosses this boundary.
use super::mapped::Channel;
use std::{
    fs::File,
    io::{self, Read, Write},
    os::{
        fd::{AsFd, AsRawFd, BorrowedFd},
        unix::{fs::FileExt, net::UnixStream},
    },
};

const FRAME: usize = 840 * 480 * 2;

pub(super) struct Frames {
    stream: Option<UnixStream>,
    file: File,
    pixels: Vec<u8>,
    pub(super) presented: bool,
}

impl Frames {
    #[cfg(target_os = "linux")]
    pub(super) fn offer(socket: UnixStream, format: u8) -> io::Result<Self> {
        use std::os::fd::FromRawFd;
        if !matches!(format, 1 | 2) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        socket.set_nonblocking(true)?;
        // SAFETY: the literal is terminated and ownership transfers once.
        let fd = unsafe {
            libc::memfd_create(
                c"avh-phone".as_ptr(),
                libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let file = unsafe { File::from_raw_fd(fd) };
        file.set_len(FRAME as u64)?;
        let seals = libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_SEAL;
        // SAFETY: only this process owns the new file until sendmsg succeeds.
        if unsafe { libc::fcntl(fd, libc::F_ADD_SEALS, seals) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Channel::send_fd(&socket, file.as_raw_fd(), format)?;
        Ok(Self {
            stream: Some(socket),
            file,
            pixels: vec![0; FRAME],
            presented: false,
        })
    }
    #[cfg(not(target_os = "linux"))]
    pub(super) fn offer(_: UnixStream, _: u8) -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub(super) fn wake(&self) -> Option<BorrowedFd<'_>> {
        self.stream.as_ref().map(AsFd::as_fd)
    }

    pub(super) fn step(&mut self, show: impl FnOnce(&[u8]) -> io::Result<()>) -> io::Result<()> {
        let Some(socket) = self.stream.as_mut() else {
            return Ok(());
        };
        let mut notice = [0];
        match socket.read(&mut notice) {
            Ok(1) if notice == [1] => {
                // Snapshot through the file API. This remains safe even if
                // a broken writer changes its mapping before acknowledgement.
                self.file.read_exact_at(&mut self.pixels, 0)?;
                show(&self.pixels)?;
                socket.write_all(&[1])?;
                self.presented = true;
                Ok(())
            }
            Ok(0) if self.presented => {
                // Decoder drained. The owner may still be draining ALSA.
                self.stream = None;
                Ok(())
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(()),
            Ok(_) => Err(io::ErrorKind::InvalidData.into()),
            Err(e) => Err(e),
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::super::mapped::tests::offered_frame;
    use super::*;

    #[test]
    fn sealed_frame_ack_follows_the_copy_and_stop_revokes_the_mapping() {
        let (service, mut decoder) = UnixStream::pair().unwrap();
        let mut frames = Frames::offer(service, 1).unwrap();
        let image = offered_frame(&decoder);
        assert_eq!(image.metadata().unwrap().len(), FRAME as u64);
        assert!(image.set_len(0).is_err());
        assert!(image.set_len(FRAME as u64 + 1).is_err());
        decoder.set_nonblocking(true).unwrap();
        frames.step(|_| panic!("no submitted frame")).unwrap();
        let mut ack = [0];
        for n in [5, 255, 10] {
            image.write_all_at(&[n], (FRAME - 1) as u64).unwrap();
            decoder.write_all(&[1]).unwrap();
            frames
                .step(|pixels| {
                    assert_eq!(pixels[FRAME - 1], n);
                    assert_eq!(
                        decoder.read(&mut ack).unwrap_err().kind(),
                        io::ErrorKind::WouldBlock
                    );
                    Ok(())
                })
                .unwrap();
            decoder.read_exact(&mut ack).unwrap();
            assert_eq!(ack, [1]);
        }
        drop(frames);
        assert_eq!(decoder.read(&mut ack).unwrap(), 0);
        // An orphaned staging buffer can never change the next session.
        image.write_all_at(&[3], 0).unwrap();
        let (second, decoder) = UnixStream::pair().unwrap();
        let _next = Frames::offer(second, 1).unwrap();
        let mut byte = [42];
        offered_frame(&decoder).read_exact_at(&mut byte, 0).unwrap();
        assert_eq!(byte, [0]);
    }

    #[test]
    fn reject_bad_format_and_never_acknowledge_failed_presentation() {
        let (service, _) = UnixStream::pair().unwrap();
        assert!(Frames::offer(service, 3).is_err());
        for notice in [0, 1, 2] {
            let (service, mut decoder) = UnixStream::pair().unwrap();
            let mut frames = Frames::offer(service, 1).unwrap();
            let _image = offered_frame(&decoder);
            decoder.write_all(&[notice]).unwrap();
            assert!(frames
                .step(|_| {
                    assert_eq!(notice, 1);
                    Err(io::ErrorKind::BrokenPipe.into())
                })
                .is_err());
            assert!(!frames.presented);
            drop(frames);
            assert_eq!(decoder.read(&mut [0]).unwrap(), 0);
        }
    }
}
