# Frame-backed VFS page cache closeout

[Stage goal](goal.md) · [Design](design.md)

Closed on 2026-12-31 as partial: the frame-backed cache, generation/retired lifecycle, bounded capacity accounting, complexity-bounded indexes, incremental statistics, and kernel wait/wakeup fix are implemented and verified through QEMU guest scenarios. Asynchronous cancellation/termination of a sleeping page-cache waiter and task-id reuse discrimination remain unverified follow-up because the current kernel has no guest-accessible kill path during a parked VFS wait.

## Acceptance results and evidence

| Criterion | Check and observed result |
|---|---|
| Resident data in VFS-owned 4 KiB physical frames; fallible allocation returns an error; distinct `pa`/`kva` access | Passed. `FrameTracker::try_new` returns `Option` from the new fallible kernel frame allocation API, and `BasicFrame` stores `paddr`/`kaddr` separately; cache code accesses payload through `kva` and never casts `pa` to a pointer. `page-cache fail-alloc` exercises both injected fill failure and the trace `frame` hook on the `FrameTracker::try_new` failure branch, observing `ENOMEM` followed by successful retry. |
| `PageInfo` contract and generation-matched release | Passed. `PageInfo` carries `pa`, `kva`, key, page index, and generation. `PageToken` release matches key, generation, and `Arc` identity in `PageCache::release`; the retired scenario exercises old-generation survival after invalidation and cleanup. |
| Existing cached-read behavior, EOF/tail zeroing, short reads, shared offsets, hit avoids backend read | Passed. `pytest tests/qemu/page_cache -q --build-dir build`: 20 passed. Basic/offset/reuse/mutation/large-read/failure scenarios check zero-length, unaligned, cross-page, EOF, truncated tail, copied-byte short read, shared descriptor offset, and trace fill/hit counts showing resident reuse and no fill on warm reads. |
| Single-flight cold fill, sleeping waiters, failure retry, wake-before-wait, dispatch once | Passed. `concurrent_fill` observes one fill and one waiter hit; `wake_before_wait` uses the `beforewait` hook so the loader wakes the task before the waiter enters `wait_now`, and the waiter consumes the kernel pending wake; `fail_waiter` observes loader `EIO` and waiter retry success. `waiter_smp` runs the concurrent check on trace images for SMP 1, 4, and 8; SMP 2 is covered by `concurrent_fill`. |
| Task exit/cancellation removes sleeping waiter without task/page-reference leak; canceled waiter not pinned; terminal task not dispatched | Partial/unverified end-to-end. Kernel `exit_now`/`remove_task` clear pending wakeups and waiter registrations, and `WaitTicket`/`PageToken` drop paths release reserved references; `wake_up_wait_task` ignores removed task registry entries. No guest-accessible asynchronous task kill/cancel while parked exists in the current kernel, so this scenario could not be constructed through normal syscalls. Task-id reuse has no generation token yet; recorded as follow-up in design and memory. |
| Invalidation during loading discards stale frame/retries; ready invalidation retires pinned frame until final generation release | Passed. `mutation_race` observes one rejected stale fill, one refill, and updated bytes. `retired` keeps a pinned hit token while a writer invalidates the page, verifies the old token still returns old bytes after the fresh descriptor sees new bytes, and trace stats show `pinned=1` before invalidation and `retired=0`/`pinned=0` after release. Generation checks in `complete_success` and `release` prevent stale publication/release (code review plus lifecycle scenario). |
| Bounded budget includes ready/loading/pinned/retired; full no-evictable miss bypasses without spinning; loading owns frame before I/O | Passed. `capacity` uses the trace `cap1` hook to set the budget to one page, pins that page via paused hit, and reads another file successfully through the backend with `resident_pages=1`, `ready=1`, `pinned=1`, `loading=0`, `evictions=0`; after release `pinned=0`, `retired=0`, `resident_pages<=1`. `pressure` and `large_read` keep sequential/concurrent reads bounded. |
| `O(log N)` lookup/eviction and `O(log N + K)` range invalidation; bounded work for large file/invalidation | Passed by implementation review and behavior checks. Live index is `BTreeMap<PageKey, ...>`, victim order is `BTreeSet<(seq, PageKey)>`, and `invalidate_range` iterates only the requested key range. `large_read` reads `(256+8)` pages; `stats` shows a narrow write invalidates exactly one of two resident pages (`invalidations` delta `1`). |
| Incremental `O(1)` statistics with defined counters | Passed. `stats` snapshots show ready/loading/retired/pinned/resident/failed/hits/misses/evictions/invalidations counters; `stats()` derives totals from maintained counters and map lengths without iterating entries. Hit/miss/eviction/invalidation/failure definitions match code and design. |
| Existing page-cache guest scenarios, special files, FAT storage, `hello`, `llama2` | Passed. `pytest tests/qemu/page_cache -q --build-dir build`: 20 passed. `pytest tests/qemu/smp tests/qemu/storage tests/qemu/domains tests/qemu/block tests/qemu/boot tests/qemu/apps/test_hello_runtime.py -q --build-dir build --no-build`: 12 passed. After running `scripts/download-models.sh` and reconfiguring Meson, `pytest tests/qemu/apps/test_llama2_model_load.py -q --build-dir build`: 1 passed. |
| Wait/wakeup exercised through real scheduler/VFS: paused fill sleep, wake-before-wait, cancellation/exit cleanup, SMP 1/2/4/8; normal guest syscalls and hooks | Partial. Paused-fill sleep, wake-before-wait, failure retry, and SMP 1/2/4/8 page-cache concurrency are verified (`20` page-cache tests, `waiter_smp` 1/4/8 plus `concurrent_fill` SMP 2). Cancellation/exit cleanup while parked remains unverified end-to-end (see partial criterion above). All checks use normal guest file syscalls and deterministic hooks in the production path, never private cache imports. |

