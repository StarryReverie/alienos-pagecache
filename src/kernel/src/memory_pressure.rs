use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use crate::{
    error::{AlienError, AlienResult},
    task::{current_task, wake_up_wait_task},
};

static WORKER_TID: AtomicUsize = AtomicUsize::new(usize::MAX);
static LAST_WAKE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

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

pub fn pump() {
    if !mem::pressure_latched() {
        LAST_WAKE_SEQUENCE.store(mem::pressure_wake_sequence(), Ordering::Release);
        return;
    }
    let sequence = mem::pressure_wake_sequence();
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
