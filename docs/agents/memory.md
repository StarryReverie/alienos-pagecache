# Current memory

Last updated on 2026-12-31.

## Active stage

The [pressure-aware file page cache](records/2026-12-31-pressure-aware-page-cache/goal.md) stage is in implementation on `pressure-aware-page-cache`; see its [design](records/2026-12-31-pressure-aware-page-cache/design.md) for the ownership, allocator, reclaim-worker and verification plan. Physical allocator accounting and pressure wakeups are tested under `tests/qemu/memory/`, file-cache quota/reclaim behavior under `tests/qemu/page_cache/`, and replacement-during-reclaim behavior under `tests/qemu/domains/`.

Current verified progress: physical frame accounting, watermark initialization/validation, pressure latch/sequence recording, cache-specific reservation outcomes and the deterministic watermark/statistics hooks are implemented and verified by `tests/qemu/memory/test_frame_accounting.py`. The VFS active read-cache quota is separated from mapped frame charges: mapping tickets transfer frames between active and mapped classes, additional aliases leave the class unchanged, last-ticket release returns a page to active when a slot is free, and the 520-page mapped fixture now completes forward/reverse traversal with zero capacity refaults/evictions while active occupancy stays within 256. Verified by `test_mmap_quota`, updated `test_mmap_pressure`, `test_mmap_sharing` (1/2/4/8 harts), and selected page-cache/mapping tests. QEMU manifest targets now carry `memory_mb` and the 256 MB `qemu-trace-lowmem-smp-2` profile is available and verified alongside the 2048 MB default profile in the memory accounting tests. The kernel pressure coordinator registers a sleepable Task reclaim worker, delivers pressure wakeups from the scheduler-safe idle loop, and the worker reclaims clean active cache pages in bounded batches through the VFS replacement barrier; `test_active_cache_reclaimed_for_anonymous_demand` verifies active pressure releases and reduced active occupancy after an anonymous allocation crosses the low watermark.

The [VFS mmap page cache](records/2026-12-31-vfs-mmap-page-cache/goal.md) stage is closed (partial) on `vfs-mmap-page-cache`; see the [closeout summary](records/2026-12-31-vfs-mmap-page-cache/summary.md) for acceptance evidence and follow-up. Read-only private file mappings share VFS cache frames through borrowed PTEs and mapping tickets, support mutation/namespace revocation with SMP fences, reclaim mapped pages under the 256-frame budget, and reject active-work VFS replacement. Remaining partial items are trace-level protocol observations, explicit race/baseline subchecks, and in-flight replacement guest timing; the branch has been merged into `main`.

The [parallel Cargo builds](records/2026-12-31-parallel-cargo-build/goal.md) stage is [closed](records/2026-12-31-parallel-cargo-build/summary.md) and merged into `main`. It unified the kernel/domain ecosystem into `src/Cargo.toml`/`src/Cargo.lock`, grouped domain builds per configuration, removed the global Cargo adapter lock in favor of per-target-directory locking, and verified fresh/warm/incremental builds plus the full available QEMU suite.

The previous [frame-backed VFS page cache](records/2026-12-31-frame-backed-page-cache/goal.md) stage is [closed (partial)](records/2026-12-31-frame-backed-page-cache/summary.md) and merged into `main`; asynchronous parked-waiter cancellation and task-id reuse remain follow-up.

The previous [Meson builds and pytest integration tests](records/2026-12-31-meson-build-and-test/goal.md) stage is [closed](records/2026-12-31-meson-build-and-test/summary.md) and merged into `main` with K3 hardware execution unverified. The earlier [VFS read page cache](records/2026-12-30-vfs-read-page-cache/goal.md) stage is merged into `main`.

## Recent closed stage changes

