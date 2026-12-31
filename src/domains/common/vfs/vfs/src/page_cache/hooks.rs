//! Test instrumentation and trace events for the VFS page cache. Production
//! builds compile the hooks out; the public operations remain no-ops.

use super::{
    bookkeeping::{FileIdentity, PageKey},
    ReadCache,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(feature = "page-cache-trace")]
enum TestHookMode {
    UnstableIdentity,
    FailIo,
    FailAlloc,
    PauseFill,
    FailWaiter,
    PauseMutation,
    PauseHit,
    Stats,
    SmallCache,
    FailFrameAlloc,
    WakeBeforeWait,
    MemoryStats,
    Watermark,
    WatermarkRelative,
    ReclaimPause,
    ReclaimRelease,
    ReclaimWait,
    ReclaimDone,
    MappedRevokePause,
    MappedRevokeRelease,
    MappedRevokeWait,
    RevokeFail,
}

#[cfg(feature = "page-cache-trace")]
struct TestHook {
    mode: TestHookMode,
    page: u64,
    consumed: bool,
    waiter_seen: bool,
    woke: bool,
}

#[cfg(feature = "page-cache-trace")]
const PAUSE_YIELD_LIMIT: usize = 10_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(feature = "page-cache-trace")]
enum FillAction {
    FailIo,
    FailAlloc,
    FailFrameAlloc,
    PauseFill,
    FailWaiter,
}

#[derive(Clone, Copy)]
#[cfg(feature = "page-cache-trace")]
pub(super) struct FillPlan {
    action: Option<FillAction>,
    pub(super) epoch: u64,
}

#[derive(Clone, Copy)]
#[cfg(not(feature = "page-cache-trace"))]
pub(super) struct FillPlan {
    pub(super) epoch: u64,
}

#[cfg(feature = "page-cache-trace")]
const HOOK_PREFIX: &str = "cache-hook-";

#[cfg(feature = "page-cache-trace")]
fn parse_test_hook_path(path: &str) -> Option<(TestHookMode, u64, usize)> {
    let name = path.rsplit('/').next()?;
    let rest = name.strip_prefix(HOOK_PREFIX)?;
    let rest = rest.strip_suffix(".bin").unwrap_or(rest);
    let mut parts = rest.split('-');
    let mode = match parts.next()? {
        "identity" => TestHookMode::UnstableIdentity,
        "io" => TestHookMode::FailIo,
        "alloc" => TestHookMode::FailAlloc,
        "pause" => TestHookMode::PauseFill,
        "failure" => TestHookMode::FailWaiter,
        "mutate" => TestHookMode::PauseMutation,
        "hit" => TestHookMode::PauseHit,
        "stats" => TestHookMode::Stats,
        "cap1" => TestHookMode::SmallCache,
        "frame" => TestHookMode::FailFrameAlloc,
        "beforewait" => TestHookMode::WakeBeforeWait,
        "memstats" => TestHookMode::MemoryStats,
        "watermark" => TestHookMode::Watermark,
        "watermarkrel" => TestHookMode::WatermarkRelative,
        "reclaimpause" => TestHookMode::ReclaimPause,
        "reclaimrelease" => TestHookMode::ReclaimRelease,
        "reclaimwait" => TestHookMode::ReclaimWait,
        "reclaimdone" => TestHookMode::ReclaimDone,
        "mappedpause" => TestHookMode::MappedRevokePause,
        "mappedrelease" => TestHookMode::MappedRevokeRelease,
        "mappedwait" => TestHookMode::MappedRevokeWait,
        "revokefail" => TestHookMode::RevokeFail,
        _ => return None,
    };
    let page = parts.next()?.strip_prefix('p')?.parse().ok()?;
    let extra = parts.next().and_then(|value| value.parse().ok()).unwrap_or(0);
    Some((mode, page, extra))
}

#[cfg(feature = "page-cache-trace")]
pub(super) fn is_test_hook_path(path: &str) -> bool {
    parse_test_hook_path(path).is_some()
}

#[cfg(feature = "page-cache-trace")]
use alloc::collections::BTreeMap;

#[cfg(feature = "page-cache-trace")]
use basic::{constants::LinuxErrno, AlienResult};

#[cfg(feature = "page-cache-trace")]
pub(super) enum HookArm {
    None,
    Stats,
    SmallCache,
    MemoryStats,
    Watermark { low: usize, high: usize },
    WatermarkRelative { low_below: usize, high_below: usize },
    ReclaimWait,
    ReclaimDone,
    MappedRevokeWait,
}

