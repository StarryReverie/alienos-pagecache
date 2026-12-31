# Stage goal — Frame-backed VFS page cache

## Stage name and start date

Stage name: `frame-backed-page-cache`. Opened on 2026-12-31. Status: Closed (partial); see [summary.md](summary.md).

## Background and related stages

The [VFS read page cache](../2026-12-30-vfs-read-page-cache/goal.md) stage serves ordinary cached file reads from VFS-owned 4 KiB pages, but each page payload is a heap `Vec<u8>` and waiters poll with `yield_now()`.

The next file-mapping stage needs cache pages to be physical frames that a task page table can map without copying. This stage establishes that foundation: physical-frame page storage, explicit physical and virtual addresses, generation-scoped page references, retired-page lifetime, bounded frame accounting, complexity-bounded indexes, and a correct sleeping wait primitive. File mappings themselves remain out of scope.

## Expected outcome

Ordinary reads of cacheable regular files use VFS-owned 4 KiB physical frames for resident page data. The cache remains behaviorally compatible with the existing read cache, while each page has an explicit lifetime through loading, ready, invalidated, failed, and retired states. Page frames are released only when their last valid reference is dropped, and every frame is charged against a bounded cache capacity.

Some operations need to sleep for single-flight page loading or for kernel task synchronization. They must use a kernel wait primitive that cannot lose a wakeup that arrives before the waiter sleeps, and that cleans up waiters when a task exits or is canceled. This stage does not add a capacity-wait queue.

## Scope and boundaries

In scope:

- Fallible physical-frame allocation for VFS cache pages, with separate physical (`pa`) and directly accessible virtual (`kva`) addresses.
- Frame-backed cached pages and a `PageInfo` contract carrying `pa`, `kva`, key, page index, and generation.
- Generation-scoped page pins and releases, including retired pages and stale-generation release handling.
- Page state transitions, single-flight loading with sleeping waiters, failure recovery, and invalidation during loading.
- One bounded physical-frame budget covering ready, loading, pinned, detached, and retired pages.
- `O(log N)` lookup and eviction indexing, `O(log N + K)` file-range invalidation, and `O(1)` incremental statistics.
- A kernel wait/wakeup fix for lost wakeups, duplicate dispatch, and terminal-task cleanup.
- Existing caching policy for FAT file identity, mutations, special files, and conservative namespace behavior.
- QEMU guest integration checks through normal file syscalls and existing page-cache test instrumentation.

Out of scope:

- File-backed `mmap` faults, PTE installation, rmap, page revocation, and TLB shootdown.
- Separate fixed-page and active/evictable page-cache pools or quotas.
- Waiting for cache capacity when all pages are non-evictable; this stage skips cache admission instead.
- Reclaiming mapped pages under pressure.
- `MADV_DONTNEED`, `MADV_WILLNEED`, prefetching, and predictive or policy-directed replacement.
- Full namespace invalidation semantics, open-unlinked files, and atomic replacement.
- VFS domain replacement barriers, per-open-file offset gates, and atomic `O_APPEND`.
- A new `/proc/pagecache` user interface.

## Acceptance criteria

- [x] Resident cached page data is stored in VFS-owned 4 KiB physical frames. A frame allocation is fallible and returns an error instead of panicking when frames are unavailable. `pa` and `kva` are supplied distinctly; the cache reads and writes page contents only through `kva`, and no cache code derives a pointer by casting `pa`.
- [x] `PageInfo` provides `pa`, `kva`, key, page index, and generation. Every page pin/release is matched by generation, so a stale release for an old page generation cannot decrement a newer page for the same key, and cannot free a frame owned by another page.
- [x] Cached reads preserve existing behavior: zero-length, unaligned, cross-page, EOF, truncated-tail, and short-read results are correct; bytes beyond file size are zero-filled; a failure on a later page returns the bytes copied so far; independent descriptors and duplicated descriptors observe the existing shared-offset behavior. Resident hits perform no backend file-data read, and page fill buffers are temporary rather than a second resident copy.
- [x] Concurrent cold requests for the same page start one loader; other readers sleep instead of polling and are completed with the loader result. A loader failure returns the error to the failing caller, releases the loading frame and slot, and wakes waiting readers to retry; a later access can also retry. A wakeup arriving before a waiter sleeps is not lost, and a waiter is dispatched at most once.
- [ ] Task exit or cancellation removes a sleeping waiter without leaking task state or page references. A canceled waiter receives an error or exits without keeping a page pinned. Terminal tasks are not later dispatched by a stale wakeup.
- [x] Invalidating a page during loading prevents that loader from publishing stale data. Its frame is discarded, affected waiters retry against the new state, and a replacement load for the same key receives a higher generation. Invalidation of a ready page removes it from the lookup index immediately; if pinned, it remains in the retired set until the final generation-matched release frees its frame. Retired metadata is deleted at that point.
- [x] Ready, loading, stale-loading, pinned, and retired frames all count against the fixed cache-frame budget. When a new page misses and no evictable page exists, the read bypasses cache admission without spinning, keeps the cache bounded, and still returns correct file data. A loading slot already owns its frame before file I/O starts and never needs additional capacity to complete.
- [x] Page lookup and eviction selection are `O(log N)` or better with no full-cache scan. File-range invalidation uses the ordered index and touches only affected entries. The large-file and invalidation checks demonstrate bounded work when the file is larger than cache capacity.
- [x] Page-cache statistics are maintained incrementally under the cache lock, distinguish live ready, loading, failed, pinned/retired, and resident frame counts, and can be snapshotted in `O(1)` without iterating all pages. Hit, miss, eviction, invalidation, and fill-failure counts have defined, non-overlapping semantics.
- [x] Existing page-cache guest scenarios pass with the frame-backed cache, including reuse, mutation visibility, mutation race, namespace coherence, uncertain identity, I/O failure, allocation failure, waiter failure, concurrent fill, pressure, and a read larger than cache capacity. Special files, FAT storage checks, `hello`, and `llama2` compatibility continue to pass when their required assets are present.
- [ ] The wait/wakeup behavior is exercised through the real scheduler and VFS with guest scenarios covering sleep following a paused fill, wakeup before sleep, cancellation/exit cleanup, and SMP 1, 2, 4, and 8 hart runs. The implementation follows the [testing rule](../../rules/testing.md); acceptance uses normal guest syscalls and existing test hooks rather than invoking cache internals directly.

## Changes to the goal

Initial goal recorded on 2026-12-31.

2026-12-31: Scope narrowed during design discussion. Capacity waiting and separation of fixed and active page-cache pools are deferred; capacity exhaustion in this stage skips cache admission. The kernel wait/wakeup correctness fix is included because single-flight waiters depend on it.

2026-12-31: Loader-failure wording corrected to match the preserved `fail_waiter` behavior and implementation: the failing loader observes the error, while waiting readers retry against the now-absent page. Stage closed with asynchronous task cancellation/exit waiter cleanup implemented but not guest-verifiable in the current kernel; see [summary.md](summary.md).
