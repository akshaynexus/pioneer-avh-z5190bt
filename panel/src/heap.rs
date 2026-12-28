//! Memory comes from the application owner. No hard-coded RAM addresses or OS allocator.
use core::{
    alloc::{GlobalAlloc, Layout},
    panic::PanicInfo,
    ptr::{self, NonNull},
    sync::atomic::{AtomicUsize, Ordering},
};
use linked_list_allocator::Heap;
use spin::Mutex;

static HEAP: Mutex<Heap> = Mutex::new(Heap::empty());
static PEAK: AtomicUsize = AtomicUsize::new(0);

#[global_allocator]
static ALLOCATOR: Arena = Arena;
struct Arena;

// SAFETY: the owner assigns one exclusive, permanent region before creating any
// UI objects. All allocations and frees are serialized. Never call from an ISR.
unsafe impl GlobalAlloc for Arena {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let mut heap = HEAP.lock();
        let data = heap.allocate_first_fit(layout);
        PEAK.fetch_max(heap.used(), Ordering::Relaxed);
        data.map_or(ptr::null_mut(), |p| p.as_ptr())
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        // SAFETY: GlobalAlloc requires the original live pointer and layout.
        unsafe {
            HEAP.lock().deallocate(NonNull::new_unchecked(p), layout);
        }
    }
}

extern "C" {
    // An unrecoverable fault must leave control with board supervision. The
    // callback cannot allocate, depend on unwinding or reenter the application.
    fn material_board_fault(reason: u32) -> !;
}
#[panic_handler]
fn fault(_: &PanicInfo) -> ! {
    // SAFETY: the owner supplies this required non-returning symbol at link time.
    unsafe { material_board_fault(1) }
}

/// # Safety
/// The aligned arena must be writable, exclusive and live for this boot.
/// The immutable catalog stays resident across application restarts.
#[no_mangle]
pub unsafe extern "C" fn material_memory(base: *mut u8, bytes: usize) -> i32 {
    if base.is_null()
        || !(base as usize).is_multiple_of(16)
        || !(6 * 1024 * 1024..=isize::MAX as usize).contains(&bytes)
        || (base as usize).checked_add(bytes).is_none()
    {
        return -1;
    }
    let mut heap = HEAP.lock();
    if heap.size() != 0 {
        return -2;
    }
    // SAFETY: conditions above plus the exclusive caller allocation.
    unsafe { heap.init(base, bytes) }
    0
}
pub fn ready() -> bool {
    HEAP.lock().size() != 0
}
#[no_mangle]
pub extern "C" fn material_heap_peak() -> usize {
    PEAK.load(Ordering::Relaxed)
}
