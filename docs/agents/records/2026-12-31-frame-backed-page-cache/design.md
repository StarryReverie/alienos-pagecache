# Stage design — Frame-backed VFS page cache

[Stage goal](goal.md)

## Overview

The VFS page cache keeps its lookup key and admission policy from the [read page cache stage](../2026-12-30-vfs-read-page-cache/design.md), but changes the payload of each cached page from a heap `Vec<u8>` to an owned 4 KiB physical frame. Each page instance receives a unique generation and a small state record. Readers pin a page by generation while copying data from its direct virtual address; invalidation removes the page from the lookup index and defers frame release while references remain.

The kernel wait primitive is corrected before VFS waiters replace yield polling. The page cache never holds its lock while performing file I/O, sleeping, waking tasks, or freeing frames.

## Modules, interfaces, and data flow

### Physical frames and address contract

- The kernel memory allocator gains a fallible frame allocation operation used by a new owned-frame wrapper in the domain library. Allocation returns a physical address and the kernel-accessible virtual address for the same frame, together with owner accounting for the VFS domain.
- The kernel owns the mapping between `pa` and `kva`. Current kernels may derive both from the same linear mapping, but that rule is centralized in the allocator/accessor; VFS stores both fields and never converts one to the other by pointer cast.
- An owned cache frame releases its allocation on drop through the same owner accounting. Frame release is deferred until after the cache lock is released.
- `PageInfo` contains the frame's `pa`, its `kva`, `PageKey`, `page_index`, and `generation`. `PageInfo.pa` is an opaque physical address intended for a future PTE writer. VFS page fill, copy, and comparison use `kva`.

### Page identity, generation, and references

- `PageKey` continues to be the cached file identity plus page index. The existing FAT domain-incarnation, mount, and real inode identity is retained. Handles without verified identity and non-regular files bypass the cache.
- `generation` is a cache-wide monotonically increasing identifier allocated for each page instance. Allocation uses checked arithmetic and reports resource exhaustion rather than wrapping or panicking.
- A lookup pins a `CachedPage` and returns an internal token carrying its key and generation. A token keeps the frame alive across lock release while the reader copies from `kva`.
- `release(token)` matches the token's key and generation. If the key still names that generation, it decrements the live page count. If the page was invalidated, it matches the retired table entry by generation and decrements there. A token whose generation matches neither is stale and must not touch any newer page. Returning the last reference may detach the frame/metadata, which the caller drops after releasing the cache lock.

### State machine and retired pages

A page slot follows these states while it owns a frame:

```text
Loading -> Ready
Loading -> Invalidated -> discarded
Loading -> Failed -> discarded
Ready -> Invalidated (no references) -> frame released
Ready -> Retired (references remain) -> last release -> frame released
```

- A missing page that is admitted reserves a frame and a `Loading` entry before starting file I/O. The reserved frame is charged immediately, so completion never needs more capacity.
- An invalidation removes the live entry from the keyed index first. A `Loading` entry is detached by generation and marked invalidated; its loader may still be writing the frame, so only the loader discards that frame after I/O returns. The key is free for a new lookup with a new generation and its own frame.
- A `Ready` page with no references releases its frame directly. One with references moves to the retired table keyed by generation or `(PageKey, generation)`. The table also retains enough identity to process a final generation-matched release and to report the retired count.
- A failed load releases its frame, removes the live entry, and wakes waiting requests to retry against the now-absent page; the failing loader itself returns the error. No `Failed` entry remains in the keyed map; a later lookup can reserve and retry immediately.

### Single-flight and waiter results

- The keyed index contains at most one entry for a `(PageKey, page_index)`. If it is `Loading`, a new reader registers a waiter under the cache lock, releases the lock, and waits through the corrected kernel primitive.
- Each waiter entry records the load generation it joined. A completion under the cache lock publishes `Ready` on success, or records a "retry" result on failure or invalidation. The loader collects wakeups and performs them after dropping the cache lock; the failing loader returns the error to its own caller while waiters retry as a new access.
- A successful waiter receives a reserved page reference to the published generation, so the page cannot be evicted between publication and waiter scheduling. The waiter consumes that reference for its copy; dropping an unclaimed waiter ticket drops its reserved token and releases the pin. Failure and invalidation complete waiters with a retry result and no live page reference.
- Waiters never poll. The kernel wait primitive supplies a pending-wakeup slot per waiting task.

