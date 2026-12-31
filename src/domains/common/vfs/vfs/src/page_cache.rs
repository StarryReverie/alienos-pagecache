//! VFS-facing page cache policy. The bookkeeping module owns physical frames,
//! generation references, loading slots, retired pages, and indixes; this
//! module validates file identity, performs backend I/O without holding the
//! cache lock, publishes fills, and serves reads.

mod bookkeeping;
mod hooks;

use alloc::{collections::VecDeque, sync::Arc, vec::Vec};

use basic::{
    config::FRAME_SIZE, constants::LinuxErrno, sync::Mutex, vm::frame::FrameAllocation,
    vm::frame::FrameTracker, AlienResult,
};
use interface::DomainType;
use bookkeeping::{
    Admission, Admit, CacheStats, CompleteSuccess, FileIdentity, Lookup, PageCache, PageKey,
    PageToken, WaitOutcome, WaitTicket,
};
use hooks::TraceState;
use interface::{
    MapAcquireOutcome, MapRequest, MapTicket, MappedFrame, RevokeAck, TaskDomain, REVOKE_PENDING_FENCE,
};
use shared_heap::DVec;
use spin::Lazy;
use vfscore::{inode::VfsInode, utils::VfsNodeType};

use crate::shim::FsShimInode;

const PAGE_SIZE: usize = FRAME_SIZE;
const CAPACITY: usize = 256;

#[derive(Clone, Copy, PartialEq, Eq)]
enum AdmissionPolicy {
    Enabled,
    SuspendedAfterNamespaceChange,
    Replacing,
}

struct ReadCache {
    pages: PageCache,
    mutations: usize,
    mutation_epoch: u64,
    admission: AdmissionPolicy,
    saved_admission: Option<AdmissionPolicy>,
    replace_prepared: bool,
    reclaiming: bool,
    map_waiters: VecDeque<u64>,
    next_map_waiter: u64,
    hooks: hooks::Hooks,
}

impl ReadCache {
    fn begin_mutation(&mut self) {
        self.mutations += 1;
        self.mutation_epoch = self.mutation_epoch.wrapping_add(1);
        self.hooks.bump_epoch();
    }

    fn invalidate_range(
        &mut self,
        file: FileIdentity,
        size: u64,
        offset: u64,
        end: u64,
    ) -> Vec<Arc<bookkeeping::CachedPage>> {
        let first = offset.min(size) / PAGE_SIZE as u64;
        let last = end / PAGE_SIZE as u64;
        self.pages.invalidate_file(file, first, last)
    }

    fn begin_namespace_mutation(&mut self) -> Vec<Arc<bookkeeping::CachedPage>> {
        self.admission = AdmissionPolicy::SuspendedAfterNamespaceChange;
        self.mutations += 1;
        self.mutation_epoch = self.mutation_epoch.wrapping_add(1);
        self.hooks.bump_epoch();
        self.pages.invalidate_all()
    }

    fn begin_mutation_locked(&mut self) {
        self.mutations += 1;
        self.mutation_epoch = self.mutation_epoch.wrapping_add(1);
        self.hooks.bump_epoch();
    }
}

static CACHE: Lazy<Mutex<ReadCache>> = Lazy::new(|| {
    Mutex::new(ReadCache {
        pages: PageCache::new(CAPACITY),
        mutations: 0,
        mutation_epoch: 0,
        admission: AdmissionPolicy::Enabled,
        saved_admission: None,
        replace_prepared: false,
        reclaiming: false,
        map_waiters: VecDeque::new(),
        next_map_waiter: 1,
        hooks: hooks::Hooks::new(),
    })
});

impl Drop for PageToken {
    fn drop(&mut self) {
        let removed = {
            let mut state = CACHE.lock();
            state.pages.release(&self.page)
        };
        drop(removed);
        basic::notify_reclaim_eligible();
    }
}

fn wake_tasks(tids: &[usize]) {
    for &tid in tids {
        let _ = basic::wake_up_wait_task(tid);
    }
}

fn fat_inode(inode: &Arc<dyn VfsInode>) -> Option<Arc<FsShimInode>> {
    let shim = inode.clone().downcast_arc::<FsShimInode>().ok()?;
    (shim.fs_domain_ident().as_slice() == b"fatfs-1").then_some(shim)
}

pub fn may_be_fat_parent(path: &vfscore::path::VfsPath) -> bool {
    path.parent()
        .exists()
        .and_then(|parent| parent.inode())
        .map_or(true, |inode| fat_inode(&inode).is_some())
}

