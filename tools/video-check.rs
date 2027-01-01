#![no_std]
#![no_main]
//! ARM lab only. Read the video sink's advertised input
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
struct Session {
    mapping: *mut u8,
    fd: c_int,
    pool: [Handle; 3],
}
impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: the worker owns the only session and all sends have returned.
        unsafe { avh_video_session_clear(self) }
    }
}
#[path = "../state/src/panel_packet.rs"]
mod panel_packet;
#[path = "../receiver/platform/video_h264.rs"]
mod video_h264;
extern "C" {
    fn avh_h264_probe(width: u32, fps: u32) -> u32;
    fn avh_h264_connect(bin: Handle, sink: Handle, width: u32, fps: u32) -> Handle;
    fn avh_h264_push(src: Handle, buf: *const u8, len: u32, pts: u64) -> c_int;
    fn gst_bin_get_by_name(bin: Handle, name: *const c_char) -> Handle;
    fn gst_bin_remove(bin: Handle, elem: Handle) -> c_int;
    fn gst_element_link(src: Handle, sink: Handle) -> c_int;
    fn gst_app_src_end_of_stream(src: Handle) -> c_int;
    fn gst_element_get_static_pad(elem: Handle, name: *const c_char) -> Handle;
    fn gst_pad_get_negotiated_caps(pad: Handle) -> Handle;
}

// One generated 800x480 black frame at 30 Hz. libx264 with one thread,
// zerolatency and repeat-headers, stripped of the encoder SEI.
const IDR: &[u8] = &[
    0x00, 0x00, 0x00, 0x01, 0x67, 0x64, 0x00, 0x1f, 0xac, 0xb2, 0x01, 0x90, 0x7b, 0x60, 0x22, 0x00,
    0x00, 0x03, 0x00, 0x02, 0x00, 0x00, 0x03, 0x00, 0x79, 0x1e, 0x30, 0x64, 0x90, 0x00, 0x00, 0x00,
    0x01, 0x68, 0xeb, 0xc3, 0xcb, 0x22, 0xc0, 0x00, 0x00, 0x01, 0x65, 0x88, 0x84, 0x04, 0xbf, 0xfe,
    0xf7, 0xad, 0xdf, 0x81, 0x4d, 0xc3, 0x2b, 0x35, 0x6b, 0xba, 0x57, 0x38, 0xb4, 0xcb, 0xab, 0x94,
    0x34, 0x3d, 0x51, 0xf6, 0x94, 0xa6, 0x78, 0xb6, 0x48, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00,
    0x00, 0x03, 0x00, 0x08, 0x60, 0x0b, 0xbc, 0xeb, 0x51, 0x99, 0x0d, 0xcd, 0x19, 0x00, 0x00, 0x03,
    0x00, 0x01, 0x46, 0x00, 0x2f, 0x60, 0x2e, 0xc0, 0x40, 0x00, 0x97, 0x01, 0x47, 0x04, 0x0c, 0x0c,
    0xb0, 0x3a, 0xc0, 0xda, 0x04, 0x90, 0x17, 0x20, 0x62, 0x80, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03,
    0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00,
    0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x00, 0x5b, 0xc1,
];