### Kernel wait/wakeup primitive

The current `wait_now()` marks a task waiting and inserts it into `TASK_WAIT_QUEUE` before `schedule()`, while `wake_up_wait_task()` only succeeds if the task is already in that queue. A wakeup arriving in between is lost, and an early wakeup can enqueue a task that has not yet switched out.

The corrected state transition keeps wait state and pending wake state under the same scheduler synchronization:

- Wakeup for a task that is not yet parked records one pending wakeup. It does not enqueue the task while it is still running.
- The waiting task atomically checks and consumes pending wakeup under the lock; if present, it returns without sleeping. Otherwise it becomes parked and switches out.
- Re-enqueue happens once from a parked state, never while the task is still executing on a hart.
- Task termination removes wait registrations and pending wakeups; task-domain removal clears the registry entry so wakeups for a removed task are ignored. Wait state is keyed by task id; distinguishing reused task ids with an explicit generation remains follow-up work.
- The VFS waiter registration happens before the cache lock is released, so a loader can always find and complete the waiter. Wakeup may happen before the waiter calls into the kernel; the pending state covers that window, and a `page-cache-trace` hook scenario makes a loader wake the waiter before its kernel wait call.

### Cache indexes, eviction, and capacity

- The live index is `BTreeMap<PageKey, ...>` ordered by file identity and page index. Lookup is `O(log N)`. Single-file invalidation walks only `(file, first_index)..=(file, last_index)` and costs `O(log N + K)`; invalidating a file's whole range uses the same file-scoped bounds instead of scanning other files.
- A separate ordered victim index contains only `Ready` pages with no pins. Cache hits remove a page from the victim index while pinned and reinsert it on final release with a fresh access sequence, giving `O(log N)` LRU-style eviction without scanning the cache.
- Capacity is a fixed frame count (initially the existing 256-page budget). Every allocated cache frame is charged, including `Loading`, stale-loading, `Ready`, pinned, and retired frames. Detached loading entries remain charged until their loader drops the frame. The cache therefore cannot grow beyond the frame budget by moving pages to retired or detached sets.
- On a miss with no free capacity, admission evicts the oldest evictable page. If no evictable page exists, the lookup reports "not admitted" and the read serves the data from the backend into its bounded caller/transfer buffer. It does not reserve a slot, spin, or wait for capacity. Existing `Loading` entries for the same page still use single-flight waiting.
- Pins are short-lived: they cover copying from `kva` and are not held across backend I/O, sleeping, or scheduler calls. A loading slot already owns its frame. This avoids cyclic capacity dependencies while capacity waiting remains out of scope.

### Read and fill flow

1. Resolve file identity and page position. Uncached file types or uncertain identities use the existing backend read.
2. Under the cache lock, check mutation guards/admission and look up the page. Hit returns a generation-scoped pin; loading registers a waiter; absent checks capacity and either reserves a loading frame or reports not admitted.
3. Outside the lock, a selected loader reads the page through the filesystem's full-page backend path into a temporary `DVec`. The temporary buffer is bounded by the number of in-flight loader slots and is not retained by the cache. The loader copies valid bytes into the reserved frame through `kva` and zeroes the remaining bytes. The page records its valid length so EOF/tail copying never exposes uninitialized frame bytes.
4. Under the cache lock, the loader completes only if its loading generation is still current and the mutation/admission epoch still permits publication. A successful completion publishes `Ready`, inserts the victim index entry, and assigns reserved references to waiters. A stale or invalidated result discards the frame and wakes waiters to retry. A backend or allocation failure discards the frame, removes the loading slot, wakes waiters to retry, and returns the error to the failing loader.
5. A pinned reader copies from `kva` outside the lock, releases its pin by generation, and continues with the next page. If a later page fails after bytes were copied, the read returns the copied byte count. A loader's or admitted page's frame is never copied into a resident heap page.