## Measured results

- `pytest tests/qemu/page_cache -q --build-dir build`: `20 passed in 91.76s`.
- `pytest tests/qemu/smp tests/qemu/storage tests/qemu/domains tests/qemu/block tests/qemu/boot tests/qemu/apps/test_hello_runtime.py -q --build-dir build --no-build`: `12 passed in 34.16s`.
- `pytest tests/build -q`: `22 passed in 7.82s`.
- `scripts/check-cargo-locks.sh`: `Verified 45 Cargo workspaces.`
- `ninja -C build qemu-smp-2`: succeeded for the non-trace kernel/initramfs path.
- `pytest tests/qemu/page_cache/test_waiter_smp.py -q --build-dir build --no-build`: `3 passed in 12.43s` (also included in the 20-test page-cache run).
- `pytest tests/qemu/page_cache/test_wake_before_wait.py tests/qemu/page_cache/test_fail_alloc.py tests/qemu/page_cache/test_cache_stats.py -q --build-dir build`: `3 passed in 30.03s` (also included in the 20-test run).
- `pytest tests/qemu/apps/test_llama2_model_load.py -q --build-dir build` after downloading optional models and reconfiguring Meson: `1 passed in 9.27s`.

## Problems, causes, and resolutions

- The original VFS cache payload was a heap `Vec<u8>`, so it could not back PTEs. Replaced it with owned `FrameTracker` frames and split `BasicFrame` into `paddr`/`kaddr`; the kernel allocator exposes fallible `try_alloc_frames` and a separate `phys_to_kern_virt` accessor.
- The original job used a global adapter lock, but this stage's first implementation verification was slowed by build serialization; build parallelization was explicitly deferred by the author and kept out of this stage. The trace image matrix now reuses the existing per-hart kernels and trace initramfs aliases so SMP wait checks do not add build configurations.
- `qemu-trace-smp-1` shell tests initially failed because `prepare_shell` sent readiness probes before a one-hart boot reached the shell; the new wait test now waits for the boot marker (`wait_boot`) before probing, and the failure was a harness race rather than a page-cache/kernel fault.
- The existing `fail_waiter` scenario expects the failing loader to return `EIO` while the waiting reader retries and succeeds. The initial design wording said waiters received the error; implementation retained the existing retry behavior, and goal/design were corrected with a dated closeout revision.
- Opening stats-hook paths via `hook_test_path` caused existence probes to re-arm/print snapshots; tests now use fixed stats paths and `open_stats` (open without writing) so snapshots occur at intended points. Original `retired`/`capacity` scenarios were tightened this way.
- Trace hooks were added under the existing `page-cache-trace` feature: `hit` pins a ready page for retirement checks, `stats` prints an `O(1)` counter snapshot, `cap1` tests no-evictable capacity fallback, `frame` exercises allocation failure, and `beforewait` exercises pending-wake consumption. Production builds compile them out.
- The generic VFS host unit-test crate still cannot compile because its dependency chain includes RISC-V inline assembly; acceptance uses guest integration scenarios per the previous stage and [testing rule](../../rules/testing.md).

