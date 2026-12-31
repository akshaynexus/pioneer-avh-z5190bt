//! Optional sealed memfd transport for the 32-bit Pioneer GStreamer owner.
//! The 8.11 C library predates memfd_create. Only the panel creates files.
use super::*;
use core::{
    ptr::null_mut,
    sync::atomic::{AtomicU32, Ordering},
};

const SLOTS: usize = 3;
// Each slot can be unmapped independently, including on 64 KiB ARM pages.
const STRIDE: usize = (SIZE as usize).next_multiple_of(65536);
const LENGTH: usize = STRIDE * SLOTS;

#[repr(C)]
pub struct Session {
    mapping: *mut u8,
    fd: c_int,
    pool: [*mut Buffer; SLOTS],
}
#[repr(C)]
struct IoVec {
    base: *mut u8,
    len: usize,
}
#[repr(C)]
struct Rights {
    len: usize,
    level: c_int,
    kind: c_int,
    fd: c_int,
}
#[repr(C)]
struct Message {
    addr: *mut u8,
    addr_len: u32,
    iov: *mut IoVec,
    count: usize,
    control: *mut Rights,
    bytes: usize,
    flags: c_int,
}
const _: () = assert!(size_of::<Message>() == 28 && size_of::<Rights>() == 16);
extern "C" {
    fn gst_buffer_new() -> *mut Buffer;
    fn gst_mini_object_weak_ref(
        buffer: *mut Buffer,
        notify: unsafe extern "C" fn(*mut u8, *mut Buffer),
        data: *mut u8,
    );
    fn gst_mini_object_ref(buffer: *mut Buffer) -> *mut Buffer;
    fn recvmsg(fd: c_int, msg: *mut Message, flags: c_int) -> isize;
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    fn lseek(fd: c_int, offset: i32, whence: c_int) -> i32;
    fn mmap(addr: *mut u8, n: usize, prot: c_int, flags: c_int, fd: c_int, off: i32) -> *mut u8;
    fn munmap(addr: *mut u8, n: usize) -> c_int;
}

unsafe fn offer(fd: c_int) -> *mut u8 {
    if !connect_panel(fd) || send(fd, [1, b'm', SLOTS as u8, 0].as_ptr(), 4, 0x4000) != 4 {
        return null_mut();
    }
    let mut ready = 0u8;
    let mut iov = IoVec {
        base: &mut ready,
        len: 1,
    };
    let mut rights = Rights {
        len: 0,
        level: 0,
        kind: 0,
        fd: -1,
    };
    let mut msg = Message {
        addr: null_mut(),
        addr_len: 0,
        iov: &mut iov,
        count: 1,
        control: &mut rights,
        bytes: size_of::<Rights>(),
        flags: 0,
    };
    // MSG_CMSG_CLOEXEC. Exactly one SCM_RIGHTS descriptor fits this buffer.
    if recvmsg(fd, &mut msg, 0x4000_0000) != 1
        || rights.level != 1
        || rights.kind != 1
        || rights.fd < 0
    {
        return null_mut();
    }
    let file = rights.fd;
    // Require SEAL, SHRINK, GROW and FUTURE_WRITE before trusting the size.
    let seals = fcntl(file, 1034);
    let mapping = if ready == 1
        && msg.flags & 8 == 0
        && rights.len == size_of::<Rights>()
        && seals >= 0
        && seals & 0x17 == 0x17
        && lseek(file, 0, 2) == LENGTH as i32
    {
        mmap(null_mut(), LENGTH, 1, 1, file, 0)
    } else {
        null_mut()
    };
    close(file);
    if mapping as isize == -1 {
        null_mut()
    } else {
        mapping
    }
}

/// # Safety
/// The session must be zero-initialized and owned by one serialized worker.
#[no_mangle]
pub unsafe extern "C" fn avh_video_session_clear(link: *mut Session) {
    if !link.is_null() && !(*link).mapping.is_null() {
        for (i, slot) in (*link).pool.iter_mut().enumerate() {
            if slot.is_null() {
                munmap((*link).mapping.add(i * STRIDE), STRIDE);
            } else {
                gst_mini_object_unref(*slot);
                *slot = null_mut();
            }
        }
        close((*link).fd);
        (*link).mapping = null_mut();
        (*link).fd = -1;
    }
}

