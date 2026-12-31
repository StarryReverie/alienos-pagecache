use alloc::boxed::Box;
use core::{
    ops::{Deref, DerefMut},
    sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
};

use config::{FRAME_BITS, FRAME_SIZE};
use ksync::Mutex;
use log::trace;
use memory_addr::{PhysAddr, VirtAddr};
use page_table::{NotLeafPage, PagingIf, Rv64PTE, ENTRY_COUNT};
use pager::{PageAllocator, PageAllocatorExt};
use platform::println;
use ptable::PhysPage;

#[cfg(not(feature = "pager_bitmap"))]
compile_error!("pager_bitmap is currently the supported frame allocator backend");

pub struct FrameAllocatorState {
    inner: pager::Bitmap<0>,
    managed: usize,
    free: usize,
    low: usize,
    high: usize,
    pressure_sequence: u64,
    pressure_latched: bool,
    last_request: usize,
    last_free_before: usize,
    last_free_after: usize,
}

impl FrameAllocatorState {
    const fn new() -> Self {
        Self {
            inner: pager::Bitmap::new(),
            managed: 0,
            free: 0,
            low: 0,
            high: 0,
            pressure_sequence: 0,
            pressure_latched: false,
            last_request: 0,
            last_free_before: 0,
            last_free_after: 0,
        }
    }
}

