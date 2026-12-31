# Current memory

Last updated on 2026-12-31.

## Active stage

The [VFS mmap page cache](records/2026-12-31-vfs-mmap-page-cache/goal.md) stage is in design review on `vfs-mmap-page-cache`. Review the [mapping and reclaim protocol](records/2026-12-31-vfs-mmap-page-cache/design.md) before implementation.

The [parallel Cargo builds](records/2026-12-31-parallel-cargo-build/goal.md) stage is [closed](records/2026-12-31-parallel-cargo-build/summary.md) and merged into `main`. It unified the kernel/domain ecosystem into `src/Cargo.toml`/`src/Cargo.lock`, grouped domain builds per configuration, removed the global Cargo adapter lock in favor of per-target-directory locking, and verified fresh/warm/incremental builds plus the full available QEMU suite.

The previous [frame-backed VFS page cache](records/2026-12-31-frame-backed-page-cache/goal.md) stage is [closed (partial)](records/2026-12-31-frame-backed-page-cache/summary.md) and merged into `main`; asynchronous parked-waiter cancellation and task-id reuse remain follow-up.

The previous [Meson builds and pytest integration tests](records/2026-12-31-meson-build-and-test/goal.md) stage is [closed](records/2026-12-31-meson-build-and-test/summary.md) and merged into `main` with K3 hardware execution unverified; the stage branch and earlier merged branches were removed. The earlier [VFS read page cache](records/2026-12-30-vfs-read-page-cache/goal.md) stage is merged into `main`.

## Recent closed stage changes

- Parallel Cargo builds: unified `src/Cargo.toml` workspace and canonical `src/Cargo.lock`, removed nested domain/domain-lib workspaces and locks (with 79 targeted `.bak` restore backups), grouped ordinary QEMU/K3 domain packages into single Cargo invocations per configuration, kept trace/crash/K3-write variants in separate target dirs, switched `cargo_adapter.py` to per-target-directory locks and no forced single-job mode, and verified fresh/warm/incremental builds plus the QEMU regression suite.
- Frame-backed page cache: fallible frame allocation with explicit `pa`/`kva`, VFS-owned 4 KiB frame payloads, generation-scoped pins and retired pages, bounded frame budget with LRU victim indexing, `O(log N + K)` range invalidation, incremental stats snapshots, sleeping single-flight waiters, kernel pending-wakeup fix, and deterministic trace hooks/QEMU regressions.
- Meson/pytest stage: pinned tools and Cargo adapter, QEMU/K3 Meson image graph, behavior-categorized QEMU pytest suite, board-test migration and cleanup; its summary, test mapping documentation, index, and memory were updated at closeout.

## Verified behavior

- `pytest tests/qemu -q --build-dir /tmp/opencode/build-unified`: 33 tests passed in 163.88s on a fresh unified-workspace build directory, including 20 page-cache tests, SMP 1/2/4/8, storage, domains, block, boot, hello, and llama2 with downloaded optional models.
- Fresh `qemu-trace-smp-2` cold build: 69.04s wall time; warm compile of all 10 QEMU image targets: 1.09s with no rebuilds or changed exports. Touch of a single domain rebuilt only that package (`2.05s`); touch of `domain-lib/io` rebuilt affected dependents with byte-identical exports (`29.19s`).
- `pytest tests/build -q`: 24 tests passed, covering grouped Meson target graph, adapter per-target parallel and shared-target serialized behavior, input reset, atomic export/mtime preservation, packaging, domain manifest and K3 harness logic.
- `scripts/check-cargo-locks.sh`: `Verified 7 Cargo workspaces` (main unified workspace plus six excluded GUI apps); `cargo metadata --locked --manifest-path src/Cargo.toml` succeeded; merged `src/Cargo.lock` preserved old root versions and only added package versions present in old domain locks.
- Representative K3 builds `k3-diag-smp-1`, `k3-shell-smp-1`, `k3-shell-write-smp-1` succeeded in a fresh build (1:37.91); domain CLI `build -n null` built `gnull` through the unified workspace; generated temporary `zzgen` package was recognized by `cargo metadata --locked` and removed afterward.
- `pytest tests/qemu/page_cache -q --build-dir build`: 20 tests passed, including frame-backed cache basic/offset/reuse/mutation/large-read/pressure, fail-I/O/fail-allocation/frame-allocation waiter retry, mutation race, namespace/identity, retired lifetime, stats counters, capacity fallback, wake-before-wait, and waiter SMP 1/2/4/8 coverage.

## Known limitations and follow-up work

- Asynchronous task kill/cancel while a waiter is parked in the page cache is not guest-verifiable because no such kernel path exists; pending-wakeup state is keyed by task id without reuse generation. Both remain explicit follow-up items.
- Optional llama2 model files are untracked external assets; they are currently downloaded locally through `scripts/download-models.sh`, and the compatibility test passed on 2026-12-31. The test skips when absent.
- K3 board/ostool hardware was unavailable; representative K3 image builds and fixture logic pass, but real board execution, full K3 hart matrix builds, PCIe option builds, and NVMe hardware validation remain unverified.
- The six excluded host GUI user applications remain independent Cargo workspaces/lockfiles by design; merging their host UI dependency sets was out of scope.
- The frame-backed stage deferred file-backed `mmap`/PTE integration, rmap/revocation/TLB shootdown, fixed/active page pools, mapped-page pressure reclaim, `MADV_DONTNEED`/`MADV_WILLNEED`, prefetch, `/proc/pagecache`, full namespace target invalidation, VFS replacement fencing, offset gates, and atomic `O_APPEND`.
- Old QEMU and K3 shell/Python entry points remain retired; `tests/support/pty.py` and `tests/support/ostool.py` remain as focused transport helpers. Proactive stale cleanup follows the [documentation](rules/documentation.md) and [maintenance](rules/maintenance.md) rules.

## Next stage and long-term direction

The current stage targets the connection of read-only file-backed `mmap(MAP_PRIVATE, PROT_READ)` faults to the VFS cache frames, with mapping lifetime, rmap, revocation, and TLB invalidation rules. This stage must reclaim mapped frames under the existing shared budget: revoke all resident aliases, complete remote TLB invalidation, reuse the frame, and preserve the virtual region for refault. Separate capacity limits for fixed and active pools remain later work.

The long-term framework collects read and file-fault events in the kernel, publishes access patterns to a customizable user-space policy runtime, routes by file path, and accepts prefetch and eviction recommendations. The first application is reducing embedded small-LLM weight-loading latency. eBPF is a later event-collection option. Swap and LLM KV-cache management are outside this disk file-cache project.
