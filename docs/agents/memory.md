# Current memory

Last updated on 2026-12-31.

## Active stage

The [frame-backed VFS page cache](records/2026-12-31-frame-backed-page-cache/goal.md) stage is active with a defined [design](records/2026-12-31-frame-backed-page-cache/design.md). It replaces heap page payloads with VFS-owned physical frames, adds generation-scoped pins/retired lifetime, bounded frame accounting, and a corrected kernel wait/wakeup primitive. File mappings remain out of scope; capacity waiting and fixed/active cache pools are deferred.

The previous [Meson builds and pytest integration tests](records/2026-12-31-meson-build-and-test/goal.md) stage is [closed](records/2026-12-31-meson-build-and-test/summary.md) and merged into `main` with K3 hardware execution unverified; the stage branch and earlier merged branches were removed. The earlier [VFS read page cache](records/2026-12-30-vfs-read-page-cache/goal.md) stage is merged into `main`.

## Recent closed stage changes

- Stage goal/design records the Meson/pytest goal, detailed design, and test-organization revision.
- Tools and Cargo adapter add pinned Meson/Ninja/pytest tools and the Cargo adapter/domain resolver.
- QEMU Meson commit adds the QEMU image graph, packaging helpers, and image manifest.
- QEMU pytest commit migrates integration tests to behavior-categorized pytest cases and splits guest test modes.
- K3 Meson commit adds K3 targets and per-configuration embedded initramfs handling.
- K3 pytest commit migrates board tests to pytest and adds board lock/retry/cleanup/SD-write gating.
- Final `docs(build)` closeout commit adds the summary, test mapping documentation, index, and this memory.

## Verified behavior

- `tests/build`: 22 tests passed, covering domain resolution, Cargo adapter freshness/atomic export/input reset, packaging determinism/entries, Meson graph configuration, and K3 board fixture logic.
- QEMU full pytest suite: 26 tests passed with `/tmp/meson-stage2` build directory, including SMP 1/2/4/8, boot, storage, domains, block crash/swap, 13 page-cache behavior cases, hello, and llama2.
- `pytest --collect-only tests/`: 47 tests collected across `tests/qemu` and `tests/k3` without requiring build directory or hardware.
- QEMU Meson build verified for all image variants; unchanged build performs no compilation/image packaging (2.52s, zero rebuilt artifacts, no packaging); deleting a final image repackages only that image (2.59s); byte-identical exports preserve timestamps; kernel linker content change resets the kernel target directory and rebuilds it.
- K3 Meson builds succeeded for `k3-diag-smp-1`, `k3-shell-smp-1`, and `k3-shell-write-smp-1`; FIT entry is `0x102200000`; shell and shell-write initramfs hashes differ and each kernel embeds its own archive path.
- `scripts/check-cargo-locks.sh` verified 45 Cargo workspaces; Cargo adapter uses `cargo build --locked`.
- FAT and initramfs packaging helpers produce deterministic bytes for identical inputs (verified hashes).

## Known limitations and follow-up work

- No K3 board/ostool hardware was available; all K3 board scenarios are collected and fixture/harness-tested, but real board execution, full K3 hart matrix builds, PCIe option builds, and NVMe hardware validation remain unverified.
- Optional llama2 model files are untracked external assets; the test skips when absent and passed locally when present.
- Full clean-build byte reproducibility across two complete independent build directories was not measured; packaging helper determinism and selected incremental measurements were verified.
- Old QEMU and K3 shell/Python entry points are retired; `src/Makefile` and the obsolete helper Makefiles under `src/user/{apps,capps,musl}/` were removed, and the model README now documents the Meson model disk (`qemu-models-smp-2`). `tests/support/pty.py` and `tests/support/ostool.py` remain as focused transport helpers. Proactive stale cleanup is recorded in the [documentation](rules/documentation.md) and [maintenance](rules/maintenance.md) rules.
- The VFS page-cache stage's deferred items remain: sleeping waiter queue, full FAT FsDomain replacement fencing (unsupported by TCB), full open-unlinked/atomic replace semantics, and external llama2 model assets.

## Next stage and long-term direction

After the frame-backed page cache, the next planned stage connects read-only file-backed `mmap(MAP_PRIVATE, PROT_READ)` faults to the VFS cache frames, with mapping lifetime, rmap, revocation, and TLB invalidation rules. A later stage will separate fixed and active page-cache pools and define capacity/reclaim behavior for mapped pages.

The long-term framework collects read and file-fault events in the kernel, publishes access patterns to a customizable user-space policy runtime, routes by file path, and accepts prefetch and eviction recommendations. The first application is reducing embedded small-LLM weight-loading latency. eBPF is a later event-collection option. Swap and LLM KV-cache management are outside this disk file-cache project.