### Mutation and namespace policy

Write, truncate, and mutation-race behavior keeps the existing mutation guard and epoch check. Before the backend mutation, affected ranges are invalidated by key page range; the guard prevents reads from admitting pages while mutation is active, and a loader racing invalidation discards its result. The existing conservative policy that suspends cache admission after a namespace change remains in this stage; precise `unlink`/`rename` target invalidation remains a follow-up stage.

### Statistics

All counters are updated while holding the cache lock and snapshotted without scanning the indexes:

- `ready`, `loading`, `retired`, and resident frame/byte counts are maintained as entries move between indexes and states.
- `failed` counts failed load completions; no resident entry is needed for the count.
- `hits` counts a served resident page; `misses` counts an admitted or attempted cache lookup that does not hit a ready page. `evictions` counts capacity-driven removals only, distinct from `invalidations` caused by mutation or invalidation. Fill failures are counted separately from misses.
- Test observability extends the existing `page-cache-trace` hooks with an on-demand counter snapshot. A production `/proc/pagecache` interface is deferred with prefetch and policy statistics.

## Key decisions and rationale

- **Frames instead of heap payloads.** File mappings must point PTEs at cache frames, so storing data in heap `Vec`s would require a second copy and break read/mmap sharing.
- **Explicit `pa` and `kva` in one frame contract.** Keeping conversion inside the allocator avoids propagating today's identity-mapping assumption into the cache or future page-table code.
- **Generation matching for release.** Invalidation allows a new page for the same key to exist while old pins or future mappings still reference the old frame. Generation prevents a late release from corrupting the new page.
- **Retired pages charged against capacity.** A removed-but-pinned frame still consumes physical memory; excluding it would let actual frame use exceed the cap.
- **No capacity wait queue in this stage.** Without mapped pages, pins and in-flight loads are bounded transient holders. Skipping admission on a full non-evictable cache preserves read progress and avoids a new waiting mechanism. A later stage will split fixed (mapped/non-evictable) and active (evictable) page sets and define reclaim or failure policy for fixed pages.
- **Waiter results reserved on completion.** Waking waiters without transferring a page reference would allow eviction before a waiter runs, causing duplicate loads and breaking single-flight reuse. Reserved references ensure every successful waiter uses the loaded generation; cancellation drops the reference.
- **Kernel fix before sleeping VFS waiters.** VFS-side waiter registration cannot repair a wakeup lost inside the scheduler. Fixing the pending-wakeup transition makes sleeping waiters safe for this and later page-cache waits.

## Failure paths and constraints

- Frame allocation failure returns `ENOMEM`; the reservation is removed, waiters are woken to retry, and the read returns its prior copied-byte short-read rule. No `panic`/`unwrap` handles recoverable frame or I/O failure. The trace `frame` hook exercises the `FrameTracker::try_new` failure branch without allocating a frame.
- Backend I/O failure, short/failed fill results exceeding page size, and stale/invalidated completions drop the reserved frame outside the cache lock, remove metadata, and wake waiters to retry.
- Invalidation and eviction detach entries under the lock and release frames after unlocking, avoiding page-cache lock versus kernel allocator lock nesting.
- Lock discipline: the cache lock protects only in-memory bookkeeping/state. No file I/O, scheduler wait/wakeup, task-domain call, or frame deallocation occurs while it is held. Waking waiters is done from a collected list after unlock.
- Retired/loading metadata and waiter entries are bounded by the fixed frame budget, active waiter task set, and live tasks. Wait tickets own reserved page tokens whose drop releases pins through `PageToken`; error and task-termination paths remove wait registrations. Leaked pins/retired frames are observable through incremental counts and tested by pressure, retired, capacity, and stats cycles.
- Asynchronous task cancellation/kill is not available in the current kernel, so termination of a task while parked in a page-cache waiter cannot be constructed through a guest syscall. The cleanup code paths exist and are exercised structurally, but this scenario remains unverified end-to-end (recorded in the stage summary).
- The cache keeps existing conservative behavior for uncertain identity, non-FAT files, special files, and namespace changes. This stage does not claim general VFS identity or namespace replacement correctness.

