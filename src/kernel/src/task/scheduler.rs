use alloc::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use arch::hart_id;
use basic::sync::Mutex;
use interface::SchedulerDomain;
use shared_heap::DBox;
use spin::Once;
use task_meta::{TaskSchedulingInfo, TaskStatus};

use super::{processor::schedule, resource::TaskMetaExt};
use crate::{
    error::{AlienError, AlienResult},
    task::processor::current_task,
};
type Tid = usize;
static TASK_MAP: Mutex<BTreeMap<Tid, Arc<Mutex<TaskMetaExt>>>> = Mutex::new(BTreeMap::new());
static TASK_REGISTRY: Mutex<BTreeMap<Tid, Arc<Mutex<TaskMetaExt>>>> = Mutex::new(BTreeMap::new());
pub(super) static GLOBAL_SCHEDULER: Once<Arc<dyn SchedulerDomain>> = Once::new();

#[macro_export]
macro_rules! global_scheduler {
    () => {
        GLOBAL_SCHEDULER.get().unwrap()
    };
}

pub fn set_scheduler(scheduler: Arc<dyn SchedulerDomain>) {
    GLOBAL_SCHEDULER.call_once(|| scheduler);
}

pub fn add_task(task_meta: Arc<Mutex<TaskMetaExt>>) {
    log::warn!("<add_task>: {:?}", task_meta.lock().tid());
    let scheduling_info = task_meta.lock().take_scheduling_info();
    TASK_MAP.lock().insert(scheduling_info.tid, task_meta);
    global_scheduler!().add_task(scheduling_info).unwrap();
}

pub fn fetch_task() -> Option<Arc<Mutex<TaskMetaExt>>> {
    let info = DBox::new(TaskSchedulingInfo::default());
    assert_eq!(info.domain_id(), 0);
    let scheduling_info = global_scheduler!().fetch_task(info).unwrap();
    assert_eq!(scheduling_info.domain_id(), 0);
    if scheduling_info.tid != usize::MAX {
        let task = TASK_MAP.lock().remove(&scheduling_info.tid).unwrap();
        task.lock().set_sched_info(scheduling_info);
        return Some(task);
    }
    None
}

/// A task that has called the kernel wait operation or is parked waiting for
/// a wakeup. `on_cpu` is true until the hart has actually switched away from
/// the task, so a wakeup during that window only marks it ready; the hart's
/// return to the idle loop enqueues it exactly once.
struct WaitEntry {
    task: Arc<Mutex<TaskMetaExt>>,
    on_cpu: bool,
    woken: bool,
}

struct WaitQueue {
    waiters: BTreeMap<Tid, WaitEntry>,
    pending: BTreeSet<Tid>,
}

impl WaitQueue {
    const fn new() -> Self {
        Self {
            waiters: BTreeMap::new(),
            pending: BTreeSet::new(),
        }
    }
}

static TASK_WAIT_QUEUE: Mutex<WaitQueue> = Mutex::new(WaitQueue::new());
pub static TASK_EXIT_QUEUE: Mutex<BTreeMap<Tid, Arc<Mutex<TaskMetaExt>>>> =
    Mutex::new(BTreeMap::new());

/// Register a new task before it is handed to the scheduler. New tasks start
/// in the parked state and are made runnable through `wake_up_wait_task`.
pub fn register_new_task(tid: Tid, task: Arc<Mutex<TaskMetaExt>>) {
    let mut queue = TASK_WAIT_QUEUE.lock();
    TASK_REGISTRY.lock().insert(tid, task.clone());
    queue.waiters.insert(
        tid,
        WaitEntry {
            task,
            on_cpu: false,
            woken: false,
        },
    );
}

/// Complete the switch-out of the task that was running on this hart. This is
/// called from the idle loop after the task has actually left the CPU.
pub fn finish_switch_out(task: Arc<Mutex<TaskMetaExt>>) -> Option<Arc<Mutex<TaskMetaExt>>> {
    let tid = task.lock().tid();
    let mut enqueue = None;
    let mut queue = TASK_WAIT_QUEUE.lock();
    if let Some(entry) = queue.waiters.get_mut(&tid) {
        entry.on_cpu = false;
        if entry.woken {
            let entry = queue.waiters.remove(&tid).expect("woken waiter missing");
            enqueue = Some(entry.task);
        }
        return enqueue;
    }
    let status = task.lock().status();
    match status {
        TaskStatus::Ready => enqueue = Some(task),
        TaskStatus::Zombie => {
            task.lock().set_status(TaskStatus::Terminated);
            TASK_REGISTRY.lock().remove(&tid);
        }
        _ => {}
    }
    enqueue
}

pub fn wait_now() {
    let task = current_task().unwrap();
    let tid = task.lock().tid();
    let mut queue = TASK_WAIT_QUEUE.lock();
    if queue.pending.remove(&tid) {
        // A wakeup arrived before the task parked. Consume it here so the
        // task does not sleep through the event.
        return;
    }
    task.lock().set_status(TaskStatus::Waiting);
    queue.waiters.insert(
        tid,
        WaitEntry {
            task,
            on_cpu: true,
            woken: false,
        },
    );
    drop(queue);
    schedule();
}

