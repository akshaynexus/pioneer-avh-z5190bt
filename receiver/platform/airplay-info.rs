#![no_std]
#![no_main]
//! Linux/glibc bridge to the receiver's own DNS-SD library. Resolve local
//! advertisements only and return the three public TXT fields used in iAP2.
//! No remote service lookup or access to accessory keys.
use core::{
    ffi::{c_char, c_int, c_void, CStr},
    ptr::{addr_of_mut, null_mut},
};
include!("start.rs");
type Service = *mut c_void;
#[repr(C)]
struct Poll {
    fd: i32,
    events: i16,
    ready: i16,
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { _exit(98) }
}
extern "C" {
    fn _exit(status: c_int) -> !;
    fn write(fd: i32, buf: *const u8, n: usize) -> isize;
    fn poll(fds: *mut Poll, n: u32, ms: c_int) -> c_int;
    fn isatty(fd: c_int) -> c_int;
    fn DNSServiceResolve(
        out: *mut Service,
        flags: u32,
        index: u32,
        name: *const c_char,
        regtype: *const c_char,
        domain: *const c_char,
        callback: unsafe extern "C" fn(
            Service,
            u32,
            u32,
            i32,
            *const c_char,
            *const c_char,
            u16,
            u16,
            *const u8,
            *mut i32,
        ),
        context: *mut i32,
    ) -> i32;
    fn DNSServiceProcessResult(s: Service) -> i32;
    fn DNSServiceRefDeallocate(s: Service);
    fn DNSServiceRefSockFD(s: Service) -> i32;
    fn TXTRecordGetValuePtr(
        len: u16,
        txt: *const u8,
        key: *const c_char,
        out: *mut u8,
    ) -> *const u8;
}
unsafe fn send(bytes: &[u8]) -> bool {
    write(1, bytes.as_ptr(), bytes.len()) == bytes.len() as isize
}
unsafe extern "C" fn resolved(
    _s: Service,
    _flags: u32,
    _idx: u32,
    err: i32,
    _name: *const c_char,
    _host: *const c_char,
    port: u16,
    len: u16,
    txt: *const u8,
    context: *mut i32,
) {
    if *context != 10 || err != 0 || port == 0 || txt.is_null() {
        return;
    }
    *context = 11;
    if !send(b"APSD") || !send(&port.to_ne_bytes()) {
        return;
    }
    for field in [c"deviceid", c"pk", c"srcvers"] {
        let mut n = 0;
        let value = TXTRecordGetValuePtr(len, txt, field.as_ptr(), &mut n);
        if value.is_null() {
            n = 0
        }
        if !send(&[n]) || n > 0 && write(1, value, n as usize) != n as isize {
            return;
        }
    }
    *context = 0;
}
#[no_mangle]
pub unsafe extern "C" fn entry(argc: c_int, argv: *const *const c_char) -> i32 {
    if argc != 2 || isatty(1) != 0 {
        return 2;
    }
    let name = *argv.add(1);
    if !(1..=63).contains(&CStr::from_ptr(name).to_bytes().len()) {
        return 3;
    }
    let mut service = null_mut();
    let mut result = 10i32;
    // kDNSServiceInterfaceIndexLocalOnly. The AP client must not choose its own receiver identity.
    if DNSServiceResolve(
        addr_of_mut!(service),
        0,
        u32::MAX,
        name,
        c"_airplay._tcp".as_ptr(),
        c"local.".as_ptr(),
        resolved,
        addr_of_mut!(result),
    ) != 0
        || service.is_null()
    {
        return 4;
    }
    let mut p = Poll {
        fd: DNSServiceRefSockFD(service),
        events: 1,
        ready: 0,
    };
    if p.fd < 0 {
        result = 5
    } else {
        for _ in 0..4 {
            if poll(&mut p, 1, 500) < 0 {
                result = 6;
                break;
            }
            if p.ready & 1 == 0 {
                continue;
            }
            if DNSServiceProcessResult(service) != 0 {
                result = 7;
                break;
            }
            if result != 10 {
                break;
            }
        }
    }
    DNSServiceRefDeallocate(service);
    result
}