fn identity(shim: &FsShimInode, inode: &dyn VfsInode) -> Option<(FileIdentity, u64)> {
    let fs = shim.fs_domain();
    let domain = fs.domain_id();
    let stat = inode.get_attr().ok()?;
    if domain != fs.domain_id() || stat.st_dev == 0 || stat.st_ino == 0 {
        return None;
    }
    Some((
        FileIdentity {
            domain,
            mount: stat.st_dev,
            inode: stat.st_ino,
        },
        stat.st_size,
    ))
}

#[cfg(feature = "page-cache-trace")]
pub fn arm_test_hook(dentry: &Arc<dyn vfscore::dentry::VfsDentry>, path: &str) {
    if !hooks::is_test_hook_path(path) {
        return;
    }
    let Ok(inode) = dentry.inode() else {
        return;
    };
    let Some(shim) = fat_inode(&inode) else {
        return;
    };
    let Some((file, _)) = identity(&shim, inode.as_ref()) else {
        return;
    };
    let (stats, dropped, memory, watermark, reclaim_wait) = {
        let mut state = CACHE.lock();
        match state.hooks.arm(file, path) {
            hooks::HookArm::None => (None, Vec::new(), false, None, None),
            hooks::HookArm::Stats => (Some(state.pages.stats()), Vec::new(), false, None, None),
            hooks::HookArm::SmallCache => {
                let dropped = state.pages.set_capacity_for_test(1);
                (None, dropped, false, None, None)
            }
            hooks::HookArm::MemoryStats => {
                (Some(state.pages.stats()), Vec::new(), true, None, None)
            }
            hooks::HookArm::Watermark { low, high } => {
                (None, Vec::new(), false, Some((low, high, false)), None)
            }
            hooks::HookArm::WatermarkRelative {
                low_below,
                high_below,
            } => (
                None,
                Vec::new(),
                false,
                Some((low_below, high_below, true)),
                None,
            ),
            hooks::HookArm::ReclaimWait => {
                (None, Vec::new(), false, None, Some(0u8))
            }
            hooks::HookArm::ReclaimDone => {
                (None, Vec::new(), false, None, Some(1u8))
            }
            hooks::HookArm::MappedRevokeWait => {
                (None, Vec::new(), false, None, Some(2u8))
            }
        }
    };
    drop(dropped);
    if let Some(wait_kind) = reclaim_wait {
        match wait_kind {
            0 => {
                let _ = hooks::wait_reclaim_paused();
            }
            1 => {
                let _ = hooks::wait_reclaim_done();
            }
            _ => {
                let _ = hooks::wait_mapped_revoke_paused();
            }
        }
    }
    if let Some(stats) = stats {
        hooks::print_stats(stats);
    }
    if memory {
        hooks::print_memory_stats(basic::frame_allocator_stats());
    }
    if let Some((first, second, relative)) = watermark {
        if relative {
            let stats = basic::frame_allocator_stats();
            let (low, high) = if second < first && stats.free > first {
                (stats.free - first, stats.free - second)
            } else {
                (0, 0)
            };
            let ok = low != 0 && basic::set_frame_watermarks(low, high);
            hooks::print_watermark_result(ok, low, high);
            if ok {
                hooks::print_memory_stats(basic::frame_allocator_stats());
            }
        } else {
            let ok = basic::set_frame_watermarks(first, second);
            hooks::print_watermark_result(ok, first, second);
            if ok {
                hooks::print_memory_stats(basic::frame_allocator_stats());
            }
        }
    }
}

pub struct Mutation;

impl Drop for Mutation {
    fn drop(&mut self) {
        CACHE.lock().mutations -= 1;
    }
}

fn task_domain() -> Option<Arc<dyn TaskDomain>> {
    match basic::get_domain("task") {
        Some(DomainType::TaskDomain(task)) => Some(task),
        _ => None,
    }
}

const REVOKE_BATCH_SIZE: usize = 32;

enum RevokeTicketsFailure {
    Resource(LinuxErrno),
    Uncertain(LinuxErrno),
}

enum RevokeBatchFailure {
    Resource(LinuxErrno),
    Uncertain(LinuxErrno),
}

