// Shared Unicorn ARM32 test harness. No host or peripheral I/O is mapped.
use std::{ffi::c_void, ptr};
type Handle = *mut c_void;
#[link(name = "unicorn")]
extern "C" {
    fn uc_open(arch: i32, mode: i32, handle: *mut Handle) -> i32;
    fn uc_close(uc: Handle) -> i32;
    fn uc_mem_map(uc: Handle, addr: u64, size: usize, perms: u32) -> i32;
    fn uc_mem_write(uc: Handle, addr: u64, data: *const u8, size: usize) -> i32;
    fn uc_mem_read(uc: Handle, addr: u64, data: *mut u8, size: usize) -> i32;
    fn uc_reg_write(uc: Handle, reg: i32, value: *const u32) -> i32;
    fn uc_reg_read(uc: Handle, reg: i32, value: *mut u32) -> i32;
    fn uc_emu_start(uc: Handle, begin: u64, until: u64, timeout: u64, count: usize) -> i32;
    #[allow(dead_code)]
    fn uc_ctl(uc: Handle, control: i32, ...) -> i32;
    #[allow(dead_code)]
    fn uc_emu_stop(uc: Handle) -> i32;
    #[allow(dead_code)]
    fn uc_hook_add(
        uc: Handle,
        hh: *mut usize,
        hook_type: i32,
        callback: *mut c_void,
        user_data: *mut c_void,
        begin: u64,
        end: u64,
        ...
    ) -> i32;
    #[allow(dead_code)]
    fn uc_hook_del(uc: Handle, hh: usize) -> i32;
}
#[allow(dead_code)]
const UC_CTL_TB_FLUSH: i32 = (1 << 30) | 10;
const SP: i32 = 12;
const LR: i32 = 10;
const PC: i32 = 11;
const R0: i32 = 66;
const STOP: u32 = 0xf00000;
const OUT: u32 = 0xe00000;
struct Cpu(Handle);
impl Drop for Cpu {
    fn drop(&mut self) {
        unsafe {
            uc_close(self.0);
        }
    }
}
impl Cpu {
    fn new(thumb: bool) -> Self {
        let mut u = ptr::null_mut();
        // SAFETY: Unicorn 2.x ABI. The wrapper owns the sole handle, closes it
        // once, and passes only live u32 registers and bounded Rust buffers.
        assert_eq!(unsafe { uc_open(1, if thumb { 16 } else { 0 }, &mut u) }, 0);
        let cpu = Self(u);
        cpu.map(OUT, 4096, 3); // data + stack, read/write without execute
        cpu
    }
    fn map(&self, addr: u32, len: usize, perms: u32) {
        assert_eq!(unsafe { uc_mem_map(self.0, addr.into(), len, perms) }, 0);
    }
    fn write(&self, addr: u32, bytes: &[u8]) {
        assert_eq!(
            unsafe { uc_mem_write(self.0, addr.into(), bytes.as_ptr(), bytes.len()) },
            0
        );
    }
    fn load(&self, addr: u32, bytes: &[u8]) {
        let page = addr & !4095;
        let size = (bytes.len() + (addr - page) as usize + 4095) & !4095;
        self.map(page, size, 5); // read/execute in guest
        self.write(addr, bytes);
    }
    fn set(&self, reg: i32, value: u32) {
        assert_eq!(unsafe { uc_reg_write(self.0, reg, &value) }, 0);
    }
    fn reg(&self, reg: i32) -> u32 {
        let mut val = 0;
        assert_eq!(unsafe { uc_reg_read(self.0, reg, &mut val) }, 0);
        val
    }
    fn get(&self, addr: u32) -> u32 {
        let mut buf = [0u8; 4];
        assert_eq!(
            unsafe { uc_mem_read(self.0, addr.into(), buf.as_mut_ptr(), 4) },
            0
        );
        u32::from_le_bytes(buf)
    }
    #[allow(dead_code)]
    fn stop(&self) {
        // SAFETY: self.0 is a live Unicorn handle.
        assert_eq!(unsafe { uc_emu_stop(self.0) }, 0);
    }
    #[allow(dead_code)]
    fn flush_tb(&self) {
        // SAFETY: UC_CTL_TB_FLUSH takes no extra arguments.
        assert_eq!(unsafe { uc_ctl(self.0, UC_CTL_TB_FLUSH) }, 0);
    }
    #[allow(dead_code)]
    fn with_code_hook<F, R>(&self, begin: u32, end: u32, mut on_code: F, body: impl FnOnce() -> R) -> R
    where
        F: FnMut(u32),
    {
        extern "C" fn trampoline<F: FnMut(u32)>(
            _uc: Handle,
            addr: u64,
            _size: u32,
            user_data: *mut c_void,
        ) {
            // SAFETY: user_data points to the live stack-pinned F for the duration of the hook.
            let cb = unsafe { &mut *(user_data as *mut F) };
            cb(addr as u32);
        }
        struct HookGuard {
            uc: Handle,
            hh: usize,
        }
        impl Drop for HookGuard {
            fn drop(&mut self) {
                unsafe {
                    uc_hook_del(self.uc, self.hh);
                    uc_ctl(self.uc, UC_CTL_TB_FLUSH);
                }
            }
        }
        let mut hh: usize = 0;
        // SAFETY: UC_HOOK_CODE = 4; HookGuard unregisters the hook before on_code goes out of scope.
        // Flushing cached TBs ensures Unicorn re-translates already-JITed blocks and breaks direct
        // branch chaining so the code hook fires even on previously executed code.
        assert_eq!(
            unsafe {
                uc_hook_add(
                    self.0,
                    &mut hh,
                    4,
                    trampoline::<F> as *mut c_void,
                    (&mut on_code as *mut F).cast::<c_void>(),
                    begin.into(),
                    end.into(),
                )
            },
            0
        );
        self.flush_tb();
        let _guard = HookGuard { uc: self.0, hh };
        body()
    }
}
