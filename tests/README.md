# Integration test layout

The integration tests use `tests/<platform>/<category>/test_<behavior>.py`.
Image targets describe build configuration (`qemu-smp-4`, `qemu-trace-smp-2`,
`qemu-trace-lowmem-smp-2`, `k3-shell-smp-16`); trace aliases exist for each
configured QEMU hart count and reuse the corresponding kernel artifact and
trace initramfs. The manifest also records each QEMU target's `memory_mb`;
`qemu-trace-lowmem-smp-2` uses a 256 MB profile and `qemu-trace-pressure-smp-2`
uses the same 256 MB profile with the larger `qemu_disk_pressure.img` FAT disk
for pressure testing. pytest
node names and files describe behavior.

## Cargo workspace

The kernel/domain ecosystem uses the workspace at `src/Cargo.toml` and the
single lockfile `src/Cargo.lock`; `scripts/check-cargo-locks.sh` verifies the
main workspace plus the six excluded host GUI application workspaces (7
workspaces total). Meson groups ordinary domain packages into one Cargo
invocation per platform/configuration, while trace, crash, and K3 SD-write
feature variants use separate target directories.

Pre-unification workspace manifests and lockfiles are preserved in place with
a `.bak` suffix for restoration (the removed nested workspaces plus the modified
root manifest/lock; unchanged package manifests are not duplicated). For
example, restore the root workspace files with:

```sh
cp src/Cargo.toml.bak src/Cargo.toml
cp src/Cargo.lock.bak src/Cargo.lock
```

Restore a nested domain workspace manifest and lockfile by copying the matching
`Cargo.toml.bak`/`Cargo.lock.bak` back over the original paths before restoring
the matching build graph from version control.

## Commands

```sh
meson setup build
meson compile -C build qemu-smp-2
pytest --collect-only tests/
pytest tests/build/
pytest tests/qemu/ -m default_suite --build-dir build
pytest tests/qemu/page_cache/test_pressure.py --build-dir build
pytest tests/k3/ --collect-only
pytest tests/k3/ -m default_suite --board BananaPi \
  --board-lock-id <physical-board-id> --board-reserved
```

Collection requires neither a build directory nor hardware. Device tests mark
their required image target with `@pytest.mark.image("...")`; the session
fixture builds all unique target names in one Meson invocation before any
device boots. `--no-build` skips Meson and requires existing outputs.

Options:

- `--build-dir PATH`: Meson build directory, default `build`.
- `--no-build`: reuse existing outputs without invoking Meson.
- `--log-dir PATH`: integration and board log directory, default
  `.logs/tests`.
- `--board NAME`: ostool board type, default `BOARD_TYPE` or `BananaPi`.
- `--board-lock-id ID`: physical board identity for the exclusive OS lock, or
  `BOARD_LOCK_ID`; required for K3 board runs.
- `--board-reserved`: acknowledge an exclusive board-service session or
  single-runner board reservation, or `BOARD_RESERVED=1`; required for K3
  board runs.
- `--k3-attempts N`: boot attempts before failing, default 3.
- `--allow-sd-write`: permit the K3 SD-write test to modify the physical card.

Markers:

- `image(target)`: named Meson image target required by the test.
- `default_suite`: legacy default coverage group.
- `page_cache_suite`: page-cache test directory coverage.
- `memory_suite`: physical memory pressure and frame accounting coverage.
- `compat`: C runtime and model compatibility group.
- `requires_models`: skips when optional model assets are absent.
- `requires_sd_write`: skips unless `--allow-sd-write` is given.

## QEMU layout

```text
tests/qemu/
  boot/test_shell_boot.py
  smp/test_hart_startup.py
  memory/{test_frame_accounting,test_pressure_reclaim}.py
  page_cache/{test_basic_read,test_offset_semantics,test_cache_reuse,
              test_mutation,test_large_read,test_concurrent_fill,
              test_pressure,test_fail_io,test_fail_alloc,test_fail_waiter,
              test_mutation_race,test_namespace_coherence,
              test_uncertain_identity,test_retired_page,test_cache_stats,
              test_capacity_bypass,test_wake_before_wait,test_waiter_smp,
              test_mmap_basic,test_mmap_sharing,test_mmap_partial_unmap,
              test_mmap_lifecycle,test_mmap_bounds,test_mmap_protection,
              test_mmap_mutation,test_mmap_pressure,test_mmap_waiter,
              test_mmap_smp_alias,test_mmap_failure,
              test_mmap_replacement}.py
  storage/{test_fat_identity,test_fat_write_readback}.py
  domains/{test_vfs_domain_load,test_reject_fs_domain_replace,
           test_block_domain_replace,test_vfs_replace_during_reclaim}.py
  block/test_read_crash_recovery.py
  apps/{test_hello_runtime,test_llama2_model_load}.py
```