## Implementation symbols and paths

- Kernel wait/wakeup: `TASK_WAIT_QUEUE`, `register_new_task`, `finish_switch_out`, `wait_now`, `wake_up_wait_task`, `remove_task` in `src/kernel/src/task/scheduler.rs`; `finish_switch_out` use in `src/kernel/src/task/processor.rs`.
- Fallible frame allocation and `pa`/`kva`: `try_alloc_frames`, `phys_to_kern_virt` in `src/base/mem/src/frame.rs`; `RawFrame`, `try_alloc_raw_frame`, `free_raw_frame` in `src/domain-lib/corelib/src/lib.rs`; `BasicFrame.paddr`/`kaddr` in `src/domain-lib/io/src/frame.rs`; `FrameTracker::try_new` in `src/domain-lib/basic/src/vm/frame.rs`; `DomainSyscall` frame methods in `src/kernel/src/domain_helper/syscall.rs`.
- VFS cache: `PageInfo`, `CachedPage`, `PageToken`, `PageCache`, `WaitTicket`, `CacheStats` in `src/domains/common/vfs/vfs/src/page_cache/bookkeeping.rs`; `ReadCache`, `load_page`, `read`, `stats_snapshot` in `src/domains/common/vfs/vfs/src/page_cache.rs`; trace hooks in `src/domains/common/vfs/vfs/src/page_cache/hooks.rs`.
- Guest tests: `src/user/musl/ftest/src/bin/page-cache.rs`; new QEMU pytest nodes `tests/qemu/page_cache/test_retired_page.py`, `test_cache_stats.py`, `test_capacity_bypass.py`, `test_wake_before_wait.py`, `test_waiter_smp.py`; helper `stats()` in `tests/qemu/page_cache/trace.py`.
- Build/test graph: `meson.build` and `build-system/manifest.py` trace aliases for existing hart configurations; `tests/README.md` layout and [testing rule](../../rules/testing.md).

## Open issues and follow-up work

- Frame-backed `mmap`/PTE integration, rmap/revocation, TLB shootdown, and mapped-page lifetime remain the next stage.
- Separate fixed/mapped and active/evictable page pools, capacity waiting, and mapped-page pressure reclaim remain deferred per the stage goal/design.
- Asynchronous task kill/cancel while parked in a page-cache waiter cannot be exercised because the kernel has no such guest path; task-id reuse discrimination in pending wake state is also future work.
- `MADV_DONTNEED`/`MADV_WILLNEED`, prefetch, `/proc/pagecache`, full namespace `unlink`/`rename` target invalidation, VFS replacement fencing, offset gates, and atomic `O_APPEND` remain out of scope.
- Optional external `llama2` model assets are not committed; the QEMU compatibility test skips when they are absent. After `scripts/download-models.sh` populated them locally and Meson was reconfigured, the test passed on 2026-12-31. K3 board execution was not attempted because no board/ostool hardware was available.
- Build-system parallelization was explicitly deferred by the author during this stage; no build-parallelism change is claimed here.

## Related material

- [Stage goal](goal.md) · [Stage design](design.md)
- [Rules index](../../rules/README.md), especially [testing](../../rules/testing.md), [design](../../rules/design.md), [documentation](../../rules/documentation.md), [maintenance](../../rules/maintenance.md), and [alienos-design](../../rules/alienos-design.md).
