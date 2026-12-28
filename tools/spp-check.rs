#![no_std]
#![no_main]
//! Use the same adapter linked against the Pioneer Bluetooth stack. In the
//! isolated guest the paired RFCOMM stream supplies the test data and a
//! dedicated PTY carries them to the setup codecs. Never bring up a UART.
include!("../receiver/platform/start.rs");
use core::ffi::c_int;
extern "C" {
    fn getppid() -> c_int;
    fn access(name: *const core::ffi::c_char, mode: c_int) -> c_int;
    fn avh_spp_relay(session: c_int, port: c_int) -> c_int;
    fn _exit(code: c_int) -> !;
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { _exit(96) }
}
#[no_mangle]
pub extern "C" fn entry() -> c_int {
    // SAFETY: guest init creates both descriptors and the sentinel.
    unsafe {
        if getppid() != 1 || access(c"/tmp/avh-virtual-serial".as_ptr(), 0) != 0 {
            return 2;
        }
        if avh_spp_relay(0, 1) == 0 {
            0
        } else {
            3
        }
    }
}