pub(super) struct Hooks {
    #[cfg(feature = "page-cache-trace")]
    hooks: BTreeMap<FileIdentity, TestHook>,
    #[cfg(feature = "page-cache-trace")]
    epoch: u64,
    #[cfg(feature = "page-cache-trace")]
    reclaim_pause: bool,
    #[cfg(feature = "page-cache-trace")]
    reclaim_paused: bool,
    #[cfg(feature = "page-cache-trace")]
    reclaim_release: bool,
    #[cfg(feature = "page-cache-trace")]
    fail_revoke: bool,
    #[cfg(feature = "page-cache-trace")]
    mapped_revoke_pause: bool,
    #[cfg(feature = "page-cache-trace")]
    mapped_revoke_paused: bool,
    #[cfg(feature = "page-cache-trace")]
    mapped_revoke_release: bool,
}

impl Hooks {
    pub(super) fn new() -> Self {
        Self {
            #[cfg(feature = "page-cache-trace")]
            hooks: BTreeMap::new(),
            #[cfg(feature = "page-cache-trace")]
            epoch: 0,
            #[cfg(feature = "page-cache-trace")]
            reclaim_pause: false,
            #[cfg(feature = "page-cache-trace")]
            reclaim_paused: false,
            #[cfg(feature = "page-cache-trace")]
            reclaim_release: false,
            #[cfg(feature = "page-cache-trace")]
            fail_revoke: false,
            #[cfg(feature = "page-cache-trace")]
            mapped_revoke_pause: false,
            #[cfg(feature = "page-cache-trace")]
            mapped_revoke_paused: false,
            #[cfg(feature = "page-cache-trace")]
            mapped_revoke_release: false,
        }
    }

    pub(super) fn bump_epoch(&mut self) {
        #[cfg(feature = "page-cache-trace")]
        {
            self.epoch = self.epoch.wrapping_add(1);
        }
    }

    #[cfg(feature = "page-cache-trace")]
    pub(super) fn arm(&mut self, file: FileIdentity, path: &str) -> HookArm {
        let Some((mode, page, extra)) = parse_test_hook_path(path) else {
            return HookArm::None;
        };
        match mode {
            TestHookMode::Stats => return HookArm::Stats,
            TestHookMode::SmallCache => return HookArm::SmallCache,
            TestHookMode::MemoryStats => return HookArm::MemoryStats,
            TestHookMode::Watermark => {
                return HookArm::Watermark {
                    low: page as usize,
                    high: extra,
                }
            }
            TestHookMode::WatermarkRelative => {
                return HookArm::WatermarkRelative {
                    low_below: page as usize,
                    high_below: extra,
                }
            }
            TestHookMode::ReclaimPause => {
                self.reclaim_pause = true;
                self.reclaim_paused = false;
                self.reclaim_release = false;
                return HookArm::None;
            }
            TestHookMode::ReclaimRelease => {
                self.reclaim_release = true;
                return HookArm::None;
            }
            TestHookMode::ReclaimWait => return HookArm::ReclaimWait,
            TestHookMode::ReclaimDone => return HookArm::ReclaimDone,
            TestHookMode::MappedRevokePause => {
                self.mapped_revoke_pause = true;
                self.mapped_revoke_paused = false;
                self.mapped_revoke_release = false;
                return HookArm::None;
            }
            TestHookMode::MappedRevokeRelease => {
                self.mapped_revoke_release = true;
                return HookArm::None;
            }
            TestHookMode::MappedRevokeWait => return HookArm::MappedRevokeWait,
            TestHookMode::RevokeFail => {
                self.fail_revoke = true;
                return HookArm::None;
            }
            _ => {}
        }
        self.hooks.insert(
            file,
            TestHook {
                mode,
                page,
                consumed: false,
                waiter_seen: false,
                woke: false,
            },
        );
        HookArm::None
    }

    #[cfg(feature = "page-cache-trace")]
    fn waiter_seen(&self, key: &PageKey) -> bool {
        self.hooks
            .get(&key.file)
            .map_or(false, |hook| hook.waiter_seen)
    }

    #[cfg(feature = "page-cache-trace")]
    fn finish_paused_fill(&mut self, key: &PageKey, fail: bool) {
        if let Some(hook) = self.hooks.get_mut(&key.file) {
            hook.waiter_seen = false;
            if hook.mode == TestHookMode::PauseFill || fail {
                hook.consumed = true;
            }
        }
    }