// The library stays loaded until the pipeline releases all outstanding
// buffers. A retained buffer may outlive the session and its file descriptor.
unsafe extern "C" fn release_slot(data: *mut u8, _finalized: *mut Buffer) {
    munmap(data, STRIDE);
}

// Each slot has one reference held by the session. Only a slot with no
// downstream references may be returned to the producer. GStreamer 0.10's
// GST_MINI_OBJECT_REFCOUNT_VALUE reads the atomic gint at byte 4 on ARM.
// is_writable() always says no for these intentionally read-only buffers.
unsafe fn acquire(link: &mut Session) -> Option<(u8, *mut Buffer)> {
    for (index, slot) in link.pool.iter_mut().enumerate() {
        if slot.is_null() {
            let buffer = gst_buffer_new();
            if buffer.is_null() {
                return None;
            }
            let data = link.mapping.add(index * STRIDE);
            (*buffer).data = data;
            (*buffer).len = SIZE;
            // GST_MINI_OBJECT_FLAG_READONLY, at byte 8 in the 8.11 ABI.
            // gst_buffer_new() leaves malloc_data null. GStreamer copies
            // on write and only the last unref releases this mapped range.
            (*buffer).mini[2] |= 1;
            gst_mini_object_weak_ref(buffer, release_slot, data);
            *slot = buffer;
        }
        let refs = AtomicU32::from_ptr(core::ptr::addr_of_mut!((**slot).mini[1]));
        if refs.load(Ordering::Acquire) == 1 {
            return Some((index as u8, *slot));
        }
    }
    None
}
unsafe fn present(link: &mut Session, src: Handle, event: u32, x: u16, y: u16, pts: u64) -> c_int {
    // Apply backpressure before committing a touch, so a retry cannot
    // accidentally repeat a completed edit. Priority releases always pass.
    let (slot, buffer) = if matches!(event, 5 | 7) {
        (0, null_mut())
    } else {
        let Some((i, b)) = acquire(link) else {
            return -2;
        };
        if (*b).len != SIZE
            || (*b).data != link.mapping.add(i as usize * STRIDE)
            || (*b).mini[2] & 1 == 0
        {
            return -4;
        }
        (i, b)
    };
    let [xl, xh] = x.to_le_bytes();
    let [yl, yh] = y.to_le_bytes();
    let packet = [event as u8, xl, xh, yl, yh, slot];
    let mut changed = 0u8;
    if send(link.fd, packet.as_ptr(), packet.len(), 0x4000) != packet.len() as isize
        || recv(link.fd, &mut changed, 1, 0) != 1
    {
        return -3;
    }
    if changed == 0 {
        return if event == 6 { -3 } else { 0 };
    }
    if changed != 1 || matches!(event, 5 | 7) || src.is_null() {
        return -3;
    }
    // The producer has filled this exact slot. No frame-sized memcpy.
    push(src, gst_mini_object_ref(buffer), pts)
}

/// # Safety
/// The session must be zero-initialized and serialized. The source has
/// the same lifetime and focus requirements as avh_video_send.
#[no_mangle]
pub unsafe extern "C" fn avh_video_session_send(
    link: *mut Session,
    src: Handle,
    event: u32,
    x: u16,
    y: u16,
    pts: u64,
) -> c_int {
    if link.is_null() {
        return -1;
    }
    let checked = validate(src, event, x, y, pts);
    if checked != 0 {
        return checked;
    }
    if (*link).mapping.is_null() && event == 6 {
        let fd = socket(1, 1 | 0x80000, 0);
        if fd >= 0 {
            let mapping = offer(fd);
            if mapping.is_null() {
                close(fd);
            } else {
                *link = Session {
                    mapping,
                    fd,
                    pool: [null_mut(); SLOTS],
                };
            }
        }
    }
    // Old kernels and old panel services still get the original byte path.
    // Never resend an event after a transport failure.
    if (*link).mapping.is_null() {
        return avh_video_send(src, event, x, y, pts);
    }
    let result = present(&mut *link, src, event, x, y, pts);
    if result < -2 || matches!(event, 5 | 7) {
        avh_video_session_clear(link);
    }
    result
}