fn revoke_generations(generations: &[u64]) -> Result<(), RevokeTicketsFailure> {
    if generations.is_empty() {
        return Ok(());
    }
    let task = task_domain().ok_or(RevokeTicketsFailure::Uncertain(LinuxErrno::EIO))?;
    let mut staged = false;
    let mut generation_index = 0usize;
    let mut after = None;
    let mut tickets = Vec::with_capacity(REVOKE_BATCH_SIZE);
    loop {
        let more = {
            let state = CACHE.lock();
            state.pages.next_ticket_batch(
                generations,
                &mut generation_index,
                &mut after,
                &mut tickets,
                REVOKE_BATCH_SIZE,
            )
        };
        if tickets.is_empty() {
            if !more {
                break;
            }
            continue;
        }
        let Some(batch) = DVec::try_from_slice(&tickets) else {
            return Err(if staged {
                RevokeTicketsFailure::Uncertain(LinuxErrno::ENOMEM)
            } else {
                RevokeTicketsFailure::Resource(LinuxErrno::ENOMEM)
            });
        };
        let acks: DVec<RevokeAck> = match task.task_revoke_mappings(batch) {
            Ok(acks) => acks,
            Err(error) if error == LinuxErrno::ENOMEM && !staged => {
                return Err(RevokeTicketsFailure::Resource(error))
            }
            Err(error) => return Err(RevokeTicketsFailure::Uncertain(error)),
        };
        staged = true;
        for ack in acks.iter() {
            if ack.status == REVOKE_PENDING_FENCE {
                return Err(RevokeTicketsFailure::Uncertain(LinuxErrno::EIO));
            }
        }
        if !more {
            break;
        }
    }
    Ok(())
}

fn revoke_ticket_batch(tickets: &[MapTicket]) -> Result<DVec<RevokeAck>, RevokeBatchFailure> {
    let task = task_domain().ok_or(RevokeBatchFailure::Uncertain(LinuxErrno::EIO))?;
    let Some(batch) = DVec::try_from_slice(tickets) else {
        return Err(RevokeBatchFailure::Resource(LinuxErrno::ENOMEM));
    };
    match task.task_revoke_mappings(batch) {
        Ok(acks) => Ok(acks),
        Err(error) if error == LinuxErrno::ENOMEM => {
            Err(RevokeBatchFailure::Resource(error))
        }
        Err(error) => Err(RevokeBatchFailure::Uncertain(error)),
    }
}

pub fn namespace_mutation() -> AlienResult<Mutation> {
    let (previous_admission, generations) = {
        let mut state = CACHE.lock();
        let previous_admission = state.admission;
        state.admission = AdmissionPolicy::SuspendedAfterNamespaceChange;
        state.begin_mutation_locked();
        (previous_admission, state.pages.all_generations())
    };
    if let Err(failure) = revoke_generations(&generations) {
        let (error, quarantine) = match failure {
            RevokeTicketsFailure::Resource(error) => (error, false),
            RevokeTicketsFailure::Uncertain(error) => (error, true),
        };
        if quarantine {
            for generation in &generations {
                CACHE.lock().pages.quarantine_generation(*generation);
            }
        }
        let mut state = CACHE.lock();
        state.mutations -= 1;
        if !quarantine {
            state.admission = previous_admission;
        }
        return Err(error);
    }
    let dropped = {
        let mut state = CACHE.lock();
        let dropped = state.pages.invalidate_all();
        let mut pages = dropped;
        for generation in &generations {
            if let Some(page) = state.pages.finish_revoke_generation(*generation) {
                pages.push(page);
            }
        }
        pages
    };
    drop(dropped);
    Ok(Mutation)
}

pub fn mutate(inode: &Arc<dyn VfsInode>, offset: u64, end: u64) -> AlienResult<Option<Mutation>> {
    let Some(shim) = fat_inode(inode) else {
        return Ok(None);
    };
    let file = identity(&shim, inode.as_ref());
    let generations = {
        let mut state = CACHE.lock();
        state.begin_mutation_locked();
        match file {
            Some((file, size)) => {
                let first = offset.min(size) / PAGE_SIZE as u64;
                let last = end / PAGE_SIZE as u64;
                state
                    .pages
                    .generations_in_range(PageKey::new(file, first), PageKey::new(file, last))
            }
            None => state.pages.all_generations(),
        }
    };
    if let Err(failure) = revoke_generations(&generations) {
        let (error, quarantine) = match failure {
            RevokeTicketsFailure::Resource(error) => (error, false),
            RevokeTicketsFailure::Uncertain(error) => (error, true),
        };
        if quarantine {
            for generation in &generations {
                CACHE.lock().pages.quarantine_generation(*generation);
            }
        }
        CACHE.lock().mutations -= 1;
        return Err(error);
    }
    {
        let mut state = CACHE.lock();
        let dropped = match file {
            Some((file, size)) => state.invalidate_range(file, size, offset, end),
            None => state.pages.invalidate_all(),
        };
        // Keep dropped pages alive only until lock release; finish revoked entries.
        let mut pages = dropped;
        for generation in &generations {
            if let Some(page) = state.pages.finish_revoke_generation(*generation) {
                pages.push(page);
            }
        }
        drop(state);
        drop(pages);
    }
    Ok(Some(Mutation))
}