unsafe fn h264_check() -> c_int {
    for (w, hz) in [(800, 30), (840, 60)] {
        let flags = avh_h264_probe(w, hz);
        if flags != 7 {
            return 40 + flags as c_int;
        }
    }
    if avh_h264_probe(0, 30) != 0 || avh_h264_probe(800, 120) != 0 {
        return 56;
    }
    let pipe = gst_pipeline_new(c"avh-h264-test".as_ptr());
    let sink = gst_element_factory_make(c"appsink".as_ptr(), null());
    if pipe.is_null()
        || sink.is_null()
        || gst_bin_add(pipe, sink) == 0
        || !avh_h264_connect(pipe, sink, 800, 30).is_null()
    {
        return 57;
    }
    // Exercise rollback against a busy destination without touching a real sink.
    let busy = gst_element_factory_make(c"appsrc".as_ptr(), null());
    if busy.is_null()
        || gst_bin_add(pipe, busy) == 0
        || gst_element_link(busy, sink) == 0
        || !video_h264::attach(pipe, sink, 800, 30).is_null()
        || gst_bin_remove(pipe, busy) == 0
    {
        return 58;
    }
    let src = video_h264::attach(pipe, sink, 800, 30);
    let decoder = gst_bin_get_by_name(pipe, video_h264::DECODER.as_ptr());
    let filter = gst_bin_get_by_name(pipe, video_h264::FILTER.as_ptr());
    if src.is_null()
        || decoder.is_null()
        || filter.is_null()
        || !video_h264::attach(pipe, sink, 800, 30).is_null()
        || video_h264::stream(src).is_null()
        || (*video_h264::stream(src)).duration != 33_333_333
        || (*video_h264::stream(src)).last_pts != u64::MAX
        || avh_video_configure(src, 840) != -1
        || avh_video_send(src, 6, 0, 0, 0) != -1
        || avh_h264_push(src, IDR.as_ptr(), IDR.len() as u32, 0) != -3
    {
        return 59;
    }
    // No hardware on VExpress. Remove the decoder while still in NULL. Only
    // the stock parser runs. Its output must remain compressed H.264.
    if gst_bin_remove(pipe, decoder) == 0 || gst_element_link(filter, sink) == 0 {
        return 60;
    }
    gst_object_unref(decoder);
    gst_object_unref(filter);
    g_object_set(sink, c"sync".as_ptr(), 0i32, null::<c_char>());
    if gst_element_set_state(pipe, 4) == 0 {
        return 61;
    }
    for bad in [
        &[0, 0, 1, 0x41, 1][..],
        &[0, 0, 1],
        &[0, 0, 1, 0xe5, 1],
        &IDR[..39],
    ] {
        if avh_h264_push(src, bad.as_ptr(), bad.len() as u32, 1000) != -1 {
            return 62;
        }
    }
    if avh_h264_push(src, IDR.as_ptr(), IDR.len() as u32, 1000) != 1
        || avh_h264_push(src, IDR.as_ptr(), IDR.len() as u32, 1000) != -1
        || gst_app_src_end_of_stream(src) != 0
    {
        return 63;
    }
    let buffer = gst_app_sink_pull_buffer(sink);
    // The parser may normalize start codes. The final IDR NAL itself must
    // arrive complete, including its entire encoded picture payload.
    if buffer.is_null()
        || (*buffer).pts != 1000
        || (*buffer).data.is_null()
        || (*buffer).len > video_h264::LIMIT
        || !core::slice::from_raw_parts((*buffer).data, (*buffer).len as usize)
            .ends_with(&IDR[42..])
    {
        return 64;
    }
    let pad = gst_element_get_static_pad(sink, c"sink".as_ptr());
    let negotiated = gst_pad_get_negotiated_caps(pad);
    let expected = video_h264::caps(800, 30);
    if negotiated.is_null() || expected.is_null() || gst_caps_is_subset(negotiated, expected) == 0 {
        return 65;
    }
    gst_caps_unref(negotiated);
    gst_caps_unref(expected);
    gst_object_unref(pad);
    gst_mini_object_unref(buffer);
    if gst_element_set_state(pipe, 1) == 0 {
        return 66;
    }
    gst_object_unref(pipe);
    0
}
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
    fn calloc(count: usize, bytes: usize) -> *mut u8;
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
    fn avh_video_configure_fps(src: Handle, stride: u32, fps: u32) -> c_int;
    fn avh_video_send(src: Handle, kind: u32, x: u16, y: u16, pts: u64) -> c_int;
    fn avh_video_session_send(
        link: *mut Session,
        src: Handle,
        kind: u32,
        x: u16,
        y: u16,
        pts: u64,
    ) -> c_int;
    fn avh_video_session_clear(link: *mut Session);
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
        && (*b).duration == 16_666_666;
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
// Private socket to the virtio observer, separate from the console.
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
// Optional ARM-guest stress. Hold two actual appsink buffers through the next
// redraw. The third must apply backpressure until one reference is dropped.
// Keep the first frame through focus loss and verify every byte after close.
struct Retained {
    frames: [*mut Buffer; 2],
    copies: *mut u8,
    checked: bool,
}