## Verification plan

Follow the [testing rule](../../rules/testing.md). Build with Meson and use the existing QEMU pytest layout from [tests/README.md](../../../../tests/README.md); guest programs exercise normal file syscalls against real VFS and FAT domains. Existing scenarios are the compatibility baseline, with new focused tests added by behavior under `tests/qemu/page_cache/` and scheduler/wait coverage under the relevant guest behavior directory.

Checks:

- Existing page-cache suite: basic reads, offset semantics, reuse, mutation, large read, pressure, I/O/alloc/waiter failure, mutation race, namespace coherence, uncertain identity; plus storage, SMP 1/2/4/8, hello, and optional llama2 checks. Trace fill/hit counts confirm resident hits avoid backend reads and `read()` uses cached frames.
- New frame/capacity checks through guest scenarios and trace snapshots: `capacity` resets the trace-build cache budget to one page, pins that page through a paused hit, and reads another file through the backend without waiting or evicting; `stats` verifies incremental ready/loading/retired/pinned/resident counts and exact narrow invalidation count; `fail_alloc` checks both the injected fill error and the `frame` hook on the `FrameTracker::try_new` failure branch.
- New invalidation/lifetime checks using existing deterministic pause hooks: `mutation` race invalidates while loading, rejects the stale result, and refills; `retired` invalidates a pinned ready page, verifies the old token still returns the old generation while fresh reads see updated data, and checks pinned/retired counters return to zero after release. Generation matching prevents stale releases from touching newer pages by key/generation/pointer identity review.
- Waiting checks: `concurrent_fill` covers sleep after a paused fill; `wake_before_wait` uses the `beforewait` hook so the loader completes and wakes the task before the waiter calls kernel wait, then verifies that wait consumes the pending wake; `fail_waiter` verifies retry after loader failure. `waiter_smp` runs the concurrent check on trace images for SMP 1, 4, and 8 alongside SMP 2. Task cancellation/exit while parked remains unverified because the kernel has no asynchronous kill path.
- Complexity checks: `large_read` reads a file larger than the 256-page budget; `stats` verifies a write invalidates exactly one affected page; `stats()` computes its snapshot from maintained counters and map lengths without traversing entries. BTreeMap/BTreeSet index operations provide `O(log N)` lookup, eviction, and `O(log N + K)` range invalidation by construction.
- Build/test behavior: final results are recorded in [summary.md](summary.md). K3 board execution remains hardware-dependent and is not claimed because no board was available.

Host unit tests for VFS remain unavailable because the domain dependency chain includes RISC-V assembly; acceptance uses RISC-V guest integration scenarios as in the previous stage.

## Significant design revisions

- 2026-12-31: Initial design opened with frame-backed pages, fallible `pa`/`kva` allocation, generation-scoped pins/retired pages, bounded capacity, incremental stats, and corrected kernel wait/wakeup. Reason: prepare page-cache pages for later PTE mapping without losing read correctness or lifetime safety.
- 2026-12-31: Capacity waiting and fixed/active page-pool separation were explicitly deferred; on capacity exhaustion with no evictable page the read bypasses admission instead of waiting. Reason: avoid introducing a long-lived capacity policy before mapped-page reclaim exists. Impact: no capacity wait state in this stage; future mapping stage will partition fixed and active pages and define reclaim/failure behavior.
- 2026-12-31: Final closeout aligned waiter failure semantics with the implementation and preserved `fail_waiter` behavior (waiters retry, failing loader returns the error), recorded trace hooks for `retired`, `stats`, `capacity`, `frame`, and `beforewait`, and noted asynchronous waiter cancellation and reused task ids as unverified follow-up. Reason: design must match final code and verification must only claim exercised behavior.