pub fn map_release(ticket: MapTicket) -> AlienResult<()> {
    let instance = shared_heap::domain_id();
    let page = {
        let mut state = CACHE.lock();
        state.pages.release_mapping(ticket, instance)
    };
    drop(page);
    basic::notify_reclaim_eligible();
    Ok(())
}

pub fn prepare_replace() -> AlienResult<()> {
    let dropped = {
        let mut state = CACHE.lock();
        if state.replace_prepared {
            return Err(LinuxErrno::EBUSY);
        }
        if !state.pages.can_replace()
            || state.mutations != 0
            || !state.map_waiters.is_empty()
            || state.reclaiming
            || state.admission == AdmissionPolicy::Replacing
        {
            return Err(LinuxErrno::EBUSY);
        }
        state.saved_admission = Some(state.admission);
        state.admission = AdmissionPolicy::Replacing;
        state.replace_prepared = true;
        state.pages.invalidate_all()
    };
    drop(dropped);
    Ok(())
}

pub fn cancel_replace() -> AlienResult<()> {
    let mut state = CACHE.lock();
    if !state.replace_prepared {
        return Ok(());
    }
    state.admission = state.saved_admission.take().unwrap_or(AdmissionPolicy::Enabled);
    state.replace_prepared = false;
    Ok(())
}

const MAX_RECLAIM_BATCH: usize = 32;

struct ReclaimingGuard;

impl Drop for ReclaimingGuard {
    fn drop(&mut self) {
        CACHE.lock().reclaiming = false;
    }
}

pub fn reclaim_batch(max_frames: usize) -> AlienResult<interface::ReclaimBatchResult> {
    use bookkeeping::AbortRevokeResult;
    use interface::{
        ReclaimBatchResult, RECLAIM_FENCE_ERROR, RECLAIM_NO_VICTIMS, RECLAIM_PROGRESS,
        RECLAIM_REPLACEMENT_BUSY, RECLAIM_TEMPORARILY_PINNED,
    };
    let limit = max_frames.min(MAX_RECLAIM_BATCH);
    let mutation_epoch = {
        let mut state = CACHE.lock();
        if state.admission == AdmissionPolicy::Replacing {
            return Ok(ReclaimBatchResult {
                freed: 0,
                reason: RECLAIM_REPLACEMENT_BUSY,
            });
        }
        if state.reclaiming {
            return Ok(ReclaimBatchResult {
                freed: 0,
                reason: RECLAIM_TEMPORARILY_PINNED,
            });
        }
        state.reclaiming = true;
        state.mutation_epoch
    };
    let _reclaiming = ReclaimingGuard;
    hooks::pause_reclaim()?;
    let active_dropped = {
        let mut state = CACHE.lock();
        state.pages.take_active_victims(limit)
    };
    if !active_dropped.is_empty() {
        let freed = active_dropped.len();
        drop(active_dropped);
        basic::notify_reclaim_eligible();
        return Ok(ReclaimBatchResult {
            freed,
            reason: RECLAIM_PROGRESS,
        });
    }

    let generation = {
        let mut state = CACHE.lock();
        match state.pages.begin_revoke_mapped_victim() {
            Some(generation) => generation,
            None => {
                let reason = if state.pages.has_temporary_blockers() {
                    RECLAIM_TEMPORARILY_PINNED
                } else {
                    RECLAIM_NO_VICTIMS
                };
                return Ok(ReclaimBatchResult { freed: 0, reason });
            }
        }
    };
    hooks::pause_mapped_revoke()?;

    let mut tickets = Vec::with_capacity(REVOKE_BATCH_SIZE);
    loop {
        let has_tickets = {
            let mut state = CACHE.lock();
            state
                .pages
                .take_revoke_ticket_batch(generation, &mut tickets, REVOKE_BATCH_SIZE)
        };
        if !has_tickets {
            let page = {
                let mut state = CACHE.lock();
                let page = state.pages.finish_revoke_generation(generation);
                if page.is_some() {
                    state.pages.note_mapped_pressure_release(1);
                }
                page
            };
            if let Some(page) = page {
                drop(page);
                basic::notify_reclaim_eligible();
                return Ok(ReclaimBatchResult {
                    freed: 1,
                    reason: RECLAIM_PROGRESS,
                });
            }
            return Ok(ReclaimBatchResult {
                freed: 0,
                reason: RECLAIM_TEMPORARILY_PINNED,
            });
        }
        let revoked = if hooks::take_revoke_failure() {
            Err(RevokeBatchFailure::Uncertain(LinuxErrno::EIO))
        } else {
            revoke_ticket_batch(&tickets)
        };
        match revoked {
            Ok(acks) => {
                let pending = acks
                    .iter()
                    .any(|ack| ack.status == REVOKE_PENDING_FENCE);
                let page = {
                    let mut state = CACHE.lock();
                    state
                        .pages
                        .acknowledge_revoke_tickets(generation, acks.as_slice());
                    if pending {
                        state.pages.quarantine_generation(generation);
                        None
                    } else if state.pages.revoke_tickets_empty(generation) {
                        let page = state.pages.finish_revoke_generation(generation);
                        if page.is_some() {
                            state.pages.note_mapped_pressure_release(1);
                        }
                        page
                    } else {
                        None
                    }
                };
                if pending {
                    return Ok(ReclaimBatchResult {
                        freed: 0,
                        reason: RECLAIM_FENCE_ERROR,
                    });
                }
                if let Some(page) = page {
                    drop(page);
                    basic::notify_reclaim_eligible();
                    return Ok(ReclaimBatchResult {
                        freed: 1,
                        reason: RECLAIM_PROGRESS,
                    });
                }
            }
            Err(RevokeBatchFailure::Resource(_)) => {
                let outcome = {
                    let mut state = CACHE.lock();
                    if state.mutation_epoch != mutation_epoch {
                        state.pages.quarantine_generation(generation);
                        AbortRevokeResult::Quarantined
                    } else {
                        state.pages.abort_revoke_generation(generation)
                    }
                };
                match outcome {
                    AbortRevokeResult::Restored => {
                        if basic::pressure_latched() {
                            basic::notify_reclaim_eligible();
                        }
                        return Ok(ReclaimBatchResult {
                            freed: 0,
                            reason: RECLAIM_TEMPORARILY_PINNED,
                        });
                    }
                    AbortRevokeResult::Released(Some(page)) => {
                        CACHE.lock().pages.note_mapped_pressure_release(1);
                        drop(page);
                        basic::notify_reclaim_eligible();
                        return Ok(ReclaimBatchResult {
                            freed: 1,
                            reason: RECLAIM_PROGRESS,
                        });
                    }
                    AbortRevokeResult::Released(None) | AbortRevokeResult::TemporarilyPinned => {
                        return Ok(ReclaimBatchResult {
                            freed: 0,
                            reason: RECLAIM_TEMPORARILY_PINNED,
                        });
                    }
                    AbortRevokeResult::Quarantined => {
                        return Ok(ReclaimBatchResult {
                            freed: 0,
                            reason: RECLAIM_FENCE_ERROR,
                        });
                    }
                }
            }
            Err(RevokeBatchFailure::Uncertain(_)) => {
                CACHE.lock().pages.quarantine_generation(generation);
                return Ok(ReclaimBatchResult {
                    freed: 0,
                    reason: RECLAIM_FENCE_ERROR,
                });
            }
        }
    }
}