impl Retained {
    unsafe fn verify(&self) -> bool {
        self.frames.iter().enumerate().all(|(i, frame)| {
            frame.is_null()
                || memcmp(
                    (**frame).data.cast(),
                    self.copies.add(i * FRAME).cast(),
                    FRAME,
                ) == 0
        })
    }
    // Takes ownership of b on success. A failed test terminates this worker.
    unsafe fn accept(&mut self, link: &mut Session, src: Handle, b: *mut Buffer) -> bool {
        if self.copies.is_null() {
            gst_mini_object_unref(b);
            return true;
        }
        if link.mapping.is_null()
            || !link
                .pool
                .iter()
                .any(|slot| !slot.is_null() && (*slot.cast::<Buffer>()).data == (*b).data)
        {
            return false;
        }
        if !self.checked {
            if !self.verify() {
                return false;
            }
            if let Some(i) = self.frames.iter().position(|b| b.is_null()) {
                self.frames[i] = b;
                core::ptr::copy_nonoverlapping((*b).data, self.copies.add(i * FRAME), FRAME);
                return true;
            }
            // No event is allowed to reach the compositor when every slot
            // is still on loan. Send a harmless paint request to check.
            if avh_video_session_send(link, src, 6, 0, 0, 0) != -2 {
                return false;
            }
            gst_mini_object_unref(self.frames[1]);
            self.frames[1] = null_mut();
            self.checked = true;
        }
        gst_mini_object_unref(b);
        true
    }
    unsafe fn suspended(&mut self) -> bool {
        if !self.verify() {
            return false;
        }
        if !self.checked {
            // Resume negotiates a different memfd. Slots held from the
            // previous owner cannot provide backpressure on the new one.
            for frame in &mut self.frames {
                if !frame.is_null() {
                    gst_mini_object_unref(*frame);
                    *frame = null_mut();
                }
            }
        }
        true
    }
    unsafe fn closed(&mut self) -> bool {
        if self.copies.is_null() {
            return true;
        }
        if !self.checked || !self.verify() {
            return false;
        }
        gst_mini_object_unref(self.frames[0]);
        self.frames[0] = null_mut();
        let result = b"AVH-MAPPED-RETENTION-PASS\n";
        write(1, result.as_ptr(), result.len()) == result.len() as isize
    }
}

// Only the exact pooled mini-object owns a mapped stride. A copied or
// wrapped GStreamer buffer may have no storage after its last pixel.
unsafe fn mapped_damage(
    link: &Session,
    buffer: *mut Buffer,
) -> Option<&[u8; panel_packet::DAMAGE_BYTES]> {
    const STRIDE: usize = FRAME.next_multiple_of(65536);
    const _: () = assert!(FRAME + panel_packet::DAMAGE_BYTES <= STRIDE);
    if link.mapping.is_null() {
        return None;
    }
    let index = link.pool.iter().position(|&b| b == buffer.cast())?;
    let start = link.mapping.add(index * STRIDE);
    if (*buffer).data != start {
        return None;
    }
    // SAFETY: session negotiation checked the seals and the length of all
    // three strides. Both the pool and our appsink hold a reference.
    Some(&*start.add(FRAME).cast())
}

