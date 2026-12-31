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

The affected original Cargo files were copied in place with a `.bak` suffix: the 39 nested workspace manifests removed from service plus the modified root `src/Cargo.toml` (40 manifest backups), and the 38 nested workspace lockfiles removed from service plus the modified root `src/Cargo.lock` (39 lockfile backups). Unchanged package manifests and excluded GUI lockfiles were not duplicated. The workspace-management commit removes the nested live workspace manifests/locks while retaining these `.bak` copies. These `.bak` files are intentional restore artifacts requested by the project author, not stale live manifests; `scripts/check-cargo-locks.sh` and the workspace member globs ignore them. The restore command is documented in [tests/README.md](../../../../tests/README.md).

`src/domains/domain/template/Cargo.toml` previously generated a nested `[workspace]` for a new domain. The generated workspace manifest was removed, and `src/domains/domain/src/subcommand/new.rs` now creates only the actual and `g*` package directories; the unified workspace globs discover new packages under the domain trees. The `domain` CLI `build` path continues to invoke Cargo with the package manifest path and `--locked`; Cargo resolves the manifest to the root `src/Cargo.toml` workspace and root lockfile. `src/domains/.cargo/config.toml` now passes the linker script relative to the new workspace root as `-Tdomains/domain.ld` instead of the old per-domain-level `../../domain.ld`.

## Lockfile migration

The final `src/Cargo.lock` was built by seeding the union of package entries from the pre-migration root, domain-lib, domains-root, and 36 domain lockfiles (excluding the six GUI locks), then letting `cargo metadata --offline` normalize dependency lists. Every package id in the new lock exists in an old lock, and every version in the old root lock is preserved; the lockfile grew from 424 to 537 packages by adding the domain/domain-lib dependencies. All builds remain `--locked`. The six excluded GUI lockfiles remain tracked. `scripts/check-cargo-locks.sh` discovered and verified 7 workspaces (main plus six excluded GUI apps).

## Meson grouped Cargo targets

Refactor `meson.build`'s `cargo_specs` so ordinary domain packages are selected in grouped invocations rather than one custom target per domain:

- QEMU ordinary domains: one Cargo invocation with all normal `g*` packages, producing all `qemu_domain_normal_g*` outputs and exporting each artifact to its existing build-root path. The QEMU initramfs and FAT disk manifests depend on this group target.
- QEMU trace variant: one separate invocation for `gvfs` with `vfs/page-cache-trace` and its own target dir, producing `qemu_domain_trace_gvfs`.
- QEMU crash variant: one separate invocation for `gvirtio_mmio_block` with the crash feature and its own target dir, producing `qemu_domain_crash_gvirtio_mmio_block`.
- K3 shell ordinary domains: one invocation for the required K3 init/loopback `g*` packages, producing `k3_domain_shell_g*` outputs; the K3 write variant for `gk3_sd` remains a separate invocation/target directory with the `write` feature.

Target selection uses repeated `-p g<name>` arguments in one Cargo invocation per configuration (`qemu_domains_normal`, `qemu_domains_trace`-style feature variant, crash variant, `k3_domains_shell`, K3 write variant). The grouped custom target uses the existing `cargo_adapter.py` multi-export capability (`--export NAME=DEST` repeated) and the same output paths consumed by `build-system/package.py`. Meson dependency alias entries map each expected per-domain target name (`qemu_domain_normal_g*`/`k3_domain_shell_g*`) to its group custom target so initramfs, disk, and K3 packaging keep their existing source lists. The target directory remains keyed by platform/log/feature configuration; distinct configurations build concurrently.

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

## Verification results and constraints

Follow the [testing rule](../../rules/testing.md), [maintenance rule](../../rules/maintenance.md), and [alienos-design rule](../../rules/alienos-design.md) where applicable.

Checks completed (details in [summary.md](summary.md)):

- Manifests/locks: `cargo metadata --locked --format-version 1 --manifest-path src/Cargo.toml`; `scripts/check-cargo-locks.sh` verified 7 workspaces; lock merge audit confirmed every new package came from old locks and old root versions were preserved; the retained root/removed-workspace backup set is 40 manifests and 39 lockfiles.
- Meson graph: fresh `meson setup` and introspect verify grouped targets `qemu_domains_normal`, `qemu_domain_trace_gvfs`, `qemu_domain_crash_gvirtio_mmio_block`, `k3_domains_shell`, and `k3_domain_shell_write_gk3_sd`; the old per-domain normal target is absent. `tests/build` passed 24 tests including per-target-directory concurrency and shared-target serialization.
- Image builds: fresh build directory built all QEMU image variants needed by the 33-test QEMU suite; representative K3 `k3-diag-smp-1`, `k3-shell-smp-1`, and `k3-shell-write-smp-1` built successfully.
- Incremental behavior: unchanged compile of all QEMU targets took 1.09s with 36 fresh domain artifacts and no rebuilds; touching `null` rebuilt only `null`/`gnull` in the normal domain group with unchanged exports preserving mtimes; touching shared `io` rebuilt affected packages across configuration groups while exports remained byte-identical.
- Regression: full available QEMU pytest suite passed 33 tests in a fresh build directory (including page-cache suite, SMP 1/2/4/8, storage, domains, block, boot, hello, and llama2 with optional models present). K3 board execution remains hardware-dependent and unverified.
- Generator: running the built `domain new` CLI created a package pair under `src/domains/common/` that `cargo metadata --locked` recognized without a nested workspace; `domain build -n null` built `gnull` through the unified workspace. Temporary generated files were removed and the lock restored.

## Significant design revisions

- 2026-12-31: Initial design chose a single existing `src/Cargo.toml` workspace for the kernel/domain ecosystem, removed nested domain/domain-lib workspaces and locks after in-repo `.bak` preservation, grouped ordinary domain Cargo invocations by configuration, and retained separate target dirs/locks for feature variants and concurrent configurations. Reason: permanent parallelism without per-domain dependency duplication or global serialization. Impact: lockfile/workspace migration, Meson/adapter refactor, and build/test documentation updates are part of this stage.
- 2026-12-31: Final closeout recorded the lockfile union-seeding method, the workspace-root-relative linker script change in `src/domains/.cargo/config.toml`, the removal of the template nested workspace manifest in favor of unified workspace discovery, the measured cold/warm/incremental results, and the 26-test build suite plus 33-test QEMU regression result. Reason: design must describe the implemented build graph rather than the pre-migration plan.
