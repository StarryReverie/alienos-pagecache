# Stage goal — Parallel Cargo builds

## Stage name and start date

Stage name: `parallel-cargo-build`. Opened on 2026-12-31. Status: Closed; see [summary.md](summary.md).

## Background and related stages

The [Meson and pytest stage](../2026-12-31-meson-build-and-test/goal.md) established separate Cargo target directories per platform/configuration and a Cargo adapter, but every adapter invocation shares one global lock, the adapter forces `CARGO_BUILD_JOBS=1`, and the ordinary domain builds are separate Cargo workspaces sharing one target directory. As a result, Cargo serializes domain compilation and cannot use Cargo's native package-level parallelism or share dependency artifacts across domains within one invocation.

The intended permanent solution is one Cargo workspace for the kernel/domain ecosystem, with Cargo invoked once per platform/feature configuration so its own scheduler parallelizes compilation. The previous [frame-backed page cache](../2026-12-31-frame-backed-page-cache/goal.md) stage is closed and unrelated to build behavior except as a regression target.

## Expected outcome

Ordinary QEMU and K3 domain builds run in parallel under Cargo's native scheduler, share one workspace lockfile and dependency graph, and no longer serialize on a global adapter lock or a single shared target-directory lock between independent platform/feature configurations. Build behavior remains incremental and reproducible: unchanged builds do not recompile or repackage, single-domain changes rebuild only that package, and shared dependency changes rebuild affected packages.

The original per-workspace `Cargo.toml` and `Cargo.lock` files are preserved in place as `.bak` files in the repository so the previous workspace layout can be restored if needed.

## Scope and boundaries

In scope:

- Consolidate kernel, domain-lib, domains, rvfs, user, base, tools, and rvfs-ref packages into the existing `src/Cargo.toml` Cargo workspace.
- Remove the nested `src/domain-lib` and `src/domains` workspace manifests/lockfiles and the 36 per-domain workspace manifests/lockfiles; preserve their original contents as checked-in `.bak` files.
- Produce and commit one canonical `src/Cargo.lock` for the unified workspace; keep the six excluded host GUI user applications as separate workspaces with their existing lockfiles.
- Update the domain template/generator and `domain` CLI build path to create/build packages in the unified workspace.
- Refactor Meson Cargo targets to build all ordinary domains for a platform/configuration in one Cargo invocation per feature combination, with trace/crash/write feature variants in separate invocations and target directories.
- Replace the global Cargo adapter lock with target-directory-scoped synchronization and remove the forced single-job default.
- Add/update build-system tests and documentation for the unified workspace, grouped targets, lockfile verification, and parallel behavior.
- Verify QEMU/K3 build graphs, incremental behavior, and full QEMU integration regressions.

Out of scope:

- Changing runtime behavior, VFS/page-cache interfaces, kernel scheduler semantics, or guest test behavior.
- Merging the six excluded GUI host applications into the main workspace; they keep their own Cargo workspaces/locks because of their host UI dependency sets.
- Parallelizing C smoke builds or changing image packaging formats.
- Hardware K3 board execution; representative K3 image builds and graph checks remain covered as in the prior build stage.
- Reworking domain Cargo.toml dependency formatting into workspace dependencies unless required for resolution.

## Acceptance criteria

- [x] `src/Cargo.toml` is the single workspace for kernel/domain-lib/domains/rvfs/user/base/tools packages; `src/domain-lib/Cargo.toml/Cargo.lock`, `src/domains/Cargo.toml/Cargo.lock`, and all 36 per-domain workspace manifests/lockfiles are removed from their live locations, while their original contents are preserved as checked-in `*.bak` files. The six excluded GUI app workspaces remain unchanged.
- [x] `src/Cargo.lock` is the canonical lockfile for the unified workspace, all build/test invocations use `--locked`, and the lockfile diff is reviewed so existing dependency versions are not unintentionally upgraded. `scripts/check-cargo-locks.sh` succeeds and reports the expected workspace count (7: main workspace plus six excluded GUI apps).
- [x] `cargo metadata --locked --format-version 1 --manifest-path src/Cargo.toml` succeeds and enumerates the unified workspace packages; no duplicate package names or nested workspace boundary errors remain.
- [x] Normal QEMU/K3 domain builds are grouped into Cargo invocations that select all required packages for a configuration in one command, allowing Cargo to parallelize across packages/dependencies. Trace (`vfs/page-cache-trace`), crash, and K3 SD-write feature variants use separate Cargo invocations and distinct target directories so feature unification cannot contaminate normal builds.
- [x] Distinct target directories can build concurrently without the global `build/cargo-adapter.lock`; the adapter still serializes invocations that share one target directory and preserves external-input reset/atomic export behavior. `CARGO_BUILD_JOBS=1` is no longer forced.
- [x] Meson target graph preserves existing artifact names and image outputs so downstream packaging and test images remain compatible. The QEMU `qemu-smp-{1,2,4,8}` and `qemu-trace-smp-{1,2,4,8}`, `qemu-crash-smp-2`, optional `qemu-models-smp-2`, and representative K3 `k3-diag-smp-1`, `k3-shell-smp-1`, and `k3-shell-write-smp-1` image builds succeed.
- [x] Domain template/generator and `domain` CLI create/build a new domain package recognized by the unified workspace and use `--locked`; generated package manifests do not create nested workspace roots. Build/test documentation records the unified workspace and backup restoration command.
- [x] Incremental build checks pass: unchanged build performs no compilation or image packaging; modifying one domain source rebuilds only the affected package/artifact; modifying a shared `domain-lib` source rebuilds affected packages; byte-identical exports preserve mtimes.
- [x] `tests/build` passes all updated build-system tests, including grouped target graph checks, adapter export/per-target locking behavior, and manifest expectations. `scripts/check-cargo-locks.sh` passes.
- [x] `pytest tests/qemu -q --build-dir <fresh-build>` passes the full available QEMU suite (page-cache/scheduler/storage/domains/block/boot/apps including optional llama2 when models are present) using the unified workspace build. K3 hardware execution remains unverified if no board is available and is explicitly recorded.

## Changes to the goal

Initial goal recorded on 2026-12-31. Stage name changed from an implementation-specific workspace label to `parallel-cargo-build` so the stage record reflects the observable build-parallelism outcome; unified workspace is recorded as the implementation approach in [design.md](design.md).

2026-12-31: Stage closed with all acceptance criteria verified, representative K3 image builds passing, and physical K3 board execution remaining unverified due unavailable hardware; see [summary.md](summary.md).