QEMU tests use a private copy of the base FAT disk (reflink when supported,
regular copy otherwise), disable host port forwarding, verify the immutable
base disk hash, stop QEMU before host FAT readback, and save serial logs on
failure.

Legacy QEMU scenario mapping:

| Legacy name | Pytest node |
| --- | --- |
| `baseline` | `qemu/boot/test_shell_boot.py` |
| `smp-1/2/4/8` | `qemu/smp/test_hart_startup.py` parameters `1-hart/2-hart/4-hart/8-hart` |
| `page-cache` | `qemu/page_cache/test_basic_read.py`, `test_offset_semantics.py`, `test_cache_reuse.py`, `test_mutation.py`, `test_large_read.py` |
| `page-cache-concurrent` | `qemu/page_cache/test_concurrent_fill.py` |
| `page-cache-pressure` | `qemu/page_cache/test_pressure.py` |
| `page-cache-fail-io` | `qemu/page_cache/test_fail_io.py` |
| `page-cache-fail-alloc` | `qemu/page_cache/test_fail_alloc.py` |
| `page-cache-failure` | `qemu/page_cache/test_fail_waiter.py` |
| `page-cache-mutate` | `qemu/page_cache/test_mutation_race.py` |
| `page-cache-namespace` | `qemu/page_cache/test_namespace_coherence.py` |
| `page-cache-identity` | `qemu/page_cache/test_uncertain_identity.py` |
| `fat-identity` | `qemu/storage/test_fat_identity.py` |
| `fat-write` | `qemu/storage/test_fat_write_readback.py` |
| `disk-load` | `qemu/domains/test_vfs_domain_load.py` |
| `block-swap` | `qemu/domains/test_reject_fs_domain_replace.py`, `test_block_domain_replace.py` |
| `blk-crash` | `qemu/block/test_read_crash_recovery.py` |
| `hello` | `qemu/apps/test_hello_runtime.py` |
| `llama2` | `qemu/apps/test_llama2_model_load.py` |
| `all` | marker `default_suite` |
| `page-cache-suite` | marker `page_cache_suite` or directory selection |
| `compat` | marker `compat` |

## K3 layout

```text
tests/k3/
  boot/{test_diagnostic_boot,test_shell_boot}.py
  storage/{test_sd_read,test_sd_write}.py
  pcie/test_link_down_fallback.py
  ai/{test_a100_topology,test_bind_affinity,test_reject_affinity,
      test_core_compute,test_preemption}.py
  vector/{test_state_context,test_reject_cross_class_migration}.py
  ime/{test_gemm_int8,test_gemm_int4_fp16,test_parallel_scaling}.py
```

Board runs hold an OS lock keyed by the explicit physical board identity
(`--board-lock-id`/`BOARD_LOCK_ID`) across all phases and cleanup, and require
`--board-reserved`/`BOARD_RESERVED=1` confirming an exclusive ostool board
session or a board reserved to one runner. Logs are written per phase and
attempt. Boot failures retry up to `--k3-attempts`; a reached marker followed
by a failed assertion is not retried. Cleanup runs while the board is reserved
and reports both original and cleanup failures. Physical SD writes are skipped
unless `--allow-sd-write` is explicitly given.

Legacy K3 scenario mapping:

| Legacy name | Pytest node |
| --- | --- |
| `diag-1/2/8` | `k3/boot/test_diagnostic_boot.py` parameters by hart count |
| `shell-1/2/8` | `k3/boot/test_shell_boot.py` parameters by hart count |
| `ai-16` | `k3/ai/test_a100_topology.py` |
| `ai-bind` | `k3/ai/test_bind_affinity.py` |
| `ai-reject` | `k3/ai/test_reject_affinity.py` |
| `ai-core` | `k3/ai/test_core_compute.py` |
| `ai-preempt` | `k3/ai/test_preemption.py` |
| `vstate` | `k3/vector/test_state_context.py` |
| `vbind` | `k3/vector/test_reject_cross_class_migration.py` |
| `ime-core` | `k3/ime/test_gemm_int8.py` |
| `ime-types` | `k3/ime/test_gemm_int4_fp16.py` |
| `ime-par` | `k3/ime/test_parallel_scaling.py` |
| `storage-read` | `k3/storage/test_sd_read.py` |
| `storage-write` | `k3/storage/test_sd_write.py` |
| `pcie-fallback` | `k3/pcie/test_link_down_fallback.py` |
| `all` | marker `default_suite` |

## Build behavior tests

`tests/build/` tests the build-system helpers and fixture logic directly:
domain manifest validation, Cargo adapter freshness/atomic export/input reset,
packaging determinism and entry contents, Meson graph target and manifest
generation, and K3 board lock/retry/cleanup behavior. These tests do not use
an image build fixture.

Optional model files in `src/user/capps/models/` remain untracked external
assets; the model test reports a skip when they are absent.
