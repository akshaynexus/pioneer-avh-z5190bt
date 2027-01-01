#![no_std]
//! Shared library linked against the 8.11 ARM hard-float GStreamer ABI.
//! A display owner supplies its sink or appsrc. This module cannot open the
//! hardware sink, gain video focus, or change an existing source's routing.
use core::ffi::{c_char, c_int, c_void};
use core::ptr::{addr_of_mut, null};
mod video_h264;
mod video_map;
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
    fn g_object_set_data(o: Handle, key: *const c_char, value: Handle);
    fn g_object_get_data(o: Handle, key: *const c_char) -> Handle;
    fn snprintf(buf: *mut c_char, len: usize, format: *const c_char, ...) -> c_int;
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
    avh_video_configure_fps(src, stride, 30)
}

/// # Safety
/// The caller owns a stopped, dedicated raw appsrc. Only select a rate
/// supported by the assigned sink. Its owner supplies running timestamps.
#[no_mangle]
pub unsafe extern "C" fn avh_video_configure_fps(src: Handle, stride: u32, fps: u32) -> c_int {
    if !valid(src)
        || !video_h264::stream(src).is_null()
        || !matches!(stride, 840 | 1680)
        || !matches!(fps, 30 | 60)
    {
        return -1;
    }
    let mut text = [0; 192];
    let n = snprintf(text.as_mut_ptr(), text.len(),
        c"video/x-raw-yuv,format=(fourcc)UYVY,width=(int)840,height=(int)480,stride=(int)%u,pixel-aspect-ratio=(fraction)1/1,framerate=(fraction)%u/1".as_ptr(),
        stride, fps);
    if n <= 0 || n as usize >= text.len() {
        return -4;
    }
    let caps = gst_caps_from_string(text.as_ptr());
    if caps.is_null() {
        return -4;
    }
    // GINT_TO_POINTER-style integer tag, never dereferenced. Keep it on
    // the source so independent owners cannot change each other's cadence.
    g_object_set_data(
        src,
        c"avh-material-fps".as_ptr(),
        core::ptr::without_provenance_mut(fps as usize),
    );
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
unsafe fn stopped_destination(bin: Handle, sink: Handle) -> bool {
    if bin.is_null()
        || sink.is_null()
        || g_type_check_instance_is_a(bin, gst_bin_get_type()) == 0
        || g_type_check_instance_is_a(sink, gst_element_get_type()) == 0
    {
        return false;
    }
    let parent = gst_object_get_parent(sink);
    if parent.is_null() {
        return false;
    }
    let same = parent == bin;
    gst_object_unref(parent);
    if !same {
        return false;
    }
    for element in [bin, sink] {
        let mut state = 0;
        let mut pending = 0;
        // Require GST_STATE_CHANGE_SUCCESS, NULL and no pending transition.
        if gst_element_get_state(element, &mut state, &mut pending, 0) != 1
            || state != 1
            || pending != 0
        {
            return false;
        }
    }
    true
}
/// # Safety
/// Both arguments must be live objects owned by the caller. The source
/// belongs to the bin and expires with it.
#[no_mangle]
pub unsafe extern "C" fn avh_video_connect(bin: Handle, sink: Handle, stride: u32) -> Handle {
    let none = core::ptr::null_mut();
    if !matches!(stride, 840 | 1680) || !stopped_destination(bin, sink) {
        return none;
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
unsafe fn connect_panel(fd: c_int) -> bool {
    let mut address = Local {
        family: 1,
        path: [0; 108],
    };
    // The endpoint length is bounded at compile time above.
    core::ptr::copy_nonoverlapping(ENDPOINT.as_ptr(), address.path.as_mut_ptr(), ENDPOINT.len());
    let timeout = [2i32, 0i32];
    let mut cred = [0u32; 3];
    let mut len = 12;
    setsockopt(fd, 1, 20, timeout.as_ptr(), 8) == 0
        && setsockopt(fd, 1, 21, timeout.as_ptr(), 8) == 0
        && connect(fd, &address, (2 + ENDPOINT.len()) as u32) == 0
        && getsockopt(fd, 1, 17, cred.as_mut_ptr(), &mut len) == 0
        && len == 12
        && cred[1] == geteuid()
}
unsafe fn transfer(fd: c_int, src: Handle, packet: &[u8; 9], pts: u64) -> c_int {
    if !connect_panel(fd) || send(fd, packet.as_ptr(), packet.len(), 0x4000) != 9 {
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
    push(src, buffer, pts)
}
unsafe fn push(src: Handle, buffer: *mut Buffer, pts: u64) -> c_int {
    (*buffer).pts = pts;
    (*buffer).duration = match g_object_get_data(src, c"avh-material-fps".as_ptr()).addr() {
        60 => 16_666_666,
        _ => 33_333_333,
    };
    if gst_app_src_push_buffer(src, buffer) == 0 {
        1
    } else {
        -4
    }
}
unsafe fn validate(src: Handle, event: u32, x: u16, y: u16, pts: u64) -> c_int {
    if event > 7 || x >= 840 || y >= 480 || (!matches!(event, 1..=3) && (x != 0 || y != 0)) {
        return -1;
    }
    if !matches!(event, 5 | 7) {
        if !valid(src) || !video_h264::stream(src).is_null() || pts == u64::MAX {
            return -1;
        }
        if gst_app_src_get_current_level_bytes(src) >= SIZE as u64 {
            return -2;
        }
    }
    0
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
    let result = validate(src, event, x, y, pts);
    if result != 0 {
        return result;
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

// H.264 projection uses a separate, short-lived owner bin. It must never
// reconfigure the raw Material source or take over Pioneer's ScreenStream.
extern "C" {
    fn access(path: *const c_char, mode: c_int) -> c_int;
    fn __xstat64(version: c_int, path: *const c_char, stat: *mut u64) -> c_int;
    fn gst_element_factory_find(name: *const c_char) -> Handle;
    fn gst_element_factory_can_sink_any_caps(factory: Handle, caps: Handle) -> c_int;
    fn gst_element_factory_can_src_any_caps(factory: Handle, caps: Handle) -> c_int;
    fn gst_element_get_factory(element: Handle) -> Handle;
}
unsafe fn has_vpu() -> bool {
    // 8.11 ARM glibc stat64 has st_mode at byte 16, and takes 104 bytes.
    // Do not open the device here. OpenMAX owns its instance and mappings.
    let mut st = [0u64; 13];
    access(c"/sys/module/vpu".as_ptr(), 0) == 0
        && access(c"/sys/module/vpu/parameters/vm".as_ptr(), 0) != 0
        && __xstat64(3, c"/dev/vpu".as_ptr(), st.as_mut_ptr()) == 0
        && st[2] & 0xf000 == 0x2000
        && access(c"/dev/vpu".as_ptr(), 6) == 0
        && access(c"/usr/lib/libomxvpu.so".as_ptr(), 4) == 0
        && access(c"/.omxregister".as_ptr(), 4) == 0
}

/// # Safety
/// Call after gst_init. Flags describe registered formats and prerequisites
/// only. The owner observes playback and error messages on its own bus.
#[no_mangle]
pub unsafe extern "C" fn avh_h264_probe(width: u32, fps: u32) -> u32 {
    let input = video_h264::caps(width, fps);
    if input.is_null() {
        return 0;
    }
    let output = gst_caps_from_string(c"video/x-raw-yuv,format=(fourcc)UYVY".as_ptr());
    let mut flags = 0;
    for (name, sink, source, flag) in [
        (c"h264parse", input, input, 1),
        (c"omx_h264dec", input, output, 2),
        (c"omx_videosink", output, core::ptr::null_mut(), 4),
    ] {
        let factory = gst_element_factory_find(name.as_ptr());
        if !factory.is_null() {
            if !output.is_null()
                && gst_element_factory_can_sink_any_caps(factory, sink) != 0
                && (source.is_null() || gst_element_factory_can_src_any_caps(factory, source) != 0)
            {
                flags |= flag;
            }
            gst_object_unref(factory);
        }
    }
    gst_caps_unref(input);
    if !output.is_null() {
        gst_caps_unref(output);
    }
    if has_vpu() {
        flags |= 8;
    }
    flags
}

/// # Safety
/// The caller owns both live objects, a dedicated stopped bin, and video
/// focus. Destroy this bin on loss of focus or a pipeline error.
#[no_mangle]
pub unsafe extern "C" fn avh_h264_connect(
    bin: Handle,
    sink: Handle,
    width: u32,
    fps: u32,
) -> Handle {
    if !stopped_destination(bin, sink) || avh_h264_probe(width, fps) != 15 {
        return core::ptr::null_mut();
    }
    let factory = gst_element_factory_find(c"omx_videosink".as_ptr());
    if factory.is_null() {
        return core::ptr::null_mut();
    }
    let same = gst_element_get_factory(sink) == factory;
    gst_object_unref(factory);
    if !same {
        return core::ptr::null_mut();
    }
    video_h264::attach(bin, sink, width, fps)
}

// The owner supplies whole Annex B access units. Reject incomplete framing,
// non-AVC headers and deltas at startup. h264parse handles the bitstream.
fn access_unit(mut data: &[u8], first: bool) -> bool {
    let mut sps = false;
    let mut pps = false;
    let mut picture = 0;
    while !data.is_empty() {
        let Some(body) = data
            .strip_prefix(&[0, 0, 0, 1])
            .or_else(|| data.strip_prefix(&[0, 0, 1]))
        else {
            return false;
        };
        let end = body
            .windows(3)
            .position(|w| w == [0, 0, 1])
            .unwrap_or(body.len());
        let Some((nal, rest)) = body.split_at_checked(end) else {
            return false;
        };
        let [header, _, ..] = nal else {
            return false;
        };
        if header & 0x80 != 0 {
            return false;
        }
        match header & 31 {
            7 if picture == 0 => sps = true,
            8 if picture == 0 && (sps || !first) => pps = true,
            t @ (1 | 5) if picture == 0 || picture == t => picture = t,
            6 | 9 | 12 => (),
            _ => return false,
        }
        data = rest;
    }
    picture != 0 && (!first || (picture == 5 && sps && pps))
}

/// # Safety
/// Borrow the source returned by avh_h264_connect while the owner retains
/// focus and serializes input. data points to len bytes for this call only.
#[no_mangle]
pub unsafe extern "C" fn avh_h264_push(src: Handle, data: *const u8, len: u32, pts: u64) -> c_int {
    if !valid(src) || data.is_null() || len == 0 || len > video_h264::LIMIT || pts == u64::MAX {
        return -1;
    }
    let Some(state) = video_h264::stream(src).as_mut() else {
        return -1;
    };
    let first = state.last_pts == u64::MAX;
    if !first && state.last_pts >= pts {
        return -1;
    }
    let mut current = 0;
    let mut pending = 0;
    // An appsrc has its own state. Don't wait for the sink to preroll.
    if gst_element_get_state(src, &mut current, &mut pending, 0) == 0
        || current != 4
        || pending != 0
    {
        return -3;
    }
    if gst_app_src_get_current_level_bytes(src) != 0 {
        return -2;
    }
    if !access_unit(core::slice::from_raw_parts(data, len as usize), first) {
        return -1;
    }
    let buf = gst_buffer_try_new_and_alloc(len);
    if buf.is_null() {
        return -4;
    }
    if (*buf).len != len || (*buf).data.is_null() {
        gst_mini_object_unref(buf);
        return -4;
    }
    core::ptr::copy_nonoverlapping(data, (*buf).data, len as usize);
    (*buf).pts = pts;
    (*buf).duration = state.duration;
    // GStreamer 0.10 takes the reference, even if it rejects the buffer.
    if gst_app_src_push_buffer(src, buf) != 0 {
        return -4;
    }
    state.last_pts = pts;
    1
}
