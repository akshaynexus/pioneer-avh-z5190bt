#![no_std]
//! Shared library linked against the 8.11 ARM hard-float GStreamer ABI.
//! A display owner supplies its sink or appsrc. This module cannot open the
//! hardware sink, gain video focus, or change an existing source's routing.
use core::ffi::{c_char, c_int, c_void};
use core::ptr::{addr_of_mut, null};
type Handle = *mut c_void;
const SIZE: u32 = 840 * 480 * 2;
const ENDPOINT: &[u8] = b"/var/run/avh-material/panel.sock\0";
const _: () = assert!(ENDPOINT.len() <= 108);
// Only the public prefix up to duration of the GStreamer 0.10 ARM buffer.
#[repr(C)]
struct Buffer {
    mini: [u32; 4],
    data: *mut u8,
    len: u32,
    pts: u64,
    duration: u64,
}
const _: () =
    assert!(core::mem::offset_of!(Buffer, data) == 16 && core::mem::offset_of!(Buffer, pts) == 24);
#[repr(C)]
struct Local {
    family: u16,
    path: [u8; 108],
}
extern "C" {
    fn socket(domain: c_int, kind: c_int, protocol: c_int) -> c_int;
    fn setsockopt(fd: c_int, level: c_int, key: c_int, p: *const i32, n: u32) -> c_int;
    fn getsockopt(fd: c_int, level: c_int, key: c_int, p: *mut u32, n: *mut u32) -> c_int;
    fn connect(fd: c_int, p: *const Local, n: u32) -> c_int;
    fn geteuid() -> u32;
    fn send(fd: c_int, p: *const u8, n: usize, flags: c_int) -> isize;
    fn recv(fd: c_int, p: *mut u8, n: usize, flags: c_int) -> isize;
    fn close(fd: c_int) -> c_int;
    fn g_type_check_instance_is_a(o: Handle, ty: u32) -> c_int;
    fn g_object_set(o: Handle, first: *const c_char, ...);
    fn gst_bin_get_type() -> u32;
    fn gst_element_get_type() -> u32;
    fn gst_object_get_parent(item: Handle) -> Handle;
    fn gst_object_unref(item: Handle);
    fn gst_bin_add(bin: Handle, element: Handle) -> c_int;
    fn gst_bin_remove(bin: Handle, element: Handle) -> c_int;
    fn gst_element_factory_make(name: *const c_char, instance: *const c_char) -> Handle;
    fn gst_element_link(source: Handle, sink: Handle) -> c_int;
    fn gst_element_get_state(
        element: Handle,
        state: *mut c_int,
        pending: *mut c_int,
        timeout: u64,
    ) -> c_int;
    fn gst_app_src_get_type() -> u32;
    fn gst_app_src_set_caps(src: Handle, caps: Handle);
    fn gst_app_src_set_max_bytes(src: Handle, bytes: u64);
    fn gst_app_src_get_current_level_bytes(src: Handle) -> u64;
    fn gst_app_src_push_buffer(src: Handle, buf: *mut Buffer) -> c_int;
    fn gst_caps_from_string(s: *const c_char) -> Handle;
    fn gst_caps_unref(caps: Handle);
    fn gst_buffer_try_new_and_alloc(n: u32) -> *mut Buffer;
    fn gst_mini_object_unref(buf: *mut Buffer);
}
unsafe fn valid(source: Handle) -> bool {
    !source.is_null() && g_type_check_instance_is_a(source, gst_app_src_get_type()) != 0
}
/// # Safety
/// The owner holds a valid GObject reference and serializes all video calls.
#[no_mangle]
pub unsafe extern "C" fn avh_video_configure(src: Handle, stride: u32) -> c_int {
    if !valid(src) {
        return -1;
    }
    let text=match stride{
        840=>c"video/x-raw-yuv,format=(fourcc)UYVY,width=(int)840,height=(int)480,stride=(int)840,pixel-aspect-ratio=(fraction)1/1,framerate=(fraction)30/1",
        1680=>c"video/x-raw-yuv,format=(fourcc)UYVY,width=(int)840,height=(int)480,stride=(int)1680,pixel-aspect-ratio=(fraction)1/1,framerate=(fraction)30/1",
        _=>return -1,
    };
    let caps = gst_caps_from_string(text.as_ptr());
    if caps.is_null() {
        return -4;
    }
    gst_app_src_set_caps(src, caps);
    gst_caps_unref(caps);
    gst_app_src_set_max_bytes(src, SIZE as u64);
    // Live, timestamped buffers. Never block the owner on a full pipeline.
    g_object_set(
        src,
        c"format".as_ptr(),
        3i32,
        c"block".as_ptr(),
        0i32,
        c"is-live".as_ptr(),
        1i32,
        null::<c_char>(),
    );
    0
}
/// # Safety
/// Both arguments are live GStreamer objects from the display owner. The
/// owner provides a stopped bin with its already assigned video sink.
/// The returned source is borrowed and lives as long as that bin.
#[no_mangle]
pub unsafe extern "C" fn avh_video_connect(bin: Handle, sink: Handle, stride: u32) -> Handle {
    let none = core::ptr::null_mut();
    if bin.is_null()
        || sink.is_null()
        || !matches!(stride, 840 | 1680)
        || g_type_check_instance_is_a(bin, gst_bin_get_type()) == 0
        || g_type_check_instance_is_a(sink, gst_element_get_type()) == 0
    {
        return none;
    }
    let parent = gst_object_get_parent(sink);
    if parent.is_null() {
        return none;
    }
    let same = parent == bin;
    gst_object_unref(parent);
    if !same {
        return none;
    }
    for element in [bin, sink] {
        let mut state = 0;
        let mut pending = 0;
        // Require GST_STATE_CHANGE_SUCCESS, NULL and no pending transition.
        if gst_element_get_state(element, &mut state, &mut pending, 0) != 1
            || state != 1
            || pending != 0
        {
            return none;
        }
    }
    let source = gst_element_factory_make(c"appsrc".as_ptr(), c"avh-material".as_ptr());
    if source.is_null() {
        return none;
    }
    if avh_video_configure(source, stride) != 0 || gst_bin_add(bin, source) == 0 {
        gst_object_unref(source);
        return none;
    }
    if gst_element_link(source, sink) == 0 {
        gst_bin_remove(bin, source);
        return none;
    }
    source
}
unsafe fn transfer(fd: c_int, src: Handle, packet: &[u8; 9], pts: u64) -> c_int {
    let mut address = Local {
        family: 1,
        path: [0; 108],
    };
    // The endpoint length is bounded at compile time above.
    core::ptr::copy_nonoverlapping(ENDPOINT.as_ptr(), address.path.as_mut_ptr(), ENDPOINT.len());
    let timeout = [2i32, 0i32];
    let mut cred = [0u32; 3];
    let mut len = 12;
    if setsockopt(fd, 1, 20, timeout.as_ptr(), 8) != 0
        || setsockopt(fd, 1, 21, timeout.as_ptr(), 8) != 0
        || connect(fd, &address, (2 + ENDPOINT.len()) as u32) != 0
        || getsockopt(fd, 1, 17, cred.as_mut_ptr(), &mut len) != 0
        || len != 12
        || cred[1] != geteuid()
        || send(fd, packet.as_ptr(), packet.len(), 0x4000) != 9
    {
        return -3;
    }
    let mut n = 0u32;
    if recv(fd, addr_of_mut!(n).cast(), 4, 0x100) != 4 {
        return -3;
    }
    if n == 0 {
        return if packet[4] == 6 { -3 } else { 0 };
    }
    if n != SIZE || matches!(packet[4], 5 | 7) || src.is_null() {
        return -3;
    }
    let buffer = gst_buffer_try_new_and_alloc(n);
    if buffer.is_null() {
        return -4;
    }
    // GstBuffer owns this allocation until push_buffer takes its reference.
    if (*buffer).len != SIZE
        || (*buffer).data.is_null()
        || recv(fd, (*buffer).data, SIZE as usize, 0x100) != SIZE as isize
    {
        gst_mini_object_unref(buffer);
        return -3;
    }
    (*buffer).pts = pts;
    (*buffer).duration = 33_333_333;
    if gst_app_src_push_buffer(src, buffer) == 0 {
        1
    } else {
        -4
    }
}
/// # Safety
/// The supplied appsrc must be configured and borrowed from the owner. It
/// may be null only to give up focus. Call on a serialized rendering worker.
#[no_mangle]
pub unsafe extern "C" fn avh_video_send(
    src: Handle,
    event: u32,
    x: u16,
    y: u16,
    pts: u64,
) -> c_int {
    if event > 7 || x >= 840 || y >= 480 || (!matches!(event, 1..=3) && (x != 0 || y != 0)) {
        return -1;
    }
    if !matches!(event, 5 | 7) {
        if !valid(src) || pts == u64::MAX {
            return -1;
        }
        if gst_app_src_get_current_level_bytes(src) >= SIZE as u64 {
            return -2;
        }
    }
    let fd = socket(1, 1 | 0x80000, 0);
    if fd < 0 {
        return -3;
    }
    let [xl, xh] = x.to_le_bytes();
    let [yl, yh] = y.to_le_bytes();
    let result = transfer(fd, src, &[1, b'y', 0, 0, event as u8, xl, xh, yl, yh], pts);
    close(fd);
    result
}
