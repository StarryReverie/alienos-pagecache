use core::ops::{Deref, DerefMut, Range};

use config::FRAME_SIZE;
use io::frame::BasicFrame;
use shared_heap::domain_id;

#[derive(Debug)]
pub struct FrameTracker(BasicFrame);

#[derive(Debug)]
pub enum FrameAllocation {
    Frame(FrameTracker),
    ReserveDenied,
    Exhausted,
}

impl Deref for FrameTracker {
    type Target = BasicFrame;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for FrameTracker {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl FrameTracker {
    /// Allocate `page_count` pages and return a fallible frame tracker.
    pub fn try_new(page_count: usize) -> Option<Self> {
        let frame = corelib::try_alloc_raw_frame(page_count, domain_id())?;
        Some(Self(BasicFrame {
            paddr: frame.paddr,
            kaddr: frame.kaddr,
            page_count,
            dealloc: true,
        }))
    }

    pub fn try_new_cache(page_count: usize) -> FrameAllocation {
        match corelib::try_alloc_cache_raw_frame(page_count, domain_id()) {
            corelib::CacheFrameAllocOutcome::Frame(frame) => {
                FrameAllocation::Frame(Self(BasicFrame {
                    paddr: frame.paddr,
                    kaddr: frame.kaddr,
                    page_count,
                    dealloc: true,
                }))
            }
            corelib::CacheFrameAllocOutcome::ReserveDenied => FrameAllocation::ReserveDenied,
            corelib::CacheFrameAllocOutcome::Exhausted => FrameAllocation::Exhausted,
        }
    }

    pub fn try_new_wait(page_count: usize) -> Option<Self> {
        const MAX_RECLAIM_ROUNDS: usize = 4096;
        if page_count != 1 {
            return Self::try_new(page_count);
        }
        let mut rounds = 0usize;
        loop {
            if let Some(frame) = Self::try_new(1) {
                return Some(frame);
            }
            if !corelib::pressure_latched() {
                return None;
            }
            match corelib::pressure_wait_external() {
                Ok(true) => {}
                Ok(false) => continue,
                Err(_) => return None,
            }
            if rounds >= MAX_RECLAIM_ROUNDS {
                let _ = corelib::pressure_clear_external_waiter();
                return None;
            }
            if corelib::wait_now().is_err() {
                let _ = corelib::pressure_clear_external_waiter();
                return None;
            }
            let _ = corelib::pressure_clear_external_waiter();
            rounds += 1;
        }
    }

    /// Allocate `page_count` pages and return a `FrameTracker` pointing to the start of the allocated memory.
    pub fn new(page_count: usize) -> Self {
        Self::try_new(page_count).expect("frame allocation failed")
    }
    pub fn create_trampoline() -> Self {
        let trampoline_phy_addr = corelib::trampoline_addr();
        Self(BasicFrame {
            paddr: trampoline_phy_addr,
            kaddr: trampoline_phy_addr,
            page_count: 1,
            dealloc: false,
        })
    }
    pub fn from_phy_range(r: Range<usize>) -> Self {
        assert_eq!(r.start % FRAME_SIZE, 0);
        assert_eq!(r.end % FRAME_SIZE, 0);
        Self(BasicFrame {
            paddr: r.start,
            kaddr: r.start,
            page_count: (r.end - r.start) / FRAME_SIZE,
            dealloc: false,
        })
    }
}

impl Drop for FrameTracker {
    fn drop(&mut self) {
        if self.dealloc {
            corelib::free_raw_frame(
                corelib::RawFrame {
                    paddr: self.paddr,
                    kaddr: self.kaddr,
                },
                self.page_count,
                domain_id(),
            );
        }
    }
}