struct MapWaiterGuard {
    id: Option<u64>,
}

impl MapWaiterGuard {
    fn new() -> Self {
        Self { id: None }
    }

    fn enqueue(&mut self, state: &mut ReadCache) {
        if self.id.is_none() {
            let id = state.next_map_waiter;
            state.next_map_waiter = state.next_map_waiter.wrapping_add(1);
            state.map_waiters.push_back(id);
            self.id = Some(id);
        }
    }
}

impl Drop for MapWaiterGuard {
    fn drop(&mut self) {
        if let Some(id) = self.id {
            CACHE.lock().map_waiters.retain(|waiter| *waiter != id);
        }
    }
}

pub fn map_acquire(
    inode: &Arc<dyn VfsInode>,
    offset: u64,
    req: MapRequest,
) -> AlienResult<MapAcquireOutcome> {
    if offset % PAGE_SIZE as u64 != 0 {
        return Err(LinuxErrno::EINVAL);
    }
    let instance = shared_heap::domain_id();
    let mut trace = TraceState::new();
    let mut waiter = MapWaiterGuard::new();
    let mut no_frame_retries = 0usize;
    loop {
        let Some(shim) = fat_inode(inode) else {
            return Ok(MapAcquireOutcome::Fallback);
        };
        if inode.inode_type() != VfsNodeType::File {
            return Ok(MapAcquireOutcome::Fallback);
        }
        let Some((file, size)) = identity(&shim, inode.as_ref()) else {
            return Ok(MapAcquireOutcome::Fallback);
        };
        if offset >= size {
            return Err(LinuxErrno::EFAULT);
        }
        let key = PageKey::new(file, offset / PAGE_SIZE as u64);
        enum Step {
            Wait,
            Fallback,
            Busy,
            Load(Admission, hooks::FillPlan),
            Mapped(MappedFrame),
            Error(LinuxErrno),
        }
        let step = {
            let mut state = CACHE.lock();
            match state.admission {
                AdmissionPolicy::Replacing => Step::Busy,
                AdmissionPolicy::SuspendedAfterNamespaceChange => Step::Fallback,
                AdmissionPolicy::Enabled => {
                    if state.mutations != 0 || state.uncertain_identity(&key) {
                        if state.mutations != 0 {
                            waiter.enqueue(&mut state);
                            Step::Wait
                        } else {
                            Step::Fallback
                        }
                    } else if let Some(mapped) = state.pages.lookup_for_map(key, req, instance) {
                        Step::Mapped(mapped)
                    } else if state.pages.has_loading_key(key) {
                        Step::Wait
                    } else if state.pages.is_key_quarantined(key) {
                        Step::Fallback
                    } else if state.pages.has_ready_key(key) {
                        Step::Wait
                    } else if !state.map_waiters.is_empty()
                        && state.map_waiters.front() != waiter.id.as_ref()
                    {
                        waiter.enqueue(&mut state);
                        Step::Wait
                    } else {
                        state.pages.record_miss();
                        match state.pages.admit_mapped(key) {
                            Admit::Reserved(admission) => {
                                let plan = state.begin_fill(&key);
                                Step::Load(admission, plan)
                            }
                            Admit::GenerationExhausted => Step::Error(LinuxErrno::ENOMEM),
                            Admit::Full => {
                                waiter.enqueue(&mut state);
                                Step::Wait
                            }
                        }
                    }
                }
            }
        };
        match step {
            Step::Mapped(mapped) => {
                trace.on_hit(key);
                return Ok(MapAcquireOutcome::Frame(mapped));
            }
            Step::Fallback => return Ok(MapAcquireOutcome::Fallback),
            Step::Busy => return Err(LinuxErrno::EBUSY),
            Step::Wait => {
                basic::yield_now()?;
            }
            Step::Error(error) => return Err(error),
            Step::Load(admission, plan) => {
                let outcome = load_page(
                    inode,
                    key,
                    offset,
                    admission,
                    plan,
                    shim.fs_domain().domain_id(),
                    Some((req, instance)),
                );
                match outcome {
                    LoadOutcome::Mapped(mapped) => {
                        trace.on_fill(key);
                        return Ok(MapAcquireOutcome::Frame(mapped));
                    }
                    LoadOutcome::Published(token) => drop(token),
                    LoadOutcome::Rejected | LoadOutcome::Retry => {
                        basic::yield_now()?;
                    }
                    LoadOutcome::NoFrame => {
                        let stats = basic::frame_allocator_stats();
                        if !stats.pressure_latched && stats.free <= stats.low {
                            return Err(LinuxErrno::ENOMEM);
                        }
                        no_frame_retries = no_frame_retries.saturating_add(1);
                        if no_frame_retries >= 4096 {
                            return Err(LinuxErrno::ENOMEM);
                        }
                        {
                            let mut state = CACHE.lock();
                            if state.admission == AdmissionPolicy::Replacing {
                                return Err(LinuxErrno::EBUSY);
                            }
                            waiter.enqueue(&mut state);
                        }
                        basic::yield_now()?;
                    }
                    LoadOutcome::Error(error) => return Err(error),
                }
            }
        }
    }
}

