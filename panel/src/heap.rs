//! Memory comes from the application owner. No hard-coded RAM addresses or OS allocator.
use avh_state::surface::FRAME;
use core::{
    alloc::{GlobalAlloc, Layout},
    panic::PanicInfo,
    ptr::{self, NonNull},
    sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering},
};
use linked_list_allocator::Heap;
use spin::Mutex;

static HEAP: Mutex<Heap> = Mutex::new(Heap::empty());
static PEAK: AtomicUsize = AtomicUsize::new(0);
// The compact application has one fixed-size drawing surface. Keeping it out
// of the first-fit list prevents menu and font allocations from splitting it.
// The same HEAP lock serializes both allocation paths.
static SURFACE: AtomicPtr<u8> = AtomicPtr::new(ptr::null_mut());
static DRAWING: AtomicBool = AtomicBool::new(false);

#[global_allocator]
static ALLOCATOR: Arena = Arena;
struct Arena;

// SAFETY: the owner assigns one exclusive, permanent region before creating any
// UI objects. All allocations and frees are serialized. Never call from an ISR.
unsafe impl GlobalAlloc for Arena {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let mut heap = HEAP.lock();
        let surface = SURFACE.load(Ordering::Relaxed);
        if !surface.is_null()
            && layout.size() == FRAME
            && layout.align() <= 16
            && !DRAWING.swap(true, Ordering::Relaxed)
        {
            PEAK.fetch_max(heap.used() + FRAME, Ordering::Relaxed);
            return surface;
        }
        let data = heap.allocate_first_fit(layout);
        let screen = usize::from(DRAWING.load(Ordering::Relaxed)) * FRAME;
        PEAK.fetch_max(heap.used() + screen, Ordering::Relaxed);
        data.map_or(ptr::null_mut(), |p| p.as_ptr())
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        let mut heap = HEAP.lock();
        if p == SURFACE.load(Ordering::Relaxed) {
            DRAWING.store(false, Ordering::Relaxed);
            return;
        }
        // SAFETY: GlobalAlloc requires the original live pointer and layout.
        unsafe { heap.deallocate(NonNull::new_unchecked(p), layout) }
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
    // SAFETY: the public caller supplies a private permanent region.
    unsafe { initialize(base, bytes, false) }
}

/// # Safety
/// Same ownership as material_memory. The controller port uses the smaller
/// allocation only for a single UI, without custom wallpaper or PCM traffic.
pub(crate) unsafe fn initialize(base: *mut u8, bytes: usize, compact: bool) -> i32 {
    let min = if compact { 0x1c_0000 } else { 6 * 1024 * 1024 };
    if base.is_null()
        || !(base as usize).is_multiple_of(16)
        || !(min..=isize::MAX as usize).contains(&bytes)
        || (base as usize).checked_add(bytes).is_none()
    {
        return -1;
    }
    let mut heap = HEAP.lock();
    if heap.size() != 0 {
        return -2;
    }
    let prefix = if compact {
        SURFACE.store(base, Ordering::Relaxed);
        FRAME
    } else {
        0
    };
    // SAFETY: both minimum sizes exceed the reserved prefix. The rest of the
    // arena is aligned, disjoint from the surface and exclusively owned.
    unsafe { heap.init(base.add(prefix), bytes - prefix) }
    0
}
pub fn ready() -> bool {
    HEAP.lock().size() != 0
}
#[no_mangle]
pub extern "C" fn material_heap_peak() -> usize {
    PEAK.load(Ordering::Relaxed)
}
