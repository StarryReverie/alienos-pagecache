# Parallel Cargo builds closeout

[Stage goal](goal.md) · [Design](design.md)

Closed on 2026-12-31 with the unified `src/Cargo.toml` workspace, canonical `src/Cargo.lock`, grouped Meson domain builds, per-target-directory adapter locking, and full available QEMU regression verified. K3 representative image builds passed; physical K3 board execution remains hardware-unavailable and unverified. The six excluded host GUI applications intentionally remain separate Cargo workspaces/lockfiles.

## Acceptance results and evidence

| Criterion | Check and observed result |
|---|---|
| Unified `src/Cargo.toml` workspace includes kernel/domain-lib/domains/rvfs/user/base/tools packages; nested workspace manifests/locks removed; originals backed up; excluded GUI unchanged | Passed. `src/Cargo.toml` includes `domain-lib/*`, `domains/domain`, `domains/common_lib/*`, `domains/common/*/*`, `domains/fs/*/*`, and `domains/drivers/*/*`. Removed 39 live nested workspace manifests and 38 nested lockfiles from `src/domain-lib`/`src/domains`/template; 40 root/deleted-workspace manifest backups and 39 lock backups remain in place as `.bak` (unnecessary unchanged package/GUI backups were removed). Six excluded GUI apps remain separate. |
| Single `src/Cargo.lock`, `--locked`, reviewed dependency versions, 7 workspaces verified | Passed. Lock was seeded with the union of old root/domain-lib/domains/domain lock entries, then normalized with `cargo metadata --offline`; audit confirmed every package id in the new lock exists in an old lock and every old root version is preserved (424 -> 537 packages). `scripts/check-cargo-locks.sh`: `Verified 7 Cargo workspaces.` |
| `cargo metadata --locked --format-version 1` succeeds and enumerates unified packages | Passed. `cargo metadata --locked --no-deps --format-version 1 --manifest-path src/Cargo.toml` succeeded with workspace root `src`, 140 workspace packages before temporary generator test, including `kernel`, `domain`, `basic`, `vfs`, `gvfs`, `task`, `gtask`, `fatfs`; no nested workspace boundary errors. |
| Normal QEMU/K3 domains grouped into one Cargo invocation per configuration; trace/crash/write variants separate target dirs | Passed. Meson target `qemu_domains_normal` builds all 36 normal `g*` packages in one Cargo call; `qemu_domain_trace_gvfs` uses `vfs/page-cache-trace`, `qemu_domain_crash_gvirtio_mmio_block` uses `crash`, `k3_domains_shell` builds K3 init+loopback packages, and `k3_domain_shell_write_gk3_sd` uses `write`, each with distinct target directories. Trace, crash, and K3 write builds succeeded. |
| Distinct target dirs build concurrently without global lock; same target dir still serialized; input reset/atomic export preserved; no forced `CARGO_BUILD_JOBS=1` | Passed. `cargo_adapter.py` derives a lock path next to each target dir when no explicit lock is supplied, no longer sets `CARGO_BUILD_JOBS`, and still uses trace-log flock, external-input reset, atomic export, and mtime preservation. `tests/build/test_cargo_adapter.py` verifies distinct target dirs finish in parallel, a shared target dir serializes, and external-input reset leaves the sibling lock usable. |
| Meson artifact names/output compatibility; all QEMU targets and representative K3 builds succeed | Passed. `tests/build/test_meson_graph.py` checks grouped target names and absence of old per-domain target. Fresh build dir built all QEMU targets needed by the 33-test suite (`qemu-smp-1/2/4/8`, `qemu-trace-smp-1/2/4/8`, `qemu-crash-smp-2`, `qemu-models-smp-2`). Representative K3 builds `k3-diag-smp-1`, `k3-shell-smp-1`, `k3-shell-write-smp-1` succeeded (`FIT` packaging completed). |
| Template/generator and `domain` CLI recognize unified workspace, use `--locked`, no nested workspace; docs record restore command | Passed. Template workspace manifest removed; `domain new` creates only package directories; generated `zzgen`/`gzzgen` were recognized by `cargo metadata --locked` (142 workspace packages temporarily), then removed and lock restored. `domain build -n null` built `gnull` with `--locked` through the unified workspace (11.70s). `tests/README.md` documents unified workspace and `.bak` restore commands. |
| Incremental behavior: unchanged no compile/package; one domain only affected package; shared domain-lib rebuilds affected; byte-identical exports preserve mtimes | Passed. In `/tmp/opencode/build-unified`: warm compile of all QEMU targets 1.09s with `fresh=36 rebuilt=0 exports=36 changed=0`; touching `src/domains/drivers/null/null/src/lib.rs` rebuilt only `null`/`gnull` in 2.05s (`exports=36 changed=0`); touching `src/domain-lib/io/src/frame.rs` rebuilt affected packages across target groups in 29.19s with `changed=0` (no repackaging needed). |
| `tests/build` passes updated build tests; `scripts/check-cargo-locks.sh` passes | Passed. `pytest tests/build -q`: `24 passed in 6.00s`, including grouped graph checks, adapter parallel/serialized target-dir tests, manifest expectations, and existing adapter/package/domain tests. `scripts/check-cargo-locks.sh` verified 7 workspaces. |
| Full available QEMU suite passes with unified workspace; K3 hardware recorded | Passed for QEMU; K3 hardware unverified. `pytest tests/qemu -q --build-dir /tmp/opencode/build-unified`: `33 passed in 163.88s`, including 20 page-cache tests, SMP 1/2/4/8, storage, domains, block, boot, hello, and llama2 with downloaded optional models. Fresh build dir first full-suite run built missing image targets (expected; only `qemu-trace-smp-2` was prebuilt in that directory); warm recompile afterward took 1.09s. K3 board execution was not attempted because no board/ostool hardware was available. |