fn read_backend(
    inode: &Arc<dyn VfsInode>,
    offset: u64,
    output: DVec<u8>,
) -> AlienResult<(DVec<u8>, usize)> {
    Ok(inode.read_at(offset, output)?)
}

fn read_backend_rest(
    inode: &Arc<dyn VfsInode>,
    offset: u64,
    mut output: DVec<u8>,
    copied: usize,
) -> AlienResult<(DVec<u8>, usize)> {
    let remaining = output.len() - copied;
    let (buf, valid) = inode.read_at(offset, DVec::new_uninit(remaining))?;
    if valid > buf.len() || valid > remaining {
        return Err(LinuxErrno::EIO);
    }
    output.as_mut_slice()[copied..copied + valid].copy_from_slice(&buf.as_slice()[..valid]);
    Ok((output, copied + valid))
}

fn fail_load(key: PageKey, generation: u64) {
    let failure = {
        let mut state = CACHE.lock();
        state.pages.complete_failure(key, generation)
    };
    wake_tasks(&failure.wake);
    drop(failure.tickets);
    if basic::pressure_latched() {
        basic::notify_reclaim_eligible();
    }
}

enum LoadOutcome {
    Published(PageToken),
    Mapped(MappedFrame),
    Rejected,
    Retry,
    NoFrame,
    Error(LinuxErrno),
}

