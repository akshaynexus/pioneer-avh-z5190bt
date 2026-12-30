//! Private GStreamer 0.10 graph builder, shared with the isolated ARM lab.
//! The process owning video focus supplies the final element. No pipeline
//! state changes, device access or sink construction occur here.
use super::{
    g_object_set, gst_bin_add, gst_caps_unref, gst_element_factory_make, gst_object_unref, Handle,
};
use core::{
    ffi::{c_char, c_int},
    ptr::{null, null_mut},
};

pub(super) const LIMIT: u32 = 512 * 1024;
const INPUT: &core::ffi::CStr = c"avh-avc-input";
const PARSER: &core::ffi::CStr = c"avh-avc-parser";
pub(super) const DECODER: &core::ffi::CStr = c"avh-avc-decoder";
pub(super) const FILTER: &core::ffi::CStr = c"avh-avc-format";
const TAG: &core::ffi::CStr = c"avh-h264-stream";

#[repr(C)]
pub(super) struct Stream {
    pub duration: u64,
    pub last_pts: u64,
}

extern "C" {
    fn malloc(n: usize) -> Handle;
    fn free(p: Handle);
    fn snprintf(s: *mut c_char, size: usize, format: *const c_char, ...) -> c_int;
    fn g_object_set_data_full(
        obj: Handle,
        key: *const c_char,
        data: Handle,
        drop: unsafe extern "C" fn(Handle),
    );
    fn g_object_get_data(obj: Handle, key: *const c_char) -> Handle;
    fn gst_caps_from_string(text: *const c_char) -> Handle;
    fn gst_app_src_set_caps(src: Handle, caps: Handle);
    fn gst_app_src_set_max_bytes(src: Handle, bytes: u64);
    fn gst_element_link(a: Handle, b: Handle) -> c_int;
    fn gst_bin_get_by_name(bin: Handle, name: *const c_char) -> Handle;
    fn gst_bin_remove(bin: Handle, elem: Handle) -> c_int;
}

// Keep the callback local. Taking the imported `free` address directly
// introduces a GLOB_DAT relocation rejected by the 8.11 ARM loader.
unsafe extern "C" fn release(p: Handle) {
    free(p);
}

pub(super) unsafe fn stream(source: Handle) -> *mut Stream {
    g_object_get_data(source, TAG.as_ptr()).cast()
}

pub(super) unsafe fn caps(width: u32, fps: u32) -> Handle {
    if !matches!(width, 800 | 840) || !matches!(fps, 30 | 60) {
        return null_mut();
    }
    let mut name = [0; 160];
    let n = snprintf(
        name.as_mut_ptr(), name.len(),
        c"video/x-h264,stream-format=(string)byte-stream,alignment=(string)au,width=(int)%u,height=(int)480,framerate=(fraction)%u/1".as_ptr(),
        width, fps,
    );
    if n <= 0 || n as usize >= name.len() {
        return null_mut();
    }
    gst_caps_from_string(name.as_ptr())
}

pub(super) unsafe fn attach(bin: Handle, sink: Handle, width: u32, fps: u32) -> Handle {
    for name in [INPUT, PARSER, FILTER, DECODER] {
        let existing = gst_bin_get_by_name(bin, name.as_ptr());
        if !existing.is_null() {
            gst_object_unref(existing);
            return null_mut();
        }
    }
    let caps = caps(width, fps);
    if caps.is_null() {
        return null_mut();
    }
    let src = gst_element_factory_make(c"appsrc".as_ptr(), INPUT.as_ptr());
    let parser = gst_element_factory_make(c"h264parse".as_ptr(), PARSER.as_ptr());
    let filter = gst_element_factory_make(c"capsfilter".as_ptr(), FILTER.as_ptr());
    let decoder = gst_element_factory_make(c"omx_h264dec".as_ptr(), DECODER.as_ptr());
    let chain = [src, parser, filter, decoder];
    let mut inserted = 0;
    // The bin sinks each floating reference on successful addition. The
    // caller's destination is never removed, even on a partial failure.
    for elem in chain {
        if elem.is_null() || gst_bin_add(bin, elem) == 0 {
            break;
        }
        inserted += 1;
    }
    let mut result = null_mut();
    if inserted == chain.len() {
        gst_app_src_set_caps(src, caps);
        gst_app_src_set_max_bytes(src, LIMIT as u64);
        g_object_set(
            src,
            c"format".as_ptr(),
            3i32,
            c"is-live".as_ptr(),
            1i32,
            c"block".as_ptr(),
            0i32,
            null::<c_char>(),
        );
        // Pin the parsed format again. The SPS can change the parser's
        // output caps independently of the input caps supplied by the app.
        g_object_set(filter, c"caps".as_ptr(), caps, null::<c_char>());
        // Same low-delay mode and packed width/height used by ScreenStream.
        g_object_set(
            decoder,
            c"reorder-disable".as_ptr(),
            1u32,
            c"resolution-size".as_ptr(),
            (width << 16) | 480,
            null::<c_char>(),
        );
        if gst_element_link(src, parser) != 0
            && gst_element_link(parser, filter) != 0
            && gst_element_link(filter, decoder) != 0
            && gst_element_link(decoder, sink) != 0
        {
            let state = malloc(size_of::<Stream>()).cast::<Stream>();
            if !state.is_null() {
                state.write(Stream {
                    duration: if fps == 60 { 16_666_666 } else { 33_333_333 },
                    last_pts: u64::MAX,
                });
                g_object_set_data_full(src, TAG.as_ptr(), state.cast(), release);
                result = src;
            }
        }
    }
    gst_caps_unref(caps);
    if result.is_null() {
        for (i, elem) in chain.into_iter().enumerate().rev() {
            if i < inserted {
                gst_bin_remove(bin, elem);
            } else if !elem.is_null() {
                gst_object_unref(elem);
            }
        }
    }
    result
}
