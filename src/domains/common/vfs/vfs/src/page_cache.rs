//! VFS-facing page cache policy. The bookkeeping module owns physical frames,
//! generation references, loading slots, retired pages, and indixes; this
//! module validates file identity, performs backend I/O without holding the
//! cache lock, publishes fills, and serves reads.

mod bookkeeping;
mod hooks;

use alloc::{sync::Arc, vec::Vec};

use basic::{
    config::FRAME_SIZE, constants::LinuxErrno, sync::Mutex, vm::frame::FrameTracker, AlienResult,
};
use bookkeeping::{
    Admission, Admit, CacheStats, CompleteSuccess, FileIdentity, Lookup, PageCache, PageKey,
    PageToken, WaitOutcome, WaitTicket,
};
use hooks::TraceState;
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
}

struct ReadCache {
    pages: PageCache,
    mutations: usize,
    admission: AdmissionPolicy,
    hooks: hooks::Hooks,
}

impl ReadCache {
    fn begin_mutation(&mut self) {
        self.mutations += 1;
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
        self.hooks.bump_epoch();
        self.pages.invalidate_all()
    }
}

static CACHE: Lazy<Mutex<ReadCache>> = Lazy::new(|| {
    Mutex::new(ReadCache {
        pages: PageCache::new(CAPACITY),
        mutations: 0,
        admission: AdmissionPolicy::Enabled,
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
    let (stats, dropped) = {
        let mut state = CACHE.lock();
        match state.hooks.arm(file, path) {
            hooks::HookArm::None => (None, Vec::new()),
            hooks::HookArm::Stats => (Some(state.pages.stats()), Vec::new()),
            hooks::HookArm::SmallCache => {
                let dropped = state.pages.set_capacity_for_test(1);
                (None, dropped)
            }
        }
    };
    drop(dropped);
    if let Some(stats) = stats {
        hooks::print_stats(stats);
    }
}

pub struct Mutation;

impl Drop for Mutation {
    fn drop(&mut self) {
        CACHE.lock().mutations -= 1;
    }
}

pub fn namespace_mutation() -> Mutation {
    let dropped = CACHE.lock().begin_namespace_mutation();
    drop(dropped);
    Mutation
}

pub fn mutate(inode: &Arc<dyn VfsInode>, offset: u64, end: u64) -> Option<Mutation> {
    let shim = fat_inode(inode)?;
    let file = identity(&shim, inode.as_ref());
    let dropped = {
        let mut state = CACHE.lock();
        state.begin_mutation();
        match file {
            Some((file, size)) => state.invalidate_range(file, size, offset, end),
            None => state.pages.invalidate_all(),
        }
    };
    drop(dropped);
    Some(Mutation)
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
}

enum LoadOutcome {
    Published(PageToken),
    Rejected,
    Retry,
    Error(LinuxErrno),
}

fn load_page(
    inode: &Arc<dyn VfsInode>,
    key: PageKey,
    page_offset: u64,
    mut admission: Admission,
    plan: hooks::FillPlan,
    fs_domain_id: u64,
) -> LoadOutcome {
    if let Some(discard) = admission.discard.take() {
        drop(discard);
    }
    let generation = admission.generation;
    let frame = match admission.frame.take() {
        Some(frame) => frame,
        None => {
            if hooks::should_fail_frame_alloc(plan) {
                fail_load(key, generation);
                return LoadOutcome::Error(LinuxErrno::ENOMEM);
            }
            match FrameTracker::try_new(1) {
                Some(frame) => frame,
                None => {
                    fail_load(key, generation);
                    return LoadOutcome::Error(LinuxErrno::ENOMEM);
                }
            }
        }
    };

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
    let outcome = match completion.result {
        CompleteSuccess::Published(token) => LoadOutcome::Published(token),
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
                        match state.pages.admit(key) {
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
                    LoadOutcome::Rejected => {
                        trace.on_reject(key);
                    }
                    LoadOutcome::Retry => {}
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
