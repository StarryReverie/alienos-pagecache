# Stage design — Parallel Cargo builds

[Stage goal](goal.md)

## Overview

The build system currently serializes Cargo work at three levels:

- every Meson Cargo custom target passes the same global `--lock-file`, so `build-system/cargo_adapter.py` holds one exclusive lock across all Cargo invocations;
- the adapter sets `CARGO_BUILD_JOBS=1` unless the caller overrides it, forcing single-job compilation inside each Cargo process;
- all ordinary domain builds are separate Cargo workspaces sharing one target directory, and Cargo excludes concurrent Cargo processes from the same target directory.

The stage removes the artificial serialization and makes the domain build graph a single Cargo workspace under `src/Cargo.toml`. One Cargo invocation per platform/feature configuration builds all required domain packages, letting Cargo's own scheduler parallelize package and dependency compilation. Trace/crash/write feature variants remain separate invocations with separate target directories to avoid cross-feature contamination.

## Workspace layout and manifest migration

Keep `src/Cargo.toml` as the canonical workspace root. Add the existing domain ecosystem members:

- `domain-lib/*` (all domain libraries currently under the nested `src/domain-lib` workspace)
- `domains/domain` (the domain CLI/template package)
- `domains/common_lib/*` (shared domain helper crates)
- `domains/common/*/*`, `domains/fs/*/*`, `domains/drivers/*/*` (each actual domain crate and its `g*` wrapper)

The existing main workspace members for kernel, user, base, tools, and rvfs remain. The six host GUI apps already listed in `exclude` stay excluded with their own workspaces/lockfiles because they have heavy host UI dependencies and are not part of the image build. Package names across all included crates have no duplicates, so there is no name collision in the unified workspace.

Delete the live nested workspace manifests and lockfiles after backing them up:

- `src/domain-lib/Cargo.toml`, `src/domain-lib/Cargo.lock`
- `src/domains/Cargo.toml`, `src/domains/Cargo.lock`
- the 36 `src/domains/<tree>/<name>/Cargo.toml` workspace manifests and matching `Cargo.lock` files

Every original `Cargo.toml` and `Cargo.lock` under `src` is copied in place to the same path with a `.bak` suffix (188 manifests and 45 lockfiles in total). These `.bak` files are intentional restore artifacts requested by the project author, not stale live manifests; `scripts/check-cargo-locks.sh` and the workspace member globs must ignore them. The restore command is documented in `tests/README.md` or the relevant build documentation (for example, copy the selected `.bak` files back over their original paths before restoring old build scripts).

`src/domains/domain/template/Cargo.toml` currently generates a nested `[workspace]` for a new domain. Update the template and `src/domains/domain/src/subcommand/new.rs` so new packages are created under the unified workspace roots and no nested workspace manifest is generated. Update `src/domains/domain/src/subcommand/build.rs` so building a domain uses package selection/`--locked` from the unified workspace; the existing package and `g*` manifest paths remain valid path packages.

## Lockfile migration

Use `src/Cargo.lock` as the base lockfile and let Cargo add the missing domain/domain-lib packages without unnecessarily upgrading existing dependency versions. Review the merged lockfile for version/source changes, commit `src/Cargo.lock`, and keep all builds `--locked`. The six excluded GUI lockfiles remain tracked. `scripts/check-cargo-locks.sh` discovers workspace roots through `cargo locate-project --workspace`; after migration it should verify 7 workspaces (main plus six excluded GUI apps), and the script must skip template and `.bak` files.

## Meson grouped Cargo targets

Refactor `meson.build`'s `cargo_specs` so ordinary domain packages are selected in grouped invocations rather than one custom target per domain:

- QEMU ordinary domains: one Cargo invocation with all normal `g*` packages, producing all `qemu_domain_normal_g*` outputs and exporting each artifact to its existing build-root path. The QEMU initramfs and FAT disk manifests depend on this group target.
- QEMU trace variant: one separate invocation for `gvfs` with `vfs/page-cache-trace` and its own target dir, producing `qemu_domain_trace_gvfs`.
- QEMU crash variant: one separate invocation for `gvirtio_mmio_block` with the crash feature and its own target dir, producing `qemu_domain_crash_gvirtio_mmio_block`.
- K3 shell ordinary domains: one invocation for the required K3 init/loopback `g*` packages, producing `k3_domain_shell_g*` outputs; the K3 write variant for `gk3_sd` remains a separate invocation/target directory with the `write` feature.

