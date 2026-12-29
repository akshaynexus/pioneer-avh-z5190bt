#![no_std]
#![no_main]
//! Start the 8.11 receiver with its own CoreUtils, screen and audio adapters.
//! Links at build time against stock libraries. Nothing is injected into the
//! existing Pioneer processes. A board integration must provide its existing
//! accessory identity, configuration, input callbacks and device routing.
use core::{
    ffi::{c_char, c_int, c_void, CStr},
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering},
};
include!("start.rs");
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { _exit(97) }
}
type Handle = *mut c_void;
extern "C" {
    fn _exit(status: c_int) -> !;
    fn write(fd: c_int, p: *const u8, n: usize) -> isize;
    fn read(fd: c_int, p: *mut u8, n: usize) -> isize;
    fn isatty(fd: c_int) -> c_int;
    fn gst_init(argc: *mut c_int, argv: *mut *mut *mut c_char);
    fn AirPlayReceiverServerCreate(out: *mut Handle) -> c_int;
    fn AirPlayReceiverServerSetProperty(
        server: Handle,
        flags: u32,
        key: Handle,
        qualifier: Handle,
        value: Handle,
    ) -> c_int;
    fn CarPlayControlClientCreateWithServer(
        out: *mut Handle,
        server: Handle,
        callback: extern "C" fn(Handle, u32, Handle, Handle),
        context: Handle,
    ) -> c_int;
    fn CarPlayControlClientStart(client: Handle) -> c_int;
    fn CarPlayControllerGetBluetoothMacAddress(controller: Handle, out: *mut u8) -> c_int;
    fn CarPlayControlClientConnect(client: Handle, controller: Handle) -> c_int;
    fn CarPlayControlClientStop(client: Handle);
    fn AirPlayReceiverServerControl(
        server: Handle,
        flags: u32,
        command: Handle,
        qualifier: Handle,
        params: Handle,
        response: *mut Handle,
    ) -> c_int;
    fn CFStringCreateWithCString(
        alloc: *const c_void,
        text: *const c_char,
        encoding: u32,
    ) -> Handle;
    fn CFRelease(obj: Handle);
    fn CFRunLoopRun();
}

fn notice(line: &[u8]) {
    // SAFETY: immutable slice points at line.len() initialized bytes.
    unsafe {
        write(1, line.as_ptr(), line.len());
    }
}
static EXPECTED: AtomicU64 = AtomicU64::new(0);
static CLIENT: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static REQUESTED: AtomicBool = AtomicBool::new(false);
fn address(mac: [u8; 6]) -> u64 {
    let [a, b, c, d, e, f] = mac;
    u64::from_be_bytes([0, 0, a, b, c, d, e, f])
}
extern "C" fn on_controller(_client: Handle, event: u32, controller: Handle, _context: Handle) {
    let expected = EXPECTED.load(Ordering::Acquire);
    let client = CLIENT.load(Ordering::Acquire);
    if event != 0 || controller.is_null() || client.is_null() || expected == 0 {
        return;
    }
    notice(b"AVH controller discovered via Bonjour\n");
    let mut mac = [0; 6];
    // SAFETY: this controller is borrowed for the event callback. The vendor's
    // GetBluetoothMacAddress calls BonjourDevice_GetDeviceID with a six-byte
    // destination. Its status must indicate success.
    if unsafe { CarPlayControllerGetBluetoothMacAddress(controller, mac.as_mut_ptr()) } != 0
        || address(mac) != expected
    {
        notice(b"AVH ignored an unrelated controller\n");
        return;
    }
    if REQUESTED.swap(true, Ordering::AcqRel) {
        return;
    }
    // This runs on the vendor event queue, as in airplayclient+0xc46a.
    // The controller is never kept after this callback. A connect request
    // still goes through the normal media stack and its own authentication.
    let status = unsafe { CarPlayControlClientConnect(client, controller) };
    if status == 0 {
        notice(b"AVH Pioneer accepted a CarPlay control request\n")
    } else {
        REQUESTED.store(false, Ordering::Release);
        notice(b"AVH Pioneer rejected the control request\n")
    }
}
unsafe fn control(server: Handle, name: &core::ffi::CStr) -> c_int {
    let command = CFStringCreateWithCString(null(), name.as_ptr(), 0x08000100);
    if command.is_null() {
        return -1;
    }
    let result =
        AirPlayReceiverServerControl(server, 1, command, null_mut(), null_mut(), null_mut());
    CFRelease(command);
    result
}
unsafe fn bind_wireless(server: Handle, interface: &CStr) -> c_int {
    // 8.11 AirPlayReceiverServerSetProperty+0x2e maps the interface name
    // through if_nametoindex and passes it to the local service advertiser.
    let key = CFStringCreateWithCString(null(), c"interfaceName".as_ptr(), 0x08000100);
    let nic = CFStringCreateWithCString(null(), interface.as_ptr(), 0x08000100);
    if key.is_null() || nic.is_null() {
        return -1;
    }
    let result = AirPlayReceiverServerSetProperty(server, 1, key, null_mut(), nic);
    CFRelease(nic);
    CFRelease(key);
    result
}
#[no_mangle]
pub unsafe extern "C" fn entry(argc: i32, argv: *const *const c_char) -> c_int {
    // SAFETY: linked against the verified ARM glibc and AirPlay binaries. Call
    // order and synchronous control flags match airplayclient 0xc0b0..0xc132.
    unsafe {
        let mut interface = c"wlan0";
        if matches!(argc, 2 | 3) && CStr::from_ptr(*argv.add(1)) == c"--controller" {
            if argc == 3 {
                interface = CStr::from_ptr(*argv.add(2));
                if !(1..=15).contains(&interface.to_bytes().len()) {
                    return 2;
                }
            }
            // One permitted peer per child, supplied over the parent pipe after
            // accessory authentication. Never select the first phone by name.
            let mut mac = [0; 6];
            if isatty(0) != 0
                || read(0, mac.as_mut_ptr(), 6) != 6
                || mac == [0; 6]
                || mac == [255; 6]
            {
                return 9;
            }
            EXPECTED.store(address(mac), Ordering::Release);
        } else if argc != 1 {
            return 2;
        }
        notice(b"AVH initializing stock media runtime\n");
        gst_init(null_mut(), null_mut());
        notice(b"AVH initializing stock receiver\n");
        let mut server = null_mut();
        if AirPlayReceiverServerCreate(&mut server) != 0 || server.is_null() {
            return 3;
        }
        if bind_wireless(server, interface) != 0 {
            CFRelease(server);
            return 8;
        }
        let mut client = null_mut();
        if CarPlayControlClientCreateWithServer(&mut client, server, on_controller, null_mut()) != 0
            || client.is_null()
        {
            CFRelease(server);
            return 6;
        }
        notice(b"AVH starting receiver\n");
        if control(server, c"startServer") != 0 {
            CFRelease(client);
            CFRelease(server);
            return 4;
        }
        CLIENT.store(client, Ordering::Release);
        if CarPlayControlClientStart(client) != 0 {
            control(server, c"stopServer");
            CFRelease(client);
            CFRelease(server);
            return 7;
        }
        notice(b"AVH receiver entered AirPlay run loop\n");
        CFRunLoopRun();
        CLIENT.store(null_mut(), Ordering::Release);
        CarPlayControlClientStop(client);
        CFRelease(client);
        let result = control(server, c"stopServer");
        CFRelease(server);
        if result == 0 {
            0
        } else {
            5
        }
    }
}