    #[cfg(feature = "page-cache-trace")]
    fn pause_mutation_active(&self, key: &PageKey) -> bool {
        self.hooks.get(&key.file).map_or(false, |hook| {
            hook.mode == TestHookMode::PauseMutation && hook.page == key.index && !hook.consumed
        })
    }

    #[cfg(feature = "page-cache-trace")]
    fn finish_pause_mutation(&mut self, key: &PageKey) {
        if let Some(hook) = self.hooks.get_mut(&key.file) {
            hook.consumed = true;
        }
    }

    #[cfg(feature = "page-cache-trace")]
    fn pause_hit_epoch(&self, key: &PageKey) -> Option<u64> {
        self.hooks
            .get(&key.file)
            .filter(|hook| {
                hook.mode == TestHookMode::PauseHit && hook.page == key.index && !hook.consumed
            })
            .map(|_| self.epoch)
    }

    #[cfg(feature = "page-cache-trace")]
    fn finish_pause_hit(&mut self, key: &PageKey) {
        if let Some(hook) = self.hooks.get_mut(&key.file) {
            hook.consumed = true;
        }
    }

    #[cfg(feature = "page-cache-trace")]
    fn delay_waiter_active(&self, key: &PageKey) -> bool {
        self.hooks.get(&key.file).map_or(false, |hook| {
            hook.mode == TestHookMode::WakeBeforeWait && hook.page == key.index && !hook.consumed
        })
    }

    #[cfg(feature = "page-cache-trace")]
    fn finish_delay_waiter(&mut self, key: &PageKey) {
        if let Some(hook) = self.hooks.get_mut(&key.file) {
            hook.consumed = true;
        }
    }

    #[cfg(feature = "page-cache-trace")]
    fn wake_sent(&self, key: &PageKey) -> bool {
        self.hooks.get(&key.file).map_or(false, |hook| {
            hook.mode == TestHookMode::WakeBeforeWait && hook.woke
        })
    }

    #[cfg(feature = "page-cache-trace")]
    fn finish_wake(&mut self, key: &PageKey) {
        if let Some(hook) = self.hooks.get_mut(&key.file) {
            if hook.mode == TestHookMode::WakeBeforeWait {
                hook.woke = true;
            }
        }
    }
}

#[cfg(feature = "page-cache-trace")]
impl ReadCache {
    pub(super) fn uncertain_identity(&self, key: &PageKey) -> bool {
        self.hooks
            .hooks
            .get(&key.file)
            .map_or(false, |hook| hook.mode == TestHookMode::UnstableIdentity)
    }

    pub(super) fn note_loading(&mut self, key: &PageKey) {
        if let Some(hook) = self.hooks.hooks.get_mut(&key.file) {
            if hook.page == key.index
                && matches!(
                    hook.mode,
                    TestHookMode::PauseFill
                        | TestHookMode::FailWaiter
                        | TestHookMode::WakeBeforeWait
                )
            {
                hook.waiter_seen = true;
            }
        }
    }

    pub(super) fn begin_fill(&mut self, key: &PageKey) -> FillPlan {
        let epoch = self.hooks.epoch;
        let action = match self.hooks.hooks.get_mut(&key.file) {
            Some(hook) if hook.page == key.index && !hook.consumed => match hook.mode {
                TestHookMode::FailIo => {
                    hook.consumed = true;
                    Some(FillAction::FailIo)
                }
                TestHookMode::FailAlloc => {
                    hook.consumed = true;
                    Some(FillAction::FailAlloc)
                }
                TestHookMode::FailFrameAlloc => {
                    hook.consumed = true;
                    Some(FillAction::FailFrameAlloc)
                }
                TestHookMode::PauseFill => Some(FillAction::PauseFill),
                TestHookMode::FailWaiter => Some(FillAction::FailWaiter),
                TestHookMode::WakeBeforeWait => Some(FillAction::PauseFill),
                _ => None,
            },
            _ => None,
        };
        FillPlan { action, epoch }
    }
}