unsafe fn live(src: Handle, sink: Handle) -> c_int {
    let stress = access(c"/tmp/avh-video-retain".as_ptr(), 0) == 0;
    let mut retained = Retained {
        frames: [null_mut(); 2],
        copies: if stress { calloc(2, FRAME) } else { null_mut() },
        checked: false,
    };
    if stress && retained.copies.is_null() {
        return 31;
    }
    let mut time = 0u64;
    let mut phase = 0;
    let mut link = Session {
        mapping: null_mut(),
        fd: -1,
        pool: [null_mut(); 3],
    };
    // The sink may retain buffers. Keep a private previous image and a
    // bounded output packet for this connection, off the ARM stack.
    let buffer = calloc(1, 2 * FRAME + 4);
    if buffer.is_null() || !output(panel_packet::HELLO.as_ptr(), 4) {
        return 20;
    }
    let (previous, wire) =
        core::slice::from_raw_parts_mut(buffer, 2 * FRAME + 4).split_at_mut(FRAME);
    let mut has_base = false;
    let mut sequence = None;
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
        if matches!(kind, 5..=7) {
            has_base = false;
            sequence = None;
        }
        let pushed = avh_video_session_send(
            &mut link,
            src,
            kind.into(),
            u16::from_le_bytes([a, b]),
            u16::from_le_bytes([c, d]),
            time,
        );
        if kind == 6 && pushed == 1 {
            let message: &[u8] = if link.mapping.is_null() {
                b"AVH-VIDEO socket\n"
            } else {
                b"AVH-VIDEO sealed mapping\n"
            };
            write(1, message.as_ptr(), message.len());
        }
        if pushed == 1 {
            let b = gst_app_sink_pull_buffer(sink);
            if b.is_null() {
                return 22;
            }
            let ok = if (*b).len == FRAME as u32
                && !(*b).data.is_null()
                && (*b).pts == time
                && (*b).duration == 16_666_666
            {
                let frame = core::slice::from_raw_parts((*b).data, FRAME);
                let (header, scratch) = wire.split_at_mut(4);
                let mask = panel_packet::damage_mask(mapped_damage(&link, b), &mut sequence);
                let patch = has_base
                    .then(|| panel_packet::changes_in(frame, previous, scratch, mask))
                    .flatten();
                let (size, flags) = if let Some(size) = patch {
                    if !scratch
                        .get(..size)
                        .is_some_and(|s| panel_packet::apply(s, previous))
                    {
                        return 34;
                    }
                    (size, panel_packet::PATCH)
                } else {
                    previous.copy_from_slice(frame);
                    has_base = true;
                    (panel_packet::encode(frame, scratch).unwrap_or(FRAME), 0)
                };
                header.copy_from_slice(&((size as u32) | flags).to_le_bytes());
                if size == FRAME {
                    output(header.as_ptr(), 4) && output(frame.as_ptr(), FRAME)
                } else {
                    output(wire.as_ptr(), 4 + size)
                }
            } else {
                false
            };
            if !ok || !retained.accept(&mut link, src, b) {
                return 23;
            }
            // Carry the 2/3 ns remainder at 60 Hz without a 64-bit division.
            time = time.wrapping_add(if phase == 0 { 16_666_666 } else { 16_666_667 });
            phase = if phase == 2 { 0 } else { phase + 1 };
        } else if pushed != 0 || !output([0; 4].as_ptr(), 4) {
            return 24;
        }
        if kind == 5 && !retained.suspended() {
            return 33;
        }
        if kind == 7 {
            return if retained.closed() { 0 } else { 32 };
        }
    }
}
#[no_mangle]
pub extern "C" fn entry() -> c_int {
    // SAFETY: isolated process, all objects are local to its single pipeline.
    // stdin holds reference pixels or the explicitly selected guest port.
    unsafe {
        let interactive = access(c"/tmp/avh-video-interactive".as_ptr(), 0) == 0;
        if !cfg!(avh_h264_only)
            && !interactive
            && access(c"/tmp/avh-video-test.ref".as_ptr(), 0) != 0
        {
            return 2;
        }
        if gst_init_check(null_mut(), null_mut(), null_mut()) == 0 {
            return 3;
        }
        if !interactive || cfg!(avh_h264_only) {
            let rc = h264_check();
            if rc != 0 || cfg!(avh_h264_only) {
                return rc;
            }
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
        if src.is_null() || avh_h264_push(src, IDR.as_ptr(), IDR.len() as u32, 0) != -1 {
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
        if avh_video_configure_fps(src, 840, 0) != -1
            || avh_video_configure_fps(src, 1680, 61) != -1
        {
            return 33;
        }
        for (stride, fps) in [(840, 30), (1680, 30), (840, 60), (1680, 60)] {
            let rc = if fps == 30 {
                avh_video_configure(src, stride)
            } else {
                avh_video_configure_fps(src, stride, fps)
            };
            if rc != 0 {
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
            || avh_video_send(src, 1, 44, 144, 16_666_666) != 1
            || !compare(sink, 16_666_666)
        {
            return 13;
        }
        if avh_video_send(src, 3, 44, 144, 33_333_333) != 1 {
            return 14;
        }
        if !compare(sink, 33_333_333) {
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