## Measured results

- Fresh `meson setup /tmp/opencode/build-unified` + `meson compile -C /tmp/opencode/build-unified qemu-trace-smp-2`: `69.04s` cold build wall time (902% CPU; kernel and grouped domain Cargo invocation built concurrently alongside trace/guest targets).
- Warm compile of all 10 QEMU image targets (`qemu-smp-{1,2,4,8}`, `qemu-trace-smp-{1,2,4,8}`, `qemu-crash-smp-2`, `qemu-models-smp-2`): `1.089s`, `fresh=36 rebuilt=0 exports=36 changed=0`.
- Touch `src/domains/drivers/null/null/src/lib.rs`: `2.05s`; only `null` and `gnull` compiled; exports byte-identical (`changed=0`).
- Touch `src/domain-lib/io/src/frame.rs`: `29.185s`; affected shared-library dependents rebuilt; exports byte-identical (`changed=0`).
- `pytest tests/qemu -q --build-dir /tmp/opencode/build-unified`: `33 passed in 163.88s`.
- `pytest tests/build -q`: `24 passed in 6.00s`.
- `scripts/check-cargo-locks.sh`: `Verified 7 Cargo workspaces.`
- Fresh K3 representative build (`k3-diag-smp-1`, `k3-shell-smp-1`, `k3-shell-write-smp-1`): succeeded in `1:37.91`.
- `cargo build --locked --offline -p domain` and domain CLI `build -n null`: succeeded (`gnull` output produced); temporary generated `zzgen` was removed and root lock restored.

## Problems, causes, and resolutions

- Initial lock resolution attempted to add newer crates (e.g. `windows-link v0.101.0`, `hashbrown v0.17.2`) requiring edition 2024 / Rust 1.85, unsupported by the pinned Rust 1.84 nightly. Resolved by seeding `src/Cargo.lock` with the union of package entries from the pre-migration root/domain/domain-lib locks, excluding GUI locks, then letting Cargo normalize dependency lists offline. Audit confirmed zero new package ids outside old locks and no old root version changes.
- Domain linking failed after the workspace root moved from each domain parent to `src`: `.cargo/config.toml` still passed `-T../../domain.ld`. Updated `src/domains/.cargo/config.toml` to the workspace-root-relative `-Tdomains/domain.ld`; all domain and K3 builds then linked.
- Initial backup commit copied every `src/**/Cargo.toml` and `Cargo.lock` as `.bak` (233 files). Review removed 154 unnecessary copies of unchanged package manifests and excluded GUI locks; retained 79 backups for the 39 removed nested workspace manifests, 38 removed nested locks, and modified root manifest/lock. `cargo locate-project`/workspace globs and `scripts/check-cargo-locks.sh` ignore `.bak` paths.
- A temporary static test asserting backup counts and absence of nested workspace manifests was removed as non-behavioral and brittle; the build tests now focus on adapter locking/parallelism and Meson grouped-target behavior. Generator/restore verification is recorded here instead.
- Fresh build dir only prebuilt `qemu-trace-smp-2` before the full QEMU pytest command; pytest's session build step compiled the remaining image targets once (expected, not a cache miss). Warm verification confirmed 1.09s/no rebuild.

## Implementation symbols and paths

- Unified workspace/lock: `src/Cargo.toml`, `src/Cargo.lock`; backup files alongside removed workspace manifests/locks.
- Domain tooling config/template: `src/domains/.cargo/config.toml`, `src/domains/domain/src/subcommand/new.rs`; removed template workspace manifest.
- Meson graph: grouped specs/targets `qemu_domains_normal`, `qemu_domain_trace_gvfs`, `qemu_domain_crash_gvirtio_mmio_block`, `k3_domains_shell`, `k3_domain_shell_write_gk3_sd`; target alias map in `meson.build`.
- Adapter: `build-system/cargo_adapter.py` per-target lock (`<target_dir>.lock`), no forced single-job default, existing multi-export/atomic export/mtime preservation/trace trace-log locking.
- Build tests: `tests/build/test_meson_graph.py` grouped target assertions; `tests/build/test_cargo_adapter.py` distinct-target parallel/shared-target serialization and external-input lock checks.
- Documentation: `tests/README.md` unified workspace and `.bak` restore instructions; [goal](goal.md), [design](design.md), [records index](../README.md), and [current memory](../../memory.md).

## Open issues and follow-up work

- K3 board/ostool hardware remains unavailable; representative K3 builds and pytest collection pass, but real board boot/storage/PCIe/AI/IME execution is unverified.
- The six excluded host GUI applications remain independent workspaces/lockfiles by design; merging their host UI dependencies into the main workspace was out of scope.
- Optional llama2 model assets are untracked external files; they were present locally for this verification.
- No host unit tests for VFS/domain runtime behavior changed in this build-only stage; existing QEMU integration coverage remains the runtime acceptance baseline.
