//! Test instrumentation and trace events for the VFS page cache. Production
//! builds compile the hooks out; the public operations remain no-ops.

use super::bookkeeping::{FileIdentity, PageKey};
use super::ReadCache;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(feature = "page-cache-trace")]
enum TestHookMode {
    UnstableIdentity,
    FailIo,
    FailAlloc,
    PauseFill,
    FailWaiter,
    PauseMutation,
}

#[cfg(feature = "page-cache-trace")]
struct TestHook {
    mode: TestHookMode,
    page: u64,
    consumed: bool,
    waiter_seen: bool,
}

#[cfg(feature = "page-cache-trace")]
const PAUSE_YIELD_LIMIT: usize = 10_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(feature = "page-cache-trace")]
enum FillAction {
    FailIo,
    FailAlloc,
    PauseFill,
    FailWaiter,
}

#[cfg(feature = "page-cache-trace")]
pub(super) struct FillPlan {
    action: Option<FillAction>,
    pub(super) epoch: u64,
}

#[cfg(not(feature = "page-cache-trace"))]
pub(super) struct FillPlan {
    pub(super) epoch: u64,
}

#[cfg(feature = "page-cache-trace")]
const HOOK_PREFIX: &str = "cache-hook-";

#[cfg(feature = "page-cache-trace")]
fn parse_test_hook_path(path: &str) -> Option<(TestHookMode, u64)> {
    let name = path.rsplit('/').next()?;
    let rest = name.strip_prefix(HOOK_PREFIX)?;
    let mut parts = rest.split('-');
    let mode = match parts.next()? {
        "identity" => TestHookMode::UnstableIdentity,
        "io" => TestHookMode::FailIo,
        "alloc" => TestHookMode::FailAlloc,
        "pause" => TestHookMode::PauseFill,
        "failure" => TestHookMode::FailWaiter,
        "mutate" => TestHookMode::PauseMutation,
        _ => return None,
    };
    let page = parts.next()?.strip_prefix('p')?.parse().ok()?;
    Some((mode, page))
}

#[cfg(feature = "page-cache-trace")]
pub(super) fn is_test_hook_path(path: &str) -> bool {
    parse_test_hook_path(path).is_some()
}

#[cfg(feature = "page-cache-trace")]
use alloc::collections::BTreeMap;
#[cfg(feature = "page-cache-trace")]
use basic::{constants::LinuxErrno, AlienResult};

pub(super) struct Hooks {
    #[cfg(feature = "page-cache-trace")]
    hooks: BTreeMap<FileIdentity, TestHook>,
    #[cfg(feature = "page-cache-trace")]
    epoch: u64,
}

impl Hooks {
    pub(super) fn new() -> Self {
        Self {
            #[cfg(feature = "page-cache-trace")]
            hooks: BTreeMap::new(),
            #[cfg(feature = "page-cache-trace")]
            epoch: 0,
        }
    }

    pub(super) fn bump_epoch(&mut self) {
        #[cfg(feature = "page-cache-trace")]
        {
            self.epoch = self.epoch.wrapping_add(1);
        }
    }

    #[cfg(feature = "page-cache-trace")]
    pub(super) fn arm(&mut self, file: FileIdentity, path: &str) {
        let Some((mode, page)) = parse_test_hook_path(path) else {
            return;
        };
        self.hooks.insert(
            file,
            TestHook {
                mode,
                page,
                consumed: false,
                waiter_seen: false,
            },
        );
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
                && matches!(hook.mode, TestHookMode::PauseFill | TestHookMode::FailWaiter)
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
                TestHookMode::PauseFill => Some(FillAction::PauseFill),
                TestHookMode::FailWaiter => Some(FillAction::FailWaiter),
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
    fill: u64,
    plan: FillPlan,
) -> AlienResult<Option<LinuxErrno>> {
    let action = match plan.action {
        Some(FillAction::PauseFill) | Some(FillAction::FailWaiter) => {
            loop {
                if super::CACHE.lock().hooks.waiter_seen(key) {
                    break;
                }
                if let Err(error) = basic::yield_now() {
                    let mut state = super::CACHE.lock();
                    state.hooks.finish_paused_fill(key, true);
                    state.pages.complete(*key, fill, None);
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
