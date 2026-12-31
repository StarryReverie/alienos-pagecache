use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use basic::sync::Mutex;

use crate::{
    error::{AlienError, AlienResult},
    task::{current_task, wake_up_wait_task},
};

static WORKER_TID: AtomicUsize = AtomicUsize::new(usize::MAX);
static LAST_WAKE_SEQUENCE: AtomicU64 = AtomicU64::new(0);
static EXTERNAL_WAITERS: Mutex<Vec<usize>> = Mutex::new(Vec::new());
static HAS_EXTERNAL_WAITERS: AtomicBool = AtomicBool::new(false);

fn worker_tid() -> AlienResult<usize> {
    current_task()
        .map(|task| task.lock().tid())
        .ok_or(AlienError::EINVAL)
}

pub fn register_worker() -> AlienResult<()> {
    let tid = worker_tid()?;
    match WORKER_TID.compare_exchange(
        usize::MAX,
        tid,
        Ordering::AcqRel,
        Ordering::Acquire,
    ) {
        Ok(_) => {
            LAST_WAKE_SEQUENCE.store(mem::pressure_wake_sequence(), Ordering::Release);
            Ok(())
        }
        Err(existing) if existing == tid => Ok(()),
        Err(_) => Err(AlienError::EBUSY),
    }
}

pub fn unregister_worker() -> AlienResult<()> {
    let tid = worker_tid()?;
    WORKER_TID
        .compare_exchange(tid, usize::MAX, Ordering::AcqRel, Ordering::Acquire)
        .map(|_| ())
        .map_err(|_| AlienError::EINVAL)
}

pub fn wait_external() -> AlienResult<bool> {
    let tid = worker_tid()?;
    let mut waiters = EXTERNAL_WAITERS.lock();
    if !waiters.contains(&tid) {
        waiters.push(tid);
    }
    let should_wait = mem::pressure_latched() && mem::frame_allocator_stats().free == 0;
    if !should_wait {
        waiters.retain(|entry| *entry != tid);
    }
    HAS_EXTERNAL_WAITERS.store(!waiters.is_empty(), Ordering::Release);
    Ok(should_wait)
}

pub fn clear_external_waiter() -> AlienResult<()> {
    let tid = worker_tid()?;
    let mut waiters = EXTERNAL_WAITERS.lock();
    waiters.retain(|entry| *entry != tid);
    HAS_EXTERNAL_WAITERS.store(!waiters.is_empty(), Ordering::Release);
    Ok(())
}

pub fn wake_external_waiters() {
    let waiters = {
        let mut guard = EXTERNAL_WAITERS.lock();
        let waiters = core::mem::take(&mut *guard);
        HAS_EXTERNAL_WAITERS.store(false, Ordering::Release);
        waiters
    };
    for tid in waiters {
        let _ = wake_up_wait_task(tid);
    }
}

pub fn pump() {
    let sequence = mem::pressure_wake_sequence();
    if !mem::pressure_latched() {
        LAST_WAKE_SEQUENCE.store(sequence, Ordering::Release);
        if HAS_EXTERNAL_WAITERS.load(Ordering::Acquire) {
            wake_external_waiters();
        }
        return;
    }
    let old = LAST_WAKE_SEQUENCE.load(Ordering::Acquire);
    if old == sequence {
        return;
    }
    if LAST_WAKE_SEQUENCE
        .compare_exchange(old, sequence, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        let tid = WORKER_TID.load(Ordering::Acquire);
        if tid != usize::MAX {
            let _ = wake_up_wait_task(tid);
        }
    }
}