#[cfg(feature = "page-cache-trace")]
pub(super) fn resolve_fill(
    key: &PageKey,
    _fill: u64,
    plan: FillPlan,
) -> AlienResult<Option<LinuxErrno>> {
    let action = match plan.action {
        Some(FillAction::PauseFill) | Some(FillAction::FailWaiter) => {
            loop {
                if super::CACHE.lock().hooks.waiter_seen(key) {
                    break;
                }
                if let Err(error) = basic::yield_now() {
                    super::CACHE.lock().hooks.finish_paused_fill(key, true);
                    return Err(error);
                }
            }
            let mut state = super::CACHE.lock();
            let fail = matches!(plan.action, Some(FillAction::FailWaiter));
            state.hooks.finish_paused_fill(key, fail);
            match plan.action {
                Some(FillAction::FailWaiter) => Some(FillAction::FailIo),
                other => other,
            }
        }
        other => other,
    };
    match action {
        Some(FillAction::FailIo) => Ok(Some(LinuxErrno::EIO)),
        Some(FillAction::FailAlloc) => Ok(Some(LinuxErrno::ENOMEM)),
        _ => Ok(None),
    }
}

#[cfg(feature = "page-cache-trace")]
pub(super) fn wait_pause_mutation(key: &PageKey, fill_epoch: u64) -> AlienResult<()> {
    if !super::CACHE.lock().hooks.pause_mutation_active(key) {
        return Ok(());
    }
    let mut attempts = 0usize;
    loop {
        let changed = {
            let mut state = super::CACHE.lock();
            if state.hooks.epoch != fill_epoch {
                state.hooks.finish_pause_mutation(key);
                true
            } else {
                false
            }
        };
        if changed {
            break;
        }
        if attempts >= PAUSE_YIELD_LIMIT {
            super::CACHE.lock().hooks.finish_pause_mutation(key);
            break;
        }
        basic::yield_now()?;
        attempts += 1;
    }
    Ok(())
}

#[cfg(feature = "page-cache-trace")]
pub(super) fn pause_hit(key: &PageKey) -> AlienResult<()> {
    let epoch = {
        let state = super::CACHE.lock();
        match state.hooks.pause_hit_epoch(key) {
            Some(epoch) => epoch,
            None => return Ok(()),
        }
    };
    let mut attempts = 0usize;
    loop {
        let changed = {
            let mut state = super::CACHE.lock();
            if state.hooks.epoch != epoch {
                state.hooks.finish_pause_hit(key);
                true
            } else {
                false
            }
        };
        if changed {
            break;
        }
        if attempts >= PAUSE_YIELD_LIMIT {
            super::CACHE.lock().hooks.finish_pause_hit(key);
            break;
        }
        basic::yield_now()?;
        attempts += 1;
    }
    Ok(())
}

#[cfg(not(feature = "page-cache-trace"))]
impl ReadCache {
    pub(super) fn uncertain_identity(&self, _key: &PageKey) -> bool {
        false
    }

    pub(super) fn note_loading(&mut self, _key: &PageKey) {}

    pub(super) fn begin_fill(&mut self, _key: &PageKey) -> FillPlan {
        FillPlan { epoch: 0 }
    }
}

#[cfg(not(feature = "page-cache-trace"))]
pub(super) fn resolve_fill(
    _key: &PageKey,
    _fill: u64,
    _plan: FillPlan,
) -> basic::AlienResult<Option<basic::constants::LinuxErrno>> {
    Ok(None)
}

#[cfg(not(feature = "page-cache-trace"))]
pub(super) fn wait_pause_mutation(_key: &PageKey, _fill_epoch: u64) -> basic::AlienResult<()> {
    Ok(())
}

#[cfg(not(feature = "page-cache-trace"))]
pub(super) fn pause_hit(_key: &PageKey) -> basic::AlienResult<()> {
    Ok(())
}

#[cfg(feature = "page-cache-trace")]
pub(super) fn pause_reclaim() -> basic::AlienResult<()> {
    let should_pause = {
        let mut state = super::CACHE.lock();
        if state.hooks.reclaim_pause {
            state.hooks.reclaim_pause = false;
            state.hooks.reclaim_paused = true;
            state.hooks.reclaim_release = false;
            true
        } else {
            false
        }
    };
    if !should_pause {
        return Ok(());
    }
    let mut attempts = 0usize;
    loop {
        let released = super::CACHE.lock().hooks.reclaim_release;
        if released || attempts >= PAUSE_YIELD_LIMIT {
            break;
        }
        if let Err(error) = basic::yield_now() {
            let mut state = super::CACHE.lock();
            state.hooks.reclaim_paused = false;
            state.hooks.reclaim_release = false;
            return Err(error);
        }
        attempts += 1;
    }
    let mut state = super::CACHE.lock();
    state.hooks.reclaim_paused = false;
    state.hooks.reclaim_release = false;
    Ok(())
}