fn load_page(
    inode: &Arc<dyn VfsInode>,
    key: PageKey,
    page_offset: u64,
    mut admission: Admission,
    plan: hooks::FillPlan,
    fs_domain_id: u64,
    map_req: Option<(MapRequest, u64)>,
) -> LoadOutcome {
    if let Some(discard) = admission.discard.take() {
        drop(discard);
    }
    let generation = admission.generation;
    let (frame, attach_frame) = match admission.frame.take() {
        Some(frame) => (frame, false),
        None => {
            if hooks::should_fail_frame_alloc(plan) {
                fail_load(key, generation);
                return LoadOutcome::Error(LinuxErrno::ENOMEM);
            }
            match FrameTracker::try_new_cache(1) {
                FrameAllocation::Frame(frame) => (frame, true),
                FrameAllocation::ReserveDenied | FrameAllocation::Exhausted => {
                    fail_load(key, generation);
                    return LoadOutcome::NoFrame;
                }
            }
        }
    };
    if attach_frame {
        let attached = {
            let mut state = CACHE.lock();
            state.pages.attach_loading_frame(generation)
        };
        if !attached {
            drop(frame);
            return LoadOutcome::Retry;
        }
    }

    let injected = match hooks::resolve_fill(&key, generation, plan) {
        Ok(injected) => injected,
        Err(error) => {
            drop(frame);
            fail_load(key, generation);
            return LoadOutcome::Error(error);
        }
    };
    if let Some(error) = injected {
        drop(frame);
        fail_load(key, generation);
        return LoadOutcome::Error(error);
    }

    let (buf, valid) = match inode.read_at(page_offset, DVec::new_uninit(PAGE_SIZE)) {
        Ok(result) => result,
        Err(error) => {
            drop(frame);
            fail_load(key, generation);
            return LoadOutcome::Error(error.into());
        }
    };
    if valid > buf.len() || valid > PAGE_SIZE {
        drop(frame);
        fail_load(key, generation);
        return LoadOutcome::Error(LinuxErrno::EIO);
    }
    let expected = match inode.get_attr() {
        Ok(attr) if attr.st_size > page_offset => {
            core::cmp::min((attr.st_size - page_offset) as usize, PAGE_SIZE)
        }
        Ok(_) => 0,
        Err(error) => {
            drop(frame);
            fail_load(key, generation);
            return LoadOutcome::Error(error.into());
        }
    };
    if valid < expected {
        drop(frame);
        fail_load(key, generation);
        return LoadOutcome::Error(LinuxErrno::EIO);
    }
    let frame_bytes = frame.as_mut_slice_with::<u8>(0);
    frame_bytes[..valid].copy_from_slice(&buf.as_slice()[..valid]);
    frame_bytes[valid..].fill(0);

    if let Err(error) = hooks::wait_pause_mutation(&key, plan.epoch) {
        drop(frame);
        fail_load(key, generation);
        return LoadOutcome::Error(error);
    }

    let publish_allowed = fs_domain_id == key.file.domain;
    let completion = {
        let mut state = CACHE.lock();
        state
            .pages
            .complete_success(key, generation, frame, valid, publish_allowed)
    };
    wake_tasks(&completion.wake);
    hooks::note_wake_sent(&key);
    if basic::pressure_latched() {
        basic::notify_reclaim_eligible();
    }
    let outcome = match completion.result {
        CompleteSuccess::Published(token) => {
            if let Some((req, instance)) = map_req {
                let mapped = {
                    let mut state = CACHE.lock();
                    state.pages.add_ticket_for_page(key, &token.page, req, instance)
                };
                match mapped {
                    Some(mapped) => {
                        drop(token);
                        LoadOutcome::Mapped(mapped)
                    }
                    None => {
                        drop(token);
                        LoadOutcome::Retry
                    }
                }
            } else {
                LoadOutcome::Published(token)
            }
        }
        CompleteSuccess::Invalidated(frame) => {
            drop(frame);
            LoadOutcome::Rejected
        }
        CompleteSuccess::Stale(frame) => {
            drop(frame);
            LoadOutcome::Retry
        }
    };
    drop(completion.tickets);
    outcome
}

fn copy_token(token: PageToken, within: usize, output: &mut [u8]) -> (usize, bool) {
    let result = token.copy_to(within, output);
    drop(token);
    result
}

