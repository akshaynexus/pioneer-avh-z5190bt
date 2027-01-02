#![no_std]
#![no_main]
//! One wireless iAP2 authentication exchange via the 8.11 CarPlay platform.
//! The musl receiver cannot load the stock glibc library itself. Its only
//! channel to this process is an inherited, connected Unix socket on fd 0.
use core::{
    ffi::{c_char, c_int, c_void},
    ptr::null_mut,
};

include!("start.rs");

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { _exit(98) }
}

extern "C" {
    fn _exit(code: c_int) -> !;
    fn getppid() -> c_int;
    fn getsockopt(fd: c_int, level: c_int, key: c_int, value: *mut c_void, len: *mut u32) -> c_int;
    fn access(path: *const c_char, mode: c_int) -> c_int;
    fn open(path: *const c_char, flags: c_int, ...) -> c_int;
    fn flock(fd: c_int, operation: c_int) -> c_int;
    fn close(fd: c_int) -> c_int;
    fn read(fd: c_int, data: *mut u8, length: usize) -> isize;
    fn write(fd: c_int, data: *const u8, length: usize) -> isize;
    fn alarm(seconds: u32) -> u32;
    fn free(p: *mut c_void);
    fn MFiPlatform_Initialize() -> c_int;
    fn MFiPlatform_Finalize();
    fn MFiPlatform_CopyCertificate(out: *mut *mut u8, len: *mut usize) -> c_int;
    fn MFiPlatform_CreateSignature(
        challenge: *const u8,
        size: usize,
        out: *mut *mut u8,
        len: *mut usize,
    ) -> c_int;
}

// Each successful response is a big-endian u16 length and that many bytes.
// A zero length and one reason byte terminates the exchange.
unsafe fn fail(reason: u8) -> ! {
    write(0, [0, 0, reason].as_ptr(), 3);
    _exit(1)
}

unsafe fn send(mut data: *const u8, mut len: usize) {
    while len != 0 {
        let n = write(0, data, len);
        if n <= 0 {
            _exit(2);
        }
        data = data.add(n as usize);
        len -= n as usize;
    }
}

// Use the same advisory lock as libiPod_cp_dio.openIpodCp. Never wait behind
// wired iAP, hold the bus while waiting for a peer, reset GPIO or scan I2C.
// Pioneer may keep usb0 after the cable is gone. Only a live link counts.
unsafe fn wired() -> bool {
    let fd = open(c"/sys/class/net/usb0/carrier".as_ptr(), 0);
    if fd < 0 {
        return false;
    }
    let mut link = [0u8; 1];
    let n = read(fd, link.as_mut_ptr(), 1); // fails while the device is down
    close(fd);
    n == 1 && link[0] == b'1'
}
unsafe fn claim() -> c_int {
    if access(c"/tmp/avh-bypass".as_ptr(), 0) == 0
        || wired()
    {
        fail(1);
    }
    let fd = open(c"/dev/i2c-3".as_ptr(), 2);
    if fd < 0 {
        fail(2);
    }
    if flock(fd, 2 | 4) != 0 {
        // LOCK_EX | LOCK_NB
        fail(1);
    }
    fd
}

unsafe fn reply(status: c_int, out: *mut u8, len: usize, max: usize) {
    if status != 0 || out.is_null() || len == 0 || len > max {
        fail(3);
    }
    send((len as u16).to_be_bytes().as_ptr(), 2);
    send(out, len);
    free(out.cast());
}

#[no_mangle]
pub unsafe extern "C" fn entry(argc: c_int, _: *const *const c_char) -> i32 {
    let mut cred = [0i32; 3]; // Linux struct ucred
    let mut size = 12;
    if argc != 1
        || getsockopt(0, 1, 17, cred.as_mut_ptr().cast(), &mut size) != 0
        || size != 12
        || cred[0] != getppid()
        || cred[1] != 0
    {
        return 2;
    }
    alarm(5);
    let fd = claim();
    if MFiPlatform_Initialize() != 0 {
        fail(3);
    }
    // Initialize can return zero even when a certificate could not be read.
    let mut out = null_mut();
    let mut len = 0;
    let status = MFiPlatform_CopyCertificate(&mut out, &mut len);
    close(fd);
    reply(status, out, len, 8192);

    // The 8.11 API accepts exactly one 20-byte iAP2 challenge, unchanged.
    alarm(30);
    let mut challenge = [0u32; 5];
    let mut pos = 0;
    while pos < 20 {
        let n = read(0, challenge.as_mut_ptr().cast::<u8>().add(pos), 20 - pos);
        if n <= 0 {
            MFiPlatform_Finalize();
            return 2;
        }
        pos += n as usize;
    }
    alarm(5);
    let fd = claim();
    out = null_mut();
    len = 0;
    let status = MFiPlatform_CreateSignature(challenge.as_ptr().cast(), 20, &mut out, &mut len);
    close(fd);
    reply(status, out, len, 2048);
    MFiPlatform_Finalize();
    0
}
