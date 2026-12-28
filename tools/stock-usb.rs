#![no_std]
#![no_main]
//! ARM transport fixture solely for QEMU's internal USB bus. Linked against the
//! stock glibc, libusb and libaapsink exported by the verified lab filesystem.
//! Use Pioneer bus selection, device initialization and both synchronous
//! transfers. AAP version exchange only. No credentials or session keys.
use core::{
    ffi::{c_int, c_void},
    ptr,
};
type Handle = *mut c_void;
include!("../receiver/platform/start.rs");
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { _exit(98) }
}
extern "C" {
    fn _exit(status: c_int) -> !;
    fn getppid() -> c_int;
    fn access(path: *const u8, flags: c_int) -> c_int;
    fn usleep(microseconds: u32) -> c_int;
    fn libusb_init(ctx: *mut Handle) -> c_int;
    fn libusb_get_device_list(ctx: Handle, list: *mut *mut Handle) -> isize;
    fn libusb_free_device_list(list: *mut Handle, unref: c_int);
    fn libusb_get_bus_number(dev: Handle) -> u8;
    fn libusb_get_device_descriptor(dev: Handle, desc: *mut u16) -> c_int;
    fn libusb_release_interface(dev: Handle, i: c_int) -> c_int;
    fn libusb_close(dev: Handle);
    fn libusb_exit(ctx: Handle);
    #[link_name = "_ZN7android13PipeTransport13enableUsbPortEi"]
    fn enable(ctx: *mut BulkContext, number: c_int);
    #[link_name = "_ZN7android13PipeTransport10initDeviceEP13libusb_device"]
    fn initialize(ctx: *mut BulkContext, dev: Handle) -> u8;
    #[link_name = "_ZN7android13PipeTransport8readdataEPvj"]
    fn stock_read(test: *const BulkContext, data: *mut u8, n: u32) -> c_int;
    #[link_name = "_ZN7android13PipeTransport9writedataEPvj"]
    fn stock_write(test: *const BulkContext, data: *mut u8, n: u32) -> c_int;
}
// Test storage for the synchronous Android Open Accessory descriptor path.
// No inferred endpoints are written into the object. The library sets them.
#[repr(C, align(8))]
struct BulkContext {
    unused: [u8; 56],
    device: Handle,
    padding: [u8; 16],
    interface: u8,
    input: u8,
    output: u8,
    bus_mask: u8,
    connected: u8,
    tail: [u8; 47],
}
const _: () = assert!(
    core::mem::offset_of!(BulkContext, device) == 0x38
        && core::mem::offset_of!(BulkContext, input) == 0x4d
        && core::mem::offset_of!(BulkContext, output) == 0x4e
);
#[no_mangle]
pub extern "C" fn entry() -> c_int {
    // SAFETY: ARM hard-float glibc ABI. The test links only the previously
    // checked 8.11 ELF files. Pointers are live for each synchronous transfer.
    unsafe {
        if getppid() != 1 || access(c"/tmp/avh-virtual-usb".as_ptr().cast(), 0) != 0 {
            return 10;
        }
        let mut ctx = ptr::null_mut();
        if libusb_init(&mut ctx) != 0 {
            return 12;
        }
        let mut transport: BulkContext = core::mem::zeroed();
        for _ in 0..100 {
            let mut list = ptr::null_mut();
            let count = libusb_get_device_list(ctx, &mut list);
            if count < 0 {
                return 11;
            }
            for index in 0..count {
                let dev = *list.offset(index);
                let mut desc = [0u16; 9];
                if libusb_get_device_descriptor(dev, desc.as_mut_ptr()) != 0
                    || desc[4] != 0x18d1
                    || desc[5] != 0x2d00
                {
                    continue;
                }
                let number = libusb_get_bus_number(dev);
                if !matches!(number, 1 | 2) {
                    return 31;
                }
                enable(&mut transport, number as c_int);
                if initialize(&mut transport, dev) != 1 {
                    return 32;
                }
                if transport.connected != number
                    || transport.input != 0x81
                    || transport.output != 2
                    || transport.interface != 0
                    || transport.device.is_null()
                {
                    return 33;
                }
                break;
            }
            libusb_free_device_list(list, 1);
            if !transport.device.is_null() {
                break;
            }
            usleep(50000);
        }
        let device = transport.device;
        if device.is_null() {
            libusb_exit(ctx);
            return 13;
        }
        let mut req = [0u8, 3, 0, 6, 0, 1, 0, 1, 0, 7];
        let mut result = 0;
        if stock_write(&transport, req.as_mut_ptr(), 10) != 10 {
            result = 15;
        }
        let mut buf = [0u8; 12];
        let mut count = 0;
        for _ in 0..20 {
            if result != 0 || count == 12 {
                break;
            }
            let n = stock_read(&transport, buf.as_mut_ptr().add(count), 12 - count as u32);
            if n < 0 || n as usize > 12 - count {
                result = 16;
                break;
            }
            count += n as usize;
        }
        if result == 0 && (count != 12 || buf != [0u8, 3, 0, 8, 0, 2, 0, 1, 0, 7, 0, 0]) {
            result = 17;
        }
        libusb_release_interface(device, 0);
        libusb_close(device);
        libusb_exit(ctx);
        result
    }
}