#[cfg(not(feature = "page-cache-trace"))]
pub(super) fn pause_reclaim() -> basic::AlienResult<()> {
    Ok(())
}

#[cfg(feature = "page-cache-trace")]
pub(super) fn wait_reclaim_paused() -> basic::AlienResult<()> {
    let mut attempts = 0usize;
    loop {
        let paused = {
            let state = super::CACHE.lock();
            state.hooks.reclaim_paused && state.reclaiming
        };
        if paused || attempts >= PAUSE_YIELD_LIMIT {
            break;
        }
        basic::yield_now()?;
        attempts += 1;
    }
    Ok(())
}

#[cfg(not(feature = "page-cache-trace"))]
pub(super) fn wait_reclaim_paused() -> basic::AlienResult<()> {
    Ok(())
}

#[cfg(feature = "page-cache-trace")]
pub(super) fn wait_reclaim_done() -> basic::AlienResult<()> {
    let mut attempts = 0usize;
    loop {
        let done = {
            let state = super::CACHE.lock();
            !state.reclaiming
        } && !basic::pressure_latched();
        if done || attempts >= PAUSE_YIELD_LIMIT {
            break;
        }
        basic::yield_now()?;
        attempts += 1;
    }
    Ok(())
}

#[cfg(not(feature = "page-cache-trace"))]
pub(super) fn wait_reclaim_done() -> basic::AlienResult<()> {
    Ok(())
}

#[cfg(feature = "page-cache-trace")]
pub(super) fn pause_mapped_revoke() -> basic::AlienResult<()> {
    let should_pause = {
        let mut state = super::CACHE.lock();
        if state.hooks.mapped_revoke_pause {
            state.hooks.mapped_revoke_pause = false;
            state.hooks.mapped_revoke_paused = true;
            state.hooks.mapped_revoke_release = false;
            true
        } else {
            false
        }
    };
    if !should_pause {
        return Ok(());
    }
    let mut attempts = 0usize;
    loop {
        let released = super::CACHE.lock().hooks.mapped_revoke_release;
        if released || attempts >= PAUSE_YIELD_LIMIT {
            break;
        }
        if let Err(error) = basic::yield_now() {
            let mut state = super::CACHE.lock();
            state.hooks.mapped_revoke_paused = false;
            state.hooks.mapped_revoke_release = false;
            return Err(error);
        }
        attempts += 1;
    }
    let mut state = super::CACHE.lock();
    state.hooks.mapped_revoke_paused = false;
    state.hooks.mapped_revoke_release = false;
    Ok(())
}

#[cfg(not(feature = "page-cache-trace"))]
pub(super) fn pause_mapped_revoke() -> basic::AlienResult<()> {
    Ok(())
}

#[cfg(feature = "page-cache-trace")]
pub(super) fn wait_mapped_revoke_paused() -> basic::AlienResult<()> {
    let mut attempts = 0usize;
    loop {
        let paused = {
            let state = super::CACHE.lock();
            state.hooks.mapped_revoke_paused && !state.pages.is_revoking_empty()
        };
        if paused || attempts >= PAUSE_YIELD_LIMIT {
            break;
        }
        basic::yield_now()?;
        attempts += 1;
    }
    Ok(())
}

#[cfg(not(feature = "page-cache-trace"))]
pub(super) fn wait_mapped_revoke_paused() -> basic::AlienResult<()> {
    Ok(())
}

#[cfg(feature = "page-cache-trace")]
pub(super) fn take_revoke_failure() -> bool {
    let mut state = super::CACHE.lock();
    if state.hooks.fail_revoke {
        state.hooks.fail_revoke = false;
        true
    } else {
        false
    }
}

#[cfg(not(feature = "page-cache-trace"))]
pub(super) fn take_revoke_failure() -> bool {
    false
}

#[cfg(feature = "page-cache-trace")]
pub(super) fn should_fail_frame_alloc(plan: FillPlan) -> bool {
    matches!(plan.action, Some(FillAction::FailFrameAlloc))
}

#[cfg(feature = "page-cache-trace")]
pub(super) fn delay_before_wait(
    key: &PageKey,
    _ticket: &super::bookkeeping::WaitTicket,
) -> AlienResult<bool> {
    let active = {
        let state = super::CACHE.lock();
        state.hooks.delay_waiter_active(key)
    };
    if !active {
        return Ok(false);
    }
    loop {
        if super::CACHE.lock().hooks.wake_sent(key) {
            break;
        }
        basic::yield_now()?;
    }
    super::CACHE.lock().hooks.finish_delay_waiter(key);
    Ok(true)
}