The grouped custom target uses the existing `cargo_adapter.py` multi-export capability (`--export NAME=DEST` repeated) and the same output paths consumed by `build-system/package.py`. Meson dependency maps can point each expected domain artifact/name to the group target so initramfs, disk, and K3 packaging keep their existing source lists. The target directory remains keyed by platform/log/feature configuration; distinct configurations can build concurrently.

`cargo_adapter.py` changes:

- remove the global `--lock-file build/cargo-adapter.lock` plumbing from `meson.build`; when no explicit lock path is supplied, derive a lock file next to the target directory (outside the directory so external-input reset cannot delete a held inode);
- do not default `CARGO_BUILD_JOBS=1`; respect an existing `CARGO_BUILD_JOBS` override and otherwise leave Cargo's default parallelism;
- retain trace-log flocking, input snapshot/reset semantics, atomic exports, mtime preservation, and failed-export preservation.

## Failure paths and constraints

- If a `.bak` file is accidentally picked up as a workspace manifest by globs/scripts, `cargo metadata`/lock checks fail; patterns and scripts explicitly exclude `*.bak`.
- Lockfile merging must not silently update existing crate versions. If resolution requires a conflict choice, document the affected package and verify affected builds/tests.
- Building multiple packages in one Cargo invocation can unify dependency features across selected packages. Normal domain packages are audited for feature compatibility; trace, crash, and K3 write variants remain separate invocations/target dirs. Any incompatible normal feature combination must be split into a small number of feature-compatible groups rather than reintroducing per-domain targets.
- Different target configurations must not share a target directory. Per-target-directory locking serializes any accidental sharing while allowing independent configurations to run in parallel.
- Removing target-directory locks globally would risk concurrent artifact/input-reset races; the per-target lock remains mandatory even though the global lock is removed.
- K3 board hardware and optional model assets remain environment-dependent; build graph and QEMU behavior are the mandatory checks, with K3 representative builds as the available cross-platform verification.

## Verification plan

Follow the [testing rule](../../rules/testing.md), [maintenance rule](../../rules/maintenance.md), and [alienos-design rule](../../rules/alienos-design.md) where applicable.

Checks:

- Manifests/locks: `cargo metadata --locked --format-version 1 --manifest-path src/Cargo.toml`; `scripts/check-cargo-locks.sh` reports the expected 7 workspaces; verify `.bak` copies match the original pre-migration files from the backup archive.
- Meson graph: fresh `meson setup <build>` and `meson introspect --targets`/`image-manifest.json`; `tests/build/test_meson_graph.py`, `test_package.py`, `test_domains.py`, `test_cargo_adapter.py` (including multi-export/per-target concurrency coverage), `test_k3_harness.py`.
- Image builds: build representative targets (`qemu-smp-2`, `qemu-trace-smp-2`, `qemu-crash-smp-2`, optional `qemu-models-smp-2`, `k3-diag-smp-1`, `k3-shell-smp-1`, `k3-shell-write-smp-1`) and compare output paths/artifacts.
- Incremental behavior: unchanged build avoids compilation/image packaging; touching one domain source rebuilds only that package and preserves unchanged export mtimes; touching a shared `domain-lib` source rebuilds affected packages.
- Regression: run full available QEMU pytest suite with a fresh build dir (page-cache, SMP, storage, domains, block, boot, apps/hello, optional llama2) and collect `tests/k3` without requiring hardware. Record commands/targets/results in the closeout summary.
- Generator: run the domain template/`domain` path or its focused test to verify a new package can be created and checked with the unified workspace (`--locked`), without creating a nested workspace.

## Significant design revisions

- 2026-12-31: Initial design chose a single existing `src/Cargo.toml` workspace for the kernel/domain ecosystem, removed nested domain/domain-lib workspaces and locks after in-repo `.bak` preservation, grouped ordinary domain Cargo invocations by configuration, and retained separate target dirs/locks for feature variants and concurrent configurations. Reason: permanent parallelism without per-domain dependency duplication or global serialization. Impact: lockfile/workspace migration, Meson/adapter refactor, and build/test documentation updates are part of this stage.
