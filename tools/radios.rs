//! Isolated VM component. Run two BlueZ virtual BR/EDR controllers exclusively
//! on the VExpress test machine. Does not open an external socket or host HCI.
use std::{fs, process};
#[link(name = "btvirt", kind = "static")]
extern "C" {
    fn mainloop_init();
    fn vhci_open(kind: u8) -> *mut std::ffi::c_void;
    fn mainloop_run() -> i32;
    fn getppid() -> i32;
}
fn main() -> std::io::Result<()> {
    // SAFETY: getppid has no arguments or hidden preconditions.
    if unsafe { getppid() } != 1
        || !fs::read("/proc/device-tree/compatible")?
            .split(|b| *b == 0)
            .any(|b| b == b"arm,vexpress,v2p-ca9")
        || !fs::read_to_string("/proc/cmdline")?.contains("init=/opt/avh-lab/wireless virtual-test")
    {
        process::exit(4)
    }
    // SAFETY: static BlueZ 5.79 API. Keep both virtual controllers live for
    // the lifetime of this single-threaded process. Type 1 is BTDEV_TYPE_BREDR.
    unsafe {
        mainloop_init();
        for _ in 0..2 {
            if vhci_open(1).is_null() {
                process::exit(5);
            }
        }
        fs::write("/tmp/avh-bt-ready", "")?;
        process::exit(mainloop_run())
    }
}