#[cfg(feature = "page-cache-trace")]
pub(super) fn note_wake_sent(key: &PageKey) {
    super::CACHE.lock().hooks.finish_wake(key);
}

#[cfg(not(feature = "page-cache-trace"))]
pub(super) fn should_fail_frame_alloc(_plan: FillPlan) -> bool {
    false
}

#[cfg(not(feature = "page-cache-trace"))]
pub(super) fn delay_before_wait(
    _key: &PageKey,
    _ticket: &super::bookkeeping::WaitTicket,
) -> basic::AlienResult<bool> {
    Ok(false)
}

#[cfg(not(feature = "page-cache-trace"))]
pub(super) fn note_wake_sent(_key: &PageKey) {}

#[cfg(feature = "page-cache-trace")]
pub(super) fn print_stats(stats: super::bookkeeping::CacheStats) {
    basic::println!(
        "VFS_PAGE_CACHE_STATS ready={} loading={} retired={} pinned={} resident_pages={} resident_bytes={} failed={} hits={} misses={} evictions={} invalidations={} active_quota={} active_slots={} active_loading={} mapped_loading={} active_ready={} mapped_ready={} allocated_loading={} quarantined={} active_evictions={} pressure_releases={} active_pressure_releases={} mapped_pressure_releases={}",
        stats.ready,
        stats.loading,
        stats.retired,
        stats.pinned,
        stats.resident_pages,
        stats.resident_bytes,
        stats.failed,
        stats.hits,
        stats.misses,
        stats.evictions,
        stats.invalidations,
        stats.active_quota,
        stats.active_slots,
        stats.active_loading,
        stats.mapped_loading,
        stats.active_ready,
        stats.mapped_ready,
        stats.allocated_loading,
        stats.quarantined,
        stats.active_evictions,
        stats.pressure_releases,
        stats.active_pressure_releases,
        stats.mapped_pressure_releases
    );
}

#[cfg(feature = "page-cache-trace")]
pub(super) fn print_memory_stats(stats: basic::FrameAllocatorStats) {
    basic::println!(
        "VFS_PAGE_CACHE_MEMORY managed={} free={} low={} high={} pressure_events={} latched={} last_request={} last_free_before={} last_free_after={}",
        stats.managed,
        stats.free,
        stats.low,
        stats.high,
        stats.pressure_sequence,
        stats.pressure_latched as u8,
        stats.last_request,
        stats.last_free_before,
        stats.last_free_after
    );
}

#[cfg(feature = "page-cache-trace")]
pub(super) fn print_watermark_result(ok: bool, low: usize, high: usize) {
    basic::println!(
        "VFS_PAGE_CACHE_WATERMARK ok={} low={} high={}",
        ok as u8,
        low,
        high
    );
}

pub(super) struct TraceState {
    #[cfg(feature = "page-cache-trace")]
    just_filled: Option<PageKey>,
}

impl TraceState {
    pub(super) fn new() -> Self {
        Self {
            #[cfg(feature = "page-cache-trace")]
            just_filled: None,
        }
    }

    #[cfg(feature = "page-cache-trace")]
    pub(super) fn on_fill(&mut self, key: PageKey) {
        self.just_filled = Some(key);
        basic::println!("VFS_PAGE_CACHE_FILL {}", key.index);
    }

    #[cfg(feature = "page-cache-trace")]
    pub(super) fn on_hit(&mut self, key: PageKey) {
        if self.just_filled.take() != Some(key) {
            basic::println!("VFS_PAGE_CACHE_HIT {}", key.index);
        }
    }

    #[cfg(feature = "page-cache-trace")]
    pub(super) fn on_reject(&self, key: PageKey) {
        basic::println!("VFS_PAGE_CACHE_REJECT {}", key.index);
    }

    #[cfg(not(feature = "page-cache-trace"))]
    pub(super) fn on_fill(&mut self, _key: PageKey) {}

    #[cfg(not(feature = "page-cache-trace"))]
    pub(super) fn on_hit(&mut self, _key: PageKey) {}

    #[cfg(not(feature = "page-cache-trace"))]
    pub(super) fn on_reject(&self, _key: PageKey) {}
}