pub fn wake_up_wait_task(tid: Tid) {
    let mut to_enqueue = None;
    {
        let mut queue = TASK_WAIT_QUEUE.lock();
        if let Some(entry) = queue.waiters.get_mut(&tid) {
            if entry.woken {
                return;
            }
            entry.woken = true;
            entry.task.lock().set_status(TaskStatus::Ready);
            if !entry.on_cpu {
                if let Some(entry) = queue.waiters.remove(&tid) {
                    to_enqueue = Some(entry.task);
                }
            }
        } else {
            // The task may have been woken between registering itself at a
            // higher-level wait site and calling `wait_now`. Remember one
            // pending wakeup for a live task instead of dropping it.
            let task = TASK_REGISTRY.lock().get(&tid).cloned();
            if let Some(task) = task {
                let status = task.lock().status();
                if matches!(status, TaskStatus::Running | TaskStatus::Ready) {
                    queue.pending.insert(tid);
                }
            }
        }
    }
    if let Some(task) = to_enqueue {
        add_task(task);
    }
}

pub fn yield_now() {
    let task = current_task().unwrap();
    task.lock().set_status(TaskStatus::Ready);
    let tid = task.lock().tid();
    log::warn!("yield_now: {:?}", tid);
    schedule();
}

pub fn exit_now() {
    let task = current_task().unwrap();
    let tid = task.lock().tid();
    {
        let mut queue = TASK_WAIT_QUEUE.lock();
        queue.pending.remove(&tid);
        queue.waiters.remove(&tid);
    }
    task.lock().set_status(TaskStatus::Zombie);
    TASK_EXIT_QUEUE.lock().insert(tid, task);
    schedule();
}

pub fn remove_task(tid: Tid) {
    let task = TASK_EXIT_QUEUE.lock().remove(&tid).unwrap();
    {
        let mut queue = TASK_WAIT_QUEUE.lock();
        queue.pending.remove(&tid);
        queue.waiters.remove(&tid);
    }
    TASK_REGISTRY.lock().remove(&tid);
    let status = task.lock().status();
    assert_eq!(status, TaskStatus::Terminated);
    assert_eq!(Arc::strong_count(&task), 1);
}

pub fn is_task_exit(tid: Tid) -> bool {
    let guard = TASK_EXIT_QUEUE.lock();
    let task = guard.get(&tid);
    if let Some(task) = task {
        let status = task.lock().status();
        let ref_count = Arc::strong_count(task);
        return status == TaskStatus::Terminated && ref_count == 1;
    }
    false
}

pub fn set_task_priority(nice: i8) {
    let task = current_task().unwrap();
    let tid = task.lock().tid();
    task.lock().scheduling_info.as_mut().unwrap().set_nice(nice);
    println_color!(32, "tid: {}, set_task_priority: {:?}", tid, nice);
}

pub fn get_task_priority() -> i8 {
    let task = current_task().unwrap();
    let guard = task.lock();
    guard.scheduling_info.as_ref().unwrap().nice()
}

pub fn set_task_affinity(mask: usize) -> AlienResult<()> {
    let topology = platform::cpu_topology();
    let online = topology.online_mask();
    let x100 = topology.x100_mask & online;
    let a100 = topology.a100_mask & online;

    // A task may be restricted within one core class, but it must not mix
    // X100 and A100: the two classes have incompatible VLEN semantics.
    if mask == 0
        || mask & !online != 0
        || mask & (x100 | a100) != mask
        || (mask & x100 != 0 && mask & a100 != 0)
    {
        return Err(AlienError::EINVAL);
    }

    let task = current_task().ok_or(AlienError::EINVAL)?;
    let mut guard = task.lock();
    let old_mask = guard
        .scheduling_info
        .as_ref()
        .map(|info| info.cpus_allowed)
        .ok_or(AlienError::EINVAL)?;
    let old_is_ai = old_mask & a100 != 0;
    let new_is_ai = mask & a100 != 0;
    if guard.vector_used && old_is_ai != new_is_ai {
        return Err(AlienError::EINVAL);
    }
    guard.scheduling_info.as_mut().unwrap().cpus_allowed = mask;
    Ok(())
}

pub fn get_task_affinity() -> AlienResult<usize> {
    let task = current_task().ok_or(AlienError::EINVAL)?;
    let guard = task.lock();
    guard
        .scheduling_info
        .as_ref()
        .map(|info| info.cpus_allowed)
        .ok_or(AlienError::EINVAL)
}

pub fn get_task_cpu() -> usize {
    hart_id()
}

pub fn clear_vector_state() -> AlienResult<()> {
    let task = current_task().ok_or(AlienError::EINVAL)?;
    task.lock().clear_vector_state();
    Ok(())
}
