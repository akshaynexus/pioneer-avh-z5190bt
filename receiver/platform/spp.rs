#![no_std]
//! ARM shared library for linking into a vendor Bluetooth application build.
//! No process injection, replacement of its pairing logic or independent UART.
#![allow(dead_code)]
mod profiles;
use core::{
    ffi::c_int,
    ptr::{addr_of, copy_nonoverlapping},
};
use profiles::{profile, HEADER, PATH, TRUSTED};
#[repr(C)]
struct Local {
    family: u16,
    path: [u8; 108],
}
#[repr(C)]
pub struct Connected {
    selected: u8,
    trust: u8,
    local: [u8; 6],
    remote: [u8; 6],
}
#[repr(C)]
struct Request {
    magic: [u8; 4],
    link: Connected,
}
const _: () = assert!(core::mem::size_of::<Request>() == 18);
extern "C" {
    fn socket(domain: c_int, kind: c_int, protocol: c_int) -> c_int;
    fn connect(fd: c_int, addr: *const Local, len: u32) -> c_int;
    fn close(fd: c_int) -> c_int;
    fn send(fd: c_int, buf: *const u8, len: usize, flags: c_int) -> isize;
    fn recv(fd: c_int, buf: *mut u8, len: usize, flags: c_int) -> isize;
    fn read(fd: c_int, buf: *mut u8, len: usize) -> isize;
    fn write(fd: c_int, buf: *const u8, len: usize) -> isize;
    fn poll(fds: *mut Watch, count: usize, timeout: c_int) -> c_int;
    fn fcntl(fd: c_int, op: c_int, ...) -> c_int;
    fn isatty(fd: c_int) -> c_int;
    fn __errno_location() -> *const c_int;
    fn BtSppActiveServerReq(
        id_len: u16,
        id: *const u8,
        name_len: u16,
        name: *const u8,
        port_len: u16,
        port: *const u8,
    ) -> c_int;
    fn BtSppDataSendReq(handle: u8, size: u16, data: *const u8) -> c_int;
}
const MSG_NOSIGNAL: c_int = 0x4000;
const MSG_DONTWAIT: c_int = 0x40;

/// Invoked one at a time by the Bluetooth application's own ready callback.
/// Zero means queued only. Wait for the existing ActiveServerCfm callback.
#[no_mangle]
pub extern "C" fn avh_spp_register(selected: u8) -> c_int {
    let Some((id, name)) = profile(selected) else {
        return -1;
    };
    // SAFETY: stock 8.11 copies each length-delimited byte array synchronously.
    unsafe {
        BtSppActiveServerReq(
            16,
            id.as_ptr(),
            name.len() as u16,
            name.as_ptr(),
            6,
            b"SPPCOM".as_ptr(),
        )
    }
}
/// Invoke only from the authorized connect event. The protected parent
/// directory and the receiving end's peer check confine the session to the
/// platform's Bluetooth application and its dedicated service.
/// # Safety
/// The application supplies a valid, initialized Connected for this event.
#[no_mangle]
pub unsafe extern "C" fn avh_spp_open(event: *const Connected) -> c_int {
    if event.is_null() {
        return -1;
    }
    let e = &*event;
    if e.trust != TRUSTED
        || profile(e.selected).is_none()
        || e.local == e.remote
        || e.local == [0; 6]
        || e.remote == [0; 6]
    {
        return -1;
    }
    let mut addr = Local {
        family: 1,
        path: [0; 108],
    };
    copy_nonoverlapping(PATH.as_ptr(), addr.path.as_mut_ptr(), PATH.len());
    let fd = socket(1, 1 | 0x80000, 0);
    if fd < 0 {
        return -1;
    }
    let header = Request {
        magic: HEADER,
        link: Connected {
            selected: e.selected,
            trust: e.trust,
            local: e.local,
            remote: e.remote,
        },
    };
    if connect(fd, addr_of!(addr), 2 + PATH.len() as u32) < 0
        || send(fd, addr_of!(header).cast(), 18, MSG_NOSIGNAL) != 18
    {
        close(fd);
        return -1;
    }
    fd
}
/// Forward the exact payload of the authorized receive callback. On a positive
/// short write keep the remaining bytes pending until POLLOUT. Zero means retry.
/// # Safety
/// The application owns fd and provides len initialized bytes.
#[no_mangle]
pub unsafe extern "C" fn avh_spp_receive(fd: c_int, data: *const u8, len: u16) -> c_int {
    if fd < 0 || data.is_null() || len == 0 {
        return -1;
    }
    let n = send(fd, data, len as usize, MSG_NOSIGNAL | MSG_DONTWAIT);
    if n < 0 && matches!(*__errno_location(), 4 | 11) {
        0
    } else {
        n as c_int
    }
}
/// Call on POLLIN, then only after a successful SPP send confirmation. Any
/// error closes the session at the caller. A rejected chunk is never skipped.
/// # Safety
/// The caller owns this local session and its matching SPP connection handle.
#[no_mangle]
pub unsafe extern "C" fn avh_spp_transmit(fd: c_int, handle: u8) -> c_int {
    if fd < 0 {
        return -1;
    }
    let mut buf = [0u8; 384];
    let n = recv(fd, buf.as_mut_ptr(), buf.len(), MSG_DONTWAIT);
    if n < 0 && matches!(*__errno_location(), 4 | 11) {
        return 0;
    }
    if n <= 0 || BtSppDataSendReq(handle, n as u16, buf.as_ptr()) != 0 {
        return -1;
    }
    n as c_int
}
/// # Safety
/// The caller must relinquish ownership of the corresponding descriptor once.
#[no_mangle]
pub unsafe extern "C" fn avh_spp_close(fd: c_int) {
    if fd >= 0 {
        close(fd);
    }
}

