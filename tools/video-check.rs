#![no_std]
#![no_main]
//! Only in the VExpress initramfs. Read the video sink's advertised input
//! formats without creating that hardware element. Receive live frames via
//! the 8.11 appsrc and appsink plugins and compare to a reference on stdin.
include!("../receiver/platform/start.rs");
use core::{
    ffi::{c_char, c_int, c_void},
    ptr::{null, null_mut},
};
type Handle = *mut c_void;
const FRAME: usize = 840 * 480 * 2;
#[repr(C)]
struct Buffer {
    mini: [u32; 4],
    data: *mut u8,
    len: u32,
    pts: u64,
    duration: u64,
}
#[repr(C)]
struct List {
    data: Handle,
    next: Handle,
    prev: Handle,
}
extern "C" {
    fn _exit(code: c_int) -> !;
    fn access(name: *const c_char, mode: c_int) -> c_int;
    fn g_object_set(obj: Handle, first: *const c_char, ...);
    fn write(fd: c_int, buf: *const u8, len: usize) -> isize;
    fn read(fd: c_int, buf: *mut u8, n: usize) -> isize;
    fn memcmp(a: *const c_void, b: *const c_void, n: usize) -> c_int;
    fn gst_init_check(argc: *mut c_int, argv: Handle, err: Handle) -> c_int;
    fn gst_pipeline_new(name: *const c_char) -> Handle;
    fn gst_element_factory_make(factory: *const c_char, name: *const c_char) -> Handle;
    fn gst_element_factory_find(factory: *const c_char) -> Handle;
    fn gst_element_factory_get_static_pad_templates(factory: Handle) -> *const List;
    fn gst_static_pad_template_get_caps(template: Handle) -> Handle;
    fn gst_caps_is_subset(caps: Handle, other: Handle) -> c_int;
    fn gst_caps_is_fixed(caps: Handle) -> c_int;
    fn gst_caps_unref(caps: Handle);
    fn gst_object_unref(element: Handle);
    fn gst_bin_add(pipe: Handle, item: Handle) -> c_int;
    fn avh_video_connect(bin: Handle, sink: Handle, stride: u32) -> Handle;
    fn gst_element_set_state(element: Handle, state: c_int) -> c_int;
    fn gst_app_src_get_caps(src: Handle) -> Handle;
    fn gst_app_sink_pull_buffer(sink: Handle) -> *mut Buffer;
    fn gst_mini_object_unref(buffer: *mut Buffer);
    fn avh_video_configure(src: Handle, stride: u32) -> c_int;
    fn avh_video_send(src: Handle, kind: u32, x: u16, y: u16, pts: u64) -> c_int;
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { _exit(95) }
}
unsafe fn compare(sink: Handle, pts: u64) -> bool {
    let b = gst_app_sink_pull_buffer(sink);
    if b.is_null() {
        return false;
    }
    let mut ok = (*b).len as usize == FRAME
        && !(*b).data.is_null()
        && (*b).pts == pts
        && (*b).duration == 33_333_333;
    let mut bytes = [0u8; 4096];
    let mut pos = 0;
    while pos < FRAME && ok {
        let count = (FRAME - pos).min(bytes.len());
        let n = read(0, bytes.as_mut_ptr(), count);
        ok = n > 0 && memcmp((*b).data.add(pos).cast(), bytes.as_ptr().cast(), n as usize) == 0;
        if n <= 0 {
            break;
        }
        pos += n as usize;
    }
    gst_mini_object_unref(b);
    ok && pos == FRAME
}
// fd 0 is opened read/write by the observer on a named private virtio
// port, separate from the console. It has no device or filesystem commands.
unsafe fn output(mut bytes: *const u8, mut count: usize) -> bool {
    while count > 0 {
        let n = write(0, bytes, count);
        if n <= 0 {
            return false;
        }
        count -= n as usize;
        bytes = bytes.add(n as usize)
    }
    true
}
unsafe fn live(src: Handle, sink: Handle) -> c_int {
    let mut time = 0u64;
    if !output(b"AVH3".as_ptr(), 4) {
        return 20;
    }
    loop {
        let mut packet = [0u8; 5];
        let mut pos = 0;
        while pos < packet.len() {
            let n = read(0, packet.as_mut_ptr().add(pos), packet.len() - pos);
            if n <= 0 {
                return 21;
            }
            pos += n as usize;
        }
        let [kind, a, b, c, d] = packet;
        let pushed = avh_video_send(
            src,
            kind.into(),
            u16::from_le_bytes([a, b]),
            u16::from_le_bytes([c, d]),
            time,
        );
        if pushed == 1 {
            let b = gst_app_sink_pull_buffer(sink);
            if b.is_null() {
                return 22;
            }
            let ok = (*b).len == FRAME as u32
                && !(*b).data.is_null()
                && (*b).pts == time
                && output((*b).len.to_le_bytes().as_ptr(), 4)
                && output((*b).data, FRAME);
            gst_mini_object_unref(b);
            if !ok {
                return 23;
            }
            time = time.wrapping_add(33_333_333);
        } else if pushed != 0 || !output([0; 4].as_ptr(), 4) {
            return 24;
        }
        if kind == 7 {
            return 0;
        }
    }
}
#[no_mangle]
pub extern "C" fn entry() -> c_int {
    // SAFETY: isolated process, all objects are local to its single pipeline.
    // stdin holds reference pixels or the explicitly selected guest port.
    unsafe {
        let interactive = access(c"/tmp/avh-video-interactive".as_ptr(), 0) == 0;
        if !interactive && access(c"/tmp/avh-video-test.ref".as_ptr(), 0) != 0 {
            return 2;
        }
        if gst_init_check(null_mut(), null_mut(), null_mut()) == 0 {
            return 3;
        }
        let pipe = gst_pipeline_new(c"avh".as_ptr());
        let sink = gst_element_factory_make(c"appsink".as_ptr(), null());
        let factory = gst_element_factory_find(c"omx_videosink".as_ptr());
        if pipe.is_null() || sink.is_null() || factory.is_null() {
            return 4;
        }
        if !avh_video_connect(pipe, sink, 1680).is_null()
            || gst_bin_add(pipe, sink) == 0
            || !avh_video_connect(pipe, sink, 4096).is_null()
        {
            return 9;
        }
        let src = avh_video_connect(pipe, sink, 1680);
        if src.is_null() {
            return 26;
        }
        let template = gst_element_factory_get_static_pad_templates(factory);
        if template.is_null() || (*template).data.is_null() || !(*template).next.is_null() {
            return 5;
        }
        let allowed = gst_static_pad_template_get_caps((*template).data);
        if allowed.is_null()
            || avh_video_configure(sink, 840) != -1
            || avh_video_configure(src, 8192) != -1
        {
            return 6;
        }
        for stride in [840, 1680] {
            if avh_video_configure(src, stride) != 0 {
                return 7;
            }
            let actual = gst_app_src_get_caps(src);
            if actual.is_null()
                || gst_caps_is_fixed(actual) == 0
                || gst_caps_is_subset(actual, allowed) == 0
            {
                return 8;
            }
            gst_caps_unref(actual);
        }
        gst_caps_unref(allowed);
        gst_object_unref(factory);
        g_object_set(sink, c"sync".as_ptr(), 0i32, null::<c_char>());
        if gst_element_set_state(pipe, 4) == 0 {
            return 10;
        }
        if !avh_video_connect(pipe, sink, 1680).is_null() {
            return 27;
        }
        if interactive {
            let result = live(src, sink);
            if gst_element_set_state(pipe, 1) == 0 {
                return 25;
            }
            gst_object_unref(pipe);
            return result;
        }
        if avh_video_send(src, 6, 0, 0, 0) != 1 {
            return 11;
        }
        if !compare(sink, 0) {
            return 12;
        }
        if avh_video_send(src, 1, 840, 0, 0) != -1
            || avh_video_send(src, 1, 44, 144, 33_333_333) != 0
        {
            return 13;
        }
        if avh_video_send(src, 3, 44, 144, 66_666_666) != 1 {
            return 14;
        }
        if !compare(sink, 66_666_666) {
            return 15;
        }
        if avh_video_send(null_mut(), 7, 0, 0, 0) != 0 {
            return 16;
        }
        if gst_element_set_state(pipe, 1) == 0 {
            return 17;
        }
        gst_object_unref(pipe);
    }
    0
}