pub fn read(
    inode: &Arc<dyn VfsInode>,
    offset: u64,
    mut output: DVec<u8>,
) -> AlienResult<(DVec<u8>, usize)> {
    let Some(shim) = fat_inode(inode) else {
        return read_backend(inode, offset, output);
    };
    if inode.inode_type() != VfsNodeType::File {
        return read_backend(inode, offset, output);
    }
    let Some((file, _)) = identity(&shim, inode.as_ref()) else {
        return read_backend(inode, offset, output);
    };
    let mut key = PageKey::new(file, 0);
    if CACHE.lock().uncertain_identity(&key) {
        return read_backend(inode, offset, output);
    }

    offset
        .checked_add(output.len() as u64)
        .ok_or(LinuxErrno::EINVAL)?;
    let mut copied = 0;
    let mut trace = TraceState::new();

    enum Step {
        Token(PageToken),
        Waiter(Arc<WaitTicket>),
        Load(Admission, hooks::FillPlan),
        BypassAll,
        BypassRest,
        Retry,
        Error(LinuxErrno),
    }

    while copied < output.len() {
        let position = offset + copied as u64;
        key.index = position / PAGE_SIZE as u64;
        let within = (position % PAGE_SIZE as u64) as usize;

        let step = {
            let mut state = CACHE.lock();
            if state.admission != AdmissionPolicy::Enabled || state.mutations != 0 {
                Step::BypassAll
            } else {
                match state.pages.lookup(key) {
                    Lookup::Ready(token) => {
                        drop(state);
                        trace.on_hit(key);
                        Step::Token(token)
                    }
                    Lookup::Loading(generation) => {
                        state.note_loading(&key);
                        state.pages.record_miss();
                        match basic::current_tid() {
                            Ok(Some(tid)) => {
                                let ticket = WaitTicket::new(tid);
                                if state.pages.add_waiter(generation, ticket.clone()) {
                                    Step::Waiter(ticket)
                                } else {
                                    Step::Retry
                                }
                            }
                            Ok(None) => Step::Error(LinuxErrno::EINVAL),
                            Err(error) => Step::Error(error),
                        }
                    }
                    Lookup::Absent => {
                        state.pages.record_miss();
                        match state.pages.admit_active(key) {
                            Admit::Reserved(admission) => {
                                let plan = state.begin_fill(&key);
                                Step::Load(admission, plan)
                            }
                            Admit::Full => Step::BypassRest,
                            Admit::GenerationExhausted => Step::Error(LinuxErrno::ENOMEM),
                        }
                    }
                }
            }
        };

        match step {
            Step::Token(token) => {
                hooks::pause_hit(&key)?;
                let (count, eof) = copy_token(token, within, &mut output.as_mut_slice()[copied..]);
                copied += count;
                if eof {
                    break;
                }
            }
            Step::Waiter(ticket) => {
                let delayed = hooks::delay_before_wait(&key, &ticket)?;
                if delayed {
                    basic::wait_now()?;
                }
                let outcome = loop {
                    if let Some(outcome) = ticket.take() {
                        break outcome;
                    }
                    basic::wait_now()?;
                };
                match outcome {
                    WaitOutcome::Ready(token) => {
                        CACHE.lock().pages.record_hit();
                        trace.on_hit(key);
                        hooks::pause_hit(&key)?;
                        let (count, eof) =
                            copy_token(token, within, &mut output.as_mut_slice()[copied..]);
                        copied += count;
                        if eof {
                            break;
                        }
                    }
                    WaitOutcome::Retry => {}
                }
            }
            Step::Load(admission, plan) => {
                let page_offset = position - within as u64;
                let outcome = load_page(
                    inode,
                    key,
                    page_offset,
                    admission,
                    plan,
                    shim.fs_domain().domain_id(),
                    None,
                );
                match outcome {
                    LoadOutcome::Published(token) => {
                        trace.on_fill(key);
                        let (count, eof) =
                            copy_token(token, within, &mut output.as_mut_slice()[copied..]);
                        copied += count;
                        if eof {
                            break;
                        }
                    }
                    LoadOutcome::Mapped(_) => {}
                    LoadOutcome::Rejected => {
                        trace.on_reject(key);
                    }
                    LoadOutcome::Retry => {}
                    LoadOutcome::NoFrame => {
                        if copied == 0 {
                            return read_backend(inode, offset, output);
                        }
                        return read_backend_rest(
                            inode,
                            offset + copied as u64,
                            output,
                            copied,
                        );
                    }
                    LoadOutcome::Error(error) => {
                        if copied == 0 {
                            return Err(error);
                        }
                        break;
                    }
                }
            }
            Step::BypassAll => {
                if copied == 0 {
                    return read_backend(inode, offset, output);
                }
                break;
            }
            Step::BypassRest => {
                if copied == 0 {
                    return read_backend(inode, offset, output);
                }
                return read_backend_rest(inode, offset + copied as u64, output, copied);
            }
            Step::Retry => {}
            Step::Error(error) => {
                if copied == 0 {
                    return Err(error);
                }
                break;
            }
        }
    }
    Ok((output, copied))
}

#[allow(dead_code)]
pub fn stats_snapshot() -> CacheStats {
    CACHE.lock().pages.stats()
}
