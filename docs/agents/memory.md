# Current memory

Last updated on 2026-12-31.

## Active stage

The [parallel Cargo builds](records/2026-12-31-parallel-cargo-build/goal.md) stage is active with a defined [design](records/2026-12-31-parallel-cargo-build/design.md). It consolidates the kernel/domain ecosystem into the existing `src/Cargo.toml` workspace, preserves original manifests/locks as in-repo `.bak` files, groups domain Cargo invocations by configuration, and removes global adapter serialization while keeping per-target-directory synchronization. The six excluded host GUI workspaces remain separate.

The previous [frame-backed VFS page cache](records/2026-12-31-frame-backed-page-cache/goal.md) stage is [closed (partial)](records/2026-12-31-frame-backed-page-cache/summary.md) and merged into `main`; asynchronous parked-waiter cancellation and task-id reuse remain follow-up.

The previous [Meson builds and pytest integration tests](records/2026-12-31-meson-build-and-test/goal.md) stage is [closed](records/2026-12-31-meson-build-and-test/summary.md) and merged into `main` with K3 hardware execution unverified; the stage branch and earlier merged branches were removed. The earlier [VFS read page cache](records/2026-12-30-vfs-read-page-cache/goal.md) stage is merged into `main`.

## Recent closed stage changes

- Frame-backed page cache: fallible frame allocation with explicit `pa`/`kva`, VFS-owned 4 KiB frame payloads, generation-scoped pins and retired pages, bounded frame budget with LRU victim indexing, `O(log N + K)` range invalidation, incremental stats snapshots, sleeping single-flight waiters, kernel pending-wakeup fix, and deterministic trace hooks/QEMU regressions.
- Meson/pytest stage: pinned tools and Cargo adapter, QEMU/K3 Meson image graph, behavior-categorized QEMU pytest suite, board-test migration and cleanup; its summary, test mapping documentation, index, and memory were updated at closeout.

## Verified behavior

- `pytest tests/qemu/page_cache -q --build-dir build`: 20 tests passed, including frame-backed cache basic/offset/reuse/mutation/large-read/pressure, fail-I/O/fail-allocation/frame-allocation waiter retry, mutation race, namespace/identity, retired lifetime, stats counters, capacity fallback, wake-before-wait, and waiter SMP 1/2/4/8 coverage.
- `pytest tests/qemu/smp tests/qemu/storage tests/qemu/domains tests/qemu/block tests/qemu/boot tests/qemu/apps/test_hello_runtime.py -q --build-dir build --no-build`: 12 tests passed; `ninja -C build qemu-smp-2` non-trace build succeeded.
- `pytest tests/build -q`: 22 tests passed; `scripts/check-cargo-locks.sh` verified 45 Cargo workspaces; Cargo adapter uses `cargo build --locked`.
- QEMU Meson build verified all configured image variants; unchanged build performs no compilation/image packaging, byte-identical exports preserve timestamps, and the trace matrix reuses per-hart kernels and trace initramfs.
- K3 Meson representative builds succeeded for `k3-diag-smp-1`, `k3-shell-smp-1`, and `k3-shell-write-smp-1`; FIT entry is `0x102200000`; K3 board scenarios remain collected/fixture-tested but hardware-unexecuted.

## Known limitations and follow-up work

- Asynchronous task kill/cancel while a waiter is parked in the page cache is not guest-verifiable because no such kernel path exists; pending-wakeup state is keyed by task id without reuse generation. Both remain explicit follow-up items.
- Optional llama2 model files are untracked external assets; the test skips when absent. They were downloaded locally with `scripts/download-models.sh`, Meson was reconfigured, and `pytest tests/qemu/apps/test_llama2_model_load.py -q --build-dir build` passed on 2026-12-31.
- K3 board/ostool hardware was unavailable; full K3 hart matrix builds, PCIe option builds, and NVMe hardware validation remain unverified.
- The frame-backed stage deferred file-backed `mmap`/PTE integration, rmap/revocation/TLB shootdown, fixed/active page pools, mapped-page pressure reclaim, `MADV_DONTNEED`/`MADV_WILLNEED`, prefetch, `/proc/pagecache`, full namespace target invalidation, VFS replacement fencing, offset gates, and atomic `O_APPEND`.
- Build-system parallelization was deferred by the author during the page-cache stage; no build-parallelism change is claimed.
- Old QEMU and K3 shell/Python entry points remain retired; `tests/support/pty.py` and `tests/support/ostool.py` remain as focused transport helpers. Proactive stale cleanup follows the [documentation](rules/documentation.md) and [maintenance](rules/maintenance.md) rules.

## Next stage and long-term direction

The next planned stage connects read-only file-backed `mmap(MAP_PRIVATE, PROT_READ)` faults to the VFS cache frames, with mapping lifetime, rmap, revocation, and TLB invalidation rules. A later stage will separate fixed and active page-cache pools and define capacity/reclaim behavior for mapped pages.

The long-term framework collects read and file-fault events in the kernel, publishes access patterns to a customizable user-space policy runtime, routes by file path, and accepts prefetch and eviction recommendations. The first application is reducing embedded small-LLM weight-loading latency. eBPF is a later event-collection option. Swap and LLM KV-cache management are outside this disk file-cache project.