- VFS mmap page cache: `MapRequest`/`MapTicket`/`MappedFrame`/revoke acks connect VFS cache generations, Task `AddressSpace` slots and borrowed physical-only PTEs. `do_load_page_fault` lazily installs cache frames; close/fork/partial-unmap/remap/teardown and copy paths preserve mappings; write/truncate/namespace mutations revoke aliases; pressure reclaim revokes clean mapped victims in 32-ticket fallible batches with FIFO capacity waiters; failure paths terminate only the faulting task and retry; VFS replacement rejects active mapping work with `EBUSY` while quiescent replacement still works. Folded fixes resolved the `namespace_mutation` nested-lock deadlock, active-state replacement gating, and local-hart exclusion from remote fences. Verified full QEMU (51 tests), build tests (24), and Cargo locks (7 workspaces).
- Parallel Cargo builds: unified `src/Cargo.toml` workspace and canonical `src/Cargo.lock`, removed nested domain/domain-lib workspaces and locks (with targeted `.bak` restore backups), grouped ordinary QEMU/K3 domain packages into single Cargo invocations per configuration, kept trace/crash/K3-write variants in separate target dirs, switched `cargo_adapter.py` to per-target-directory locks and no forced single-job mode, and verified fresh/warm/incremental builds plus the QEMU regression suite.
- Frame-backed page cache: fallible frame allocation with explicit `pa`/`kva`, VFS-owned 4 KiB frame payloads, generation-scoped pins and retired pages, bounded frame budget with LRU victim indexing, `O(log N + K)` range invalidation, incremental stats snapshots, sleeping single-flight waiters, kernel pending-wakeup fix, and deterministic trace hooks/QEMU regressions.
- Meson/pytest stage: pinned tools and Cargo adapter, QEMU/K3 Meson image graph, behavior-categorized QEMU pytest suite, board-test migration and cleanup; its summary, test mapping documentation, index, and memory were updated at closeout.

## Verified behavior

- `pytest tests/qemu -q --build-dir build`: `51 passed in 166.60s`, including all 38 page-cache tests, SMP 1/2/4/8, storage, domains, block crash, boot, hello and llama2 (optional model assets present, no skip). Mapped sharing/lifecycle parameterize 1/2/4/8 harts; pressure/alias replacement scenarios run on SMP 2.
- `pytest tests/qemu/page_cache --collect-only -q`: 38 tests collected.
- `pytest tests/build -q`: `24 passed in 4.94s`.
- `scripts/check-cargo-locks.sh`: `Verified 7 Cargo workspaces.`
- Mapped pressure stats stay at or below `resident_pages=256`; forward/ reverse passes observe `misses` rising `918 -> 1446`, `evictions` rising `398 -> 662`, `failed=0`, and at least 784 fills over 520 mapped pages.
- Failure recovery log shows `PAGE_FAULT_FAIL error=EIO` and `PAGE_FAULT_FAIL error=ENOMEM` for child faults followed by successful parent retry reads.
- Prior build-stage measurements remain recorded in [its summary](records/2026-12-31-parallel-cargo-build/summary.md).

## Known limitations and follow-up work

- Mapping/page-cache trace currently reports page-index fill/hit/reject and stats counters, not explicit frame IDs, generations, ticket revocations, fence acknowledgments or frame reuse events. Alias reclaim and sharing protocol internals are verified by behavior plus code review.
- Several acceptance subchecks are partial/unverified separately in guest scenarios: explicit cross-hart-affinity pinning, pending acquire vs unmap/VA-reuse race, in-flight VFS replacement during loading, concurrent cold mapped-fault failure/waiters, and explicit mapping/retired baseline counts after exec/teardown. See the [stage summary](records/2026-12-31-vfs-mmap-page-cache/summary.md).
- Mapping-capacity waiters use FIFO queue reservation with `yield_now` retry; a blocking sleep waiter for mapping admission remains a future optimization. Asynchronous task kill/cancel while parked in a VFS waiter and page-cache task-ID reuse discrimination remain prior follow-up work.
- Unsatisfiable mapping faults terminate the faulting task with exit status 139; replaceable signal delivery (`SIGSEGV`/`SIGBUS`) remains future work.
- Optional llama2 model files are untracked local assets in `src/user/capps/models`; the test skips when absent. K3 board/ostool hardware was unavailable, so representative K3 builds/collection remain verified but real board execution and full K3 hart/PCIe/storage validation remain unverified.
- The six excluded host GUI user applications remain independent Cargo workspaces/lockfiles by design. `MADV_DONTNEED`/`MADV_WILLNEED`, prefetch, separate fixed/active frame pools, swap, policy-directed eviction, copy-on-write, writable file sharing and writeback remain out of scope.

## Next stage and long-term direction

The active pressure-aware page cache stage lets mapped file pages use spare physical memory beyond the 256-page active read quota, reclaim them through a sleepable worker, and use reserve-aware allocation for ordinary single-frame demand. The long-term framework collects read and file-fault events in the kernel, publishes access patterns to a customizable user-space policy runtime, routes by file path, and accepts prefetch and eviction recommendations. The first application is reducing embedded small-LLM weight-loading latency. eBPF is a later event-collection option. Swap and LLM KV-cache management are outside this disk file-cache project.
