use alloc::{sync::Arc, vec::Vec};

use basic::println;
use spin::Lazy;

use crate::{kthread, processor::add_task, task::Task, vfs_shim::read_all};

pub static INIT_PROCESS: Lazy<Arc<Task>> = Lazy::new(|| {
    let mut data = Vec::new();
    read_all("/tests/init", &mut data);
    assert!(!data.is_empty());
    let task = Task::from_elf("/tests/init", data.as_slice()).unwrap();
    Arc::new(task)
});

/// 将初始进程加入进程池中进行调度
pub fn init_task() {
    kthread::ktread_create(kthread_pressure_worker, "pressure_reclaim").unwrap();
    let task = INIT_PROCESS.clone();
    add_task(task);
}

fn kthread_pressure_worker() {
    if let Err(error) = basic::register_pressure_worker() {
        basic::println!("pressure worker registration failed: {:?}", error);
        loop {
            let _ = basic::yield_now();
        }
    }
    loop {
        let stats = basic::frame_allocator_stats();
        if stats.pressure_latched && stats.free < stats.high {
            let max_frames = core::cmp::min(stats.high - stats.free, 32).max(1);
            match crate::vfs_shim::reclaim_batch(max_frames) {
                Ok(result) if result.freed > 0 => {
                    basic::pressure_wake_external_waiters();
                    let _ = basic::yield_now();
                }
                Ok(result) if result.reason == interface::RECLAIM_TEMPORARILY_PINNED => {
                    let _ = basic::wait_now();
                }
                Ok(result) if result.reason == interface::RECLAIM_REPLACEMENT_BUSY => {
                    let _ = basic::yield_now();
                }
                Ok(_) | Err(_) => {
                    basic::pressure_no_progress();
                    let _ = basic::wait_now();
                }
            }
            continue;
        }
        let sequence = basic::pressure_wake_sequence();
        let stats = basic::frame_allocator_stats();
        if stats.pressure_latched && stats.free < stats.high {
            continue;
        }
        if basic::pressure_wake_sequence() != sequence {
            continue;
        }
        let _ = basic::wait_now();
    }
}