pub static FRAME_ALLOCATOR: Mutex<FrameAllocatorState> = Mutex::new(FrameAllocatorState::new());
static PRESSURE_WAKE_SEQUENCE: AtomicU64 = AtomicU64::new(0);
static PRESSURE_LATCHED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameAllocatorStats {
    pub managed: usize,
    pub free: usize,
    pub low: usize,
    pub high: usize,
    pub pressure_sequence: u64,
    pub pressure_latched: bool,
    pub last_request: usize,
    pub last_free_before: usize,
    pub last_free_after: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameAllocOutcome {
    Frame(*mut u8),
    ReserveDenied,
    Exhausted,
}

fn rounded_frames(num: usize) -> usize {
    assert!(num > 0, "frame allocation must request at least one frame");
    num.next_power_of_two()
}

fn compute_watermarks(managed: usize) -> (usize, usize) {
    let low = core::cmp::max(64, (managed + 63) / 64);
    let high = core::cmp::max(low + 32, (managed + 31) / 32);
    assert!(
        low > 0 && low < high && high < managed,
        "invalid frame allocator watermarks for {} managed frames",
        managed
    );
    (low, high)
}

impl FrameAllocatorState {
    fn record_pressure(&mut self, request: usize, free_before: usize, free_after: usize) {
        if self.pressure_latched {
            return;
        }
        self.pressure_latched = true;
        PRESSURE_LATCHED.store(true, Ordering::Release);
        self.pressure_sequence = self.pressure_sequence.wrapping_add(1);
        PRESSURE_WAKE_SEQUENCE.fetch_add(1, Ordering::AcqRel);
        self.last_request = request;
        self.last_free_before = free_before;
        self.last_free_after = free_after;
    }

    fn note_free_locked(&mut self) {
        if self.free >= self.high && self.pressure_latched {
            self.pressure_latched = false;
            PRESSURE_LATCHED.store(false, Ordering::Release);
        }
    }

    fn allocate_locked(&mut self, pages: usize) -> Option<usize> {
        let free_before = self.free;
        let start = self.inner.alloc_pages(pages, FRAME_SIZE).ok()?;
        self.free = self.free.saturating_sub(pages);
        if self.free <= self.low {
            self.record_pressure(pages, free_before, self.free);
        }
        Some(start)
    }

    fn allocate_reserved_locked(&mut self, pages: usize) -> FrameAllocOutcome {
        if self.free.saturating_sub(pages) < self.low {
            let free = self.free;
            self.record_pressure(pages, free, free);
            return FrameAllocOutcome::ReserveDenied;
        }
        match self.inner.alloc_pages(pages, FRAME_SIZE) {
            Ok(start) => {
                let free_before = self.free;
                self.free = self.free.saturating_sub(pages);
                if self.free <= self.low {
                    self.record_pressure(pages, free_before, self.free);
                }
                FrameAllocOutcome::Frame((start << FRAME_BITS) as *mut u8)
            }
            Err(_) => FrameAllocOutcome::Exhausted,
        }
    }

    fn free_locked(&mut self, start: usize, pages: usize) {
        self.inner
            .free_pages(start, pages)
            .unwrap_or_else(|_| panic!("free frame start:{:#x},num:{} failed", start, pages));
        self.free = self.free.saturating_add(pages);
        self.note_free_locked();
    }
}

pub fn init_frame_allocator(start: usize, end: usize) {
    let page_start = start / FRAME_SIZE;
    let page_end = end / FRAME_SIZE;
    let page_count = page_end - page_start;
    println!(
        "Page start:{:#x},end:{:#x},count:{:#x}",
        page_start, page_end, page_count
    );
    let mut state = FRAME_ALLOCATOR.lock();
    state
        .inner
        .init(start..end)
        .expect("init frame allocator failed");
    let (managed, free) = state.inner.page_info();
    let (low, high) = compute_watermarks(managed);
    state.managed = managed;
    state.free = free;
    state.low = low;
    state.high = high;
    state.pressure_sequence = 0;
    state.pressure_latched = false;
    PRESSURE_LATCHED.store(false, Ordering::Release);
    PRESSURE_WAKE_SEQUENCE.store(0, Ordering::Release);
    state.last_request = 0;
    state.last_free_before = free;
    state.last_free_after = free;
    println!(
        "KERNEL_FRAME_WATERMARKS managed={} free={} low={} high={}",
        managed, free, low, high
    );
}

pub fn try_alloc_frames(num: usize) -> Option<*mut u8> {
    let pages = rounded_frames(num);
    let mut state = FRAME_ALLOCATOR.lock();
    match state.allocate_locked(pages) {
        Some(start) => Some((start << FRAME_BITS) as *mut u8),
        None => {
            if pages == 1 {
                let free = state.free;
                state.record_pressure(1, free, free);
            }
            None
        }
    }
}

pub fn try_alloc_cache_frames(num: usize) -> FrameAllocOutcome {
    let pages = rounded_frames(num);
    FRAME_ALLOCATOR.lock().allocate_reserved_locked(pages)
}

pub fn alloc_frames(num: usize) -> *mut u8 {
    try_alloc_frames(num).unwrap_or_else(|| panic!("alloc {} frame failed", num))
}

/// Convert a physical frame address to the kernel direct-map address.
/// The current RISC-V memory layout maps RAM at its physical address, but
/// callers receive the two addresses separately instead of assuming identity.
pub fn phys_to_kern_virt(phys_addr: usize) -> usize {
    phys_addr
}

pub fn free_frames(addr: *mut u8, num: usize) {
    let pages = rounded_frames(num);
    let start = addr as usize >> FRAME_BITS;
    FRAME_ALLOCATOR.lock().free_locked(start, pages);
}

pub fn frame_allocator_stats() -> FrameAllocatorStats {
    let state = FRAME_ALLOCATOR.lock();
    FrameAllocatorStats {
        managed: state.managed,
        free: state.free,
        low: state.low,
        high: state.high,
        pressure_sequence: state.pressure_sequence,
        pressure_latched: state.pressure_latched,
        last_request: state.last_request,
        last_free_before: state.last_free_before,
        last_free_after: state.last_free_after,
    }
}

pub fn set_frame_watermarks_for_test(low: usize, high: usize) -> bool {
    let mut state = FRAME_ALLOCATOR.lock();
    if low == 0 || low >= high || high >= state.managed {
        return false;
    }
    state.low = low;
    state.high = high;
    state.note_free_locked();
    true
}

pub fn pressure_wake_sequence() -> u64 {
    PRESSURE_WAKE_SEQUENCE.load(Ordering::Acquire)
}

pub fn pressure_latched() -> bool {
    PRESSURE_LATCHED.load(Ordering::Acquire)
}

pub fn clear_pressure_latch() {
    let mut state = FRAME_ALLOCATOR.lock();
    state.pressure_latched = false;
    PRESSURE_LATCHED.store(false, Ordering::Release);
}

pub fn notify_reclaim_eligible() {
    PRESSURE_WAKE_SEQUENCE.fetch_add(1, Ordering::AcqRel);
}

#[derive(Debug)]
pub struct FrameTracker {
    start_page: usize,
    page_count: usize,
    dealloc: bool,
}

extern "C" {
    fn strampoline();
}

impl FrameTracker {
    pub fn new(start_page: usize, page_count: usize, dealloc: bool) -> Self {
        Self {
            start_page,
            page_count,
            dealloc,
        }
    }
    pub fn create_trampoline() -> Self {
        let trampoline_phy_addr = strampoline as usize;
        assert_eq!(trampoline_phy_addr % FRAME_SIZE, 0);
        Self {
            start_page: trampoline_phy_addr >> FRAME_BITS,
            page_count: 1,
            dealloc: false,
        }
    }

    pub fn start(&self) -> usize {
        self.start_page << FRAME_BITS
    }
}

impl PhysPage for FrameTracker {
    fn phys_addr(&self) -> PhysAddr {
        PhysAddr::from(self.start())
    }

    fn as_bytes(&self) -> &[u8] {
        self.deref()
    }

    fn as_mut_bytes(&mut self) -> &mut [u8] {
        self.deref_mut()
    }
    fn read_value_atomic(&self, offset: usize) -> usize {
        let ptr = self.start() + offset;
        unsafe {
            AtomicUsize::from_ptr(ptr as *mut usize).load(core::sync::atomic::Ordering::Relaxed)
        }
    }
    fn write_value_atomic(&mut self, offset: usize, value: usize) {
        let ptr = self.start() + offset;
        unsafe {
            AtomicUsize::from_ptr(ptr as *mut usize)
                .store(value, core::sync::atomic::Ordering::Relaxed)
        }
    }
}

impl Drop for FrameTracker {
    fn drop(&mut self) {
        if self.dealloc {
            trace!("drop frame tracker: {:#x?}", self);
            free_frames(self.start() as *mut u8, self.page_count);
        }
    }
}

impl Deref for FrameTracker {
    type Target = [u8];

    fn deref(&self) -> &Self::Target {
        unsafe {
            core::slice::from_raw_parts(self.start() as *const u8, FRAME_SIZE * self.page_count)
        }
    }
}
impl DerefMut for FrameTracker {
    fn deref_mut(&mut self) -> &mut Self::Target {
        unsafe {
            core::slice::from_raw_parts_mut(self.start() as *mut u8, FRAME_SIZE * self.page_count)
        }
    }
}

pub fn alloc_frame_trackers(count: usize) -> FrameTracker {
    let frame = try_alloc_frames(count)
        .unwrap_or_else(|| panic!("alloc {} frame failed", count));
    let start_page = frame as usize >> FRAME_BITS;
    trace!("alloc frame [{}] start page: {:#x}", count, start_page);
    FrameTracker::new(start_page, count, true)
}

pub struct VmmPageAllocator;

impl NotLeafPage<Rv64PTE> for FrameTracker {
    fn phys_addr(&self) -> PhysAddr {
        PhysAddr::from(self.start_page << FRAME_BITS)
    }

    fn virt_addr(&self) -> VirtAddr {
        VirtAddr::from(self.start_page << FRAME_BITS)
    }

    fn zero(&self) {
        let ptr = self.start();
        unsafe {
            core::ptr::write_bytes(ptr as *mut u8, 0, self.page_count * FRAME_SIZE);
        }
    }

    fn as_pte_slice<'a>(&self) -> &'a [Rv64PTE] {
        let ptr = self.start();
        unsafe { core::slice::from_raw_parts(ptr as _, ENTRY_COUNT) }
    }

    fn as_pte_mut_slice<'a>(&self) -> &'a mut [Rv64PTE] {
        let ptr = self.start();
        unsafe { core::slice::from_raw_parts_mut(ptr as _, ENTRY_COUNT) }
    }
}

impl PagingIf<Rv64PTE> for VmmPageAllocator {
    fn alloc_frame() -> Option<Box<dyn NotLeafPage<Rv64PTE>>> {
        let frame = alloc_frame_trackers(1);
        Some(Box::new(frame))
    }
}