#[repr(C)]
struct Watch {
    fd: c_int,
    events: i16,
    revents: i16,
}
#[derive(Default)]
struct Flow {
    start: usize,
    end: usize,
}
impl Flow {
    fn pending(&self) -> bool {
        self.start < self.end
    }
}
/// Some builds route the SPP data to a raw pseudo-terminal owned by the
/// stack. Bridge that authorized descriptor without opening named devices or
/// changing the terminal's attributes. One bounded buffer per direction keeps
/// backpressure independent when an endpoint is slow.
/// # Safety
/// An application worker exclusively borrows both descriptors until return.
/// The session and raw serial port must belong to the same authorized link.
#[no_mangle]
pub unsafe extern "C" fn avh_spp_relay(session: c_int, port: c_int) -> c_int {
    if port < 0 || session < 0 || session == port || isatty(port) != 1 {
        return -1;
    }
    let flags = fcntl(port, 3);
    if flags < 0 || flags & 0x800 == 0 {
        return -1;
    }
    let mut streams = [Flow::default(), Flow::default()];
    let mut bytes = [[0u8; 2048]; 2];
    let mut ends = [
        Watch {
            fd: session,
            events: 0,
            revents: 0,
        },
        Watch {
            fd: port,
            events: 0,
            revents: 0,
        },
    ];
    loop {
        for i in 0..2 {
            ends[i].events = if streams[i].pending() { 0 } else { 1 };
            if streams[1 - i].pending() {
                ends[i].events |= 4
            }
        }
        if poll(ends.as_mut_ptr(), 2, -1) < 0 {
            if *__errno_location() == 4 {
                continue;
            }
            return -1;
        }
        for i in 0..2 {
            let events = ends[i].revents;
            if events & 32 != 0 {
                return -1;
            }
            if events & 4 != 0 && streams[1 - i].pending() {
                let flow = &mut streams[1 - i];
                let Some(b) = bytes[1 - i].get(flow.start..flow.end) else {
                    return -1;
                };
                let n = if i == 0 {
                    send(session, b.as_ptr(), b.len(), MSG_NOSIGNAL | MSG_DONTWAIT)
                } else {
                    write(port, b.as_ptr(), b.len())
                };
                if n > 0 {
                    flow.start += n as usize
                } else if n == 0 || !matches!(*__errno_location(), 4 | 11) {
                    return -1;
                }
            }
        }
        for i in 0..2 {
            let events = ends[i].revents;
            if events & 1 != 0 && !streams[i].pending() {
                let b = &mut bytes[i];
                let n = if i == 0 {
                    recv(session, b.as_mut_ptr(), b.len(), MSG_DONTWAIT)
                } else {
                    read(port, b.as_mut_ptr(), b.len())
                };
                if n > 0 {
                    streams[i].start = 0;
                    streams[i].end = n as usize
                } else if n == 0 {
                    return 0;
                } else if !matches!(*__errno_location(), 4 | 11) {
                    return -1;
                }
            } else if events & (8 | 16) != 0 && !streams[i].pending() {
                return if events & 8 != 0 { -1 } else { 0 };
            }
        }
    }
}
