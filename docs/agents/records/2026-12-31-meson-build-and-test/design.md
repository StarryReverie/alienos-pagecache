# Stage design — Meson builds and pytest integration tests

[Stage goal](goal.md). Started from `main` after the VFS read page cache merge. Meson owns the artifact graph and Ninja runs it. Cargo owns Rust dependency tracking and compilation. pytest selects integration scenarios and drives RISC-V guests or the K3 board. Named image targets are the interface between the build and test layers.

## Repository layout and tooling

The pinned development shell in `flake.nix` supplies Meson, Ninja, and pytest alongside the existing Rust and RISC-V cross toolchains. Lockfile preservation and `cargo build --locked` remain requirements.

New build and test files use explicit boundaries:

| Path | Responsibility |
| --- | --- |
| `meson.build` | Root project declaration, options, target graph, named image aliases |
| `meson_options.txt` | Configurable hart counts, log level, K3 kernel base and optional variants |
| `build-system/domains.py` | Configure-time TOML domain resolution and manifest validation |
| `build-system/cargo_adapter.py` | Locked Cargo invocation, artifact verification, freshness and atomic export |
| `build-system/package.py` or equivalent | Initramfs, FAT, FIT and NVMe image packaging helpers |
| `tests/conftest.py` | Marker registration, pytest options, session build fixture and manifest discovery |
| `tests/support/` | Shared PTY and ostool board transport helpers only |
| `tests/qemu/` | QEMU transport/lifecycle fixtures and category test directories |
| `tests/qemu/page_cache/` | Page-cache test cases and their shared trace parser |
| `tests/k3/` | K3 board fixtures, phase runner, and category test directories |

The legacy build and test entry points remain until parity is proven, then retire:

- remove `scripts/qemu/build.sh`, `scripts/qemu/run.sh`, `scripts/qemu/test.py`;
- remove `scripts/k3/build.sh`, `scripts/k3/test.py`;
- keep focused PTY and ostool transport code after moving it under test support;
- retain helper scripts such as `scripts/check-cargo-locks.sh` and model download support.

Documentation and tests stay outside Meson image logic except for the generated manifest that maps targets to outputs, platforms, and hart counts.

## Build graph

Use one out-of-tree Meson build directory. Give each output one producer and expose image aliases over the concrete files needed to boot. Track tool and configuration inputs explicitly.

| Output | Configuration and dependencies |
| --- | --- |
| QEMU kernel | RISC-V kernel target, linker inputs, platform and hart count |
| Domain ELF | Domain manifest and dependencies, target, platform, log level and features for that domain |
| Guest binary | Package or C source, target ABI, toolchain and linker settings |
| Initramfs | Explicit archive entries, permissions, symlinks and file contents |
| FAT disk | Explicit guest paths and contents, filesystem settings and selected model files |
| K3 kernel | Mode, hart count, link base, PCIe features and the exact embedded shell initramfs |
| K3 FIT | Raw kernel converted and compressed, ITS template, load and entry address |
| K3 NVMe image | Explicit FAT32 contents for optional shell mode |

### QEMU targets and options

Provide ordinary QEMU images for base hart counts `1, 2, 4, 8`, plus an array option for additional positive hart counts:

- `qemu-smp-<N>` for base and extra counts;
- `qemu-trace-smp-2` with the `vfs/page-cache-trace` domain feature;
- `qemu-crash-smp-2` with the virtio block `crash` feature;
- an optional model image target backed by a separate FAT disk.

`domain_log_level` defaults to `WARN` for test builds; normal builds may override it.

Artifact sharing follows input equality:

- QEMU domain ELFs are independent of hart count and are shared across all QEMU images unless their domain features differ.
- `page-cache-trace` changes the VFS domain and the initramfs variant that contains it.
- `crash` changes the virtio block domain and the initramfs variant that contains it.
- Hart count affects only the kernel and image packaging.
- Base FAT disk and model disk are separate targets; model changes repack only the model disk.
- A QEMU image alias depends on its kernel, initramfs, and selected disk.

### K3 targets and options

Provide diagnostic and shell configurations for the existing test hart counts `1, 2, 8, 16`, with an array option for additional positive counts:

- `k3_kernel_base`, default `0x102200000`;
- `k3_pcie_probe` and `k3_pcie_init`, applying only to diagnostic kernels;
- shell SD-write variant and optional shell NVMe image;
- named targets such as `k3-diag-smp-<N>`, `k3-shell-smp-<N>`, and their SD-write/NVMe variants.

Configure-time validation must reject mode mismatches: PCIe features cannot be attached to shell targets, and NVMe or SD-write options cannot be attached to diagnostic targets. `k3_pcie_init` implies `k3_pcie_probe` as in the kernel feature graph.

Keep the diagnostic build independent of domains, guest binaries, and initramfs. Shell builds depend on the selected init domains, user test binaries, shell initramfs, and embedded initramfs input.

## Cargo and packaging

Read `src/domains/domain-list.toml` at configuration time, register it for Meson regeneration, and resolve each selected domain to exactly one manifest under the existing `common`, `fs`, and `drivers` domain tree. Derive init and disk placement from that file. Missing or duplicate manifests fail configuration.

### Cargo adapter contract

Invoke `cargo build --locked` directly per kernel configuration, domain, or compatible user binary group. Preserve target JSON, nightly `-Zbuild-std`, bare-metal linker flags, and musl static runtime settings.

The adapter must:

1. Parse Cargo JSON messages and verify every requested executable exists, is non-empty, and is the expected ELF.
2. Export changed artifacts via a temporary file and atomic replace; failures leave previous outputs intact.
3. Preserve the timestamp of byte-identical exports so Ninja skips downstream packaging.
4. Check freshness on each requested build and distinguish Cargo invocation, actual compilation, and packaging in logs for measurement.
5. Isolate incompatible Cargo target directories by configuration key (platform, hart count, features, log level, kernel base, embedded initramfs path, linker/ABI flags), while sharing compatible caches where outputs do not collide.
6. Bound concurrent Cargo processes to avoid many invocations waiting on Cargo's lock.

Register explicit inputs including Cargo manifests and lockfiles, source trees, target JSON files, linker scripts (`src/tools/link.ld`, `src/user/apps/linker.ld`, `src/domains/domain.ld`), consumed environment variables, toolchain/version inputs, and packaging templates.

### Packaging rules

- **Initramfs**: explicit guest paths, executable permissions, `bin/sh -> bash` symlink, and init/disk domain placement. Stage into a private directory, use stable entry ordering and reproducible gzip options, and replace the final archive only on success.
- **QEMU FAT disk**: 72 MiB FAT32 with explicit root files (`init`, `bash`, `fat-identity`, `page-cache`, `hello.txt`, user apps, C apps), both legacy and domain paths (`::/g*` and `::/domains/g*`), and optional model inputs only in the model disk target.
- **C guest binaries**: compile `hello` and `llama2` independently with `riscv64-linux-musl-gcc` and existing static musl flags, retaining the `llama2` source compatibility flags.
- **K3 FIT**: `llvm-objcopy --strip-all -O binary`, deterministic gzip, generated ITS template with high/low load and entry address bits, `mkimage -f`, and `readelf` entry verification against `KERNEL_BASE`.
- **K3 NVMe image**: shell-only 72 MiB FAT32 image containing `HELLO.TXT` with `alien k3 nvme mount ok`.

### K3 initramfs embedding boundary

Replace the current fixed `include_bytes!("../../../../build/k3-initramfs.cpio.gz")` path and shared source-tree copy with a per-configuration path:

- `src/base/platform/build.rs` reads an environment variable such as `K3_INITRD_PATH`.
- The build script generates a small Rust include file in `OUT_DIR` and declares `rerun-if-env-changed`/`rerun-if-changed`.
- `src/base/platform/src/k3_riscv/mod.rs` includes the generated file.
- Each shell configuration passes its own archive path, so parallel shell variants cannot embed another configuration's archive.

## Developer interface and tests

```sh
meson setup build
meson compile -C build qemu-smp-2
meson compile -C build qemu-trace-smp-2 k3-shell-smp-2
pytest --collect-only tests/
pytest tests/qemu/ -m default_suite
pytest tests/qemu/page_cache/test_pressure.py
pytest tests/k3/ -m default_suite --board BananaPi
```

Collection must need neither a build directory nor hardware. Each test declares a named image target in a registered marker:

```python
@pytest.mark.image("qemu-trace-smp-2")
```

After fixture selection, a session fixture deduplicates enabled targets and invokes one `meson compile -C <build-dir> <targets...>` before booting any device. A Meson-generated manifest maps target names to output paths, platform, and hart count and contains no test logic. `--build-dir` defaults to `build`. `--no-build` requires existing outputs and does not invoke Meson.

### Test organization and orthogonality

All integration tests use `tests/<platform>/<category>/test_<behavior>.py`:

- `<platform>` is `qemu` or `k3`.
- `<category>` is a subsystem or behavior area such as `page_cache`, `boot`, `smp`, `storage`, `domains`, `block`, `apps`, `pcie`, `ai`, `vector`, or `ime`.
- One test file tests one behavior or scenario. Shared helpers stay in the category directory only when multiple cases use them.
- Parameterize only identical behavior across configuration dimensions such as hart count; use stable IDs like `1-hart`, `4-hart`. Behavior-focused tests keep behavior names even when parameterized.
- Image targets describe configuration (`qemu-smp-4`, `k3-shell-smp-16`); pytest node names describe behavior (`test_hart_startup[4-hart]`, `test_diagnostic_boot[16-hart]`).
- The common QEMU/K3 fixture owns transport, process lifecycle, timeouts, private disks/logs, and teardown. Readiness checks and assertions belong to each test or narrow helper, so a boot test and an SMP test do not duplicate the same responsibility.
- Guest test programs expose narrow per-behavior modes. Combined modes are split when they test distinct responsibilities.

### QEMU pytest layout and fixture

- Reuse the PTY transport as a test support helper.
- A function-scoped fixture owns QEMU lifecycle, private disk copy, serial capture, timeouts, log teardown, and host port forwarding disabled. Tests call helpers to wait for boot/shell/harts and declare their own assertions.
- Copy the base FAT disk to a private test path with reflink where supported, otherwise a regular copy; always launch QEMU with the private disk.
- Stop QEMU before any host FAT readback; keep disk assertions on the private copy.
- Capture serial output and log paths on boot failure, timeout, assertion failure, and teardown failure.

```text
tests/qemu/
    conftest.py
    boot/test_shell_boot.py
    smp/test_hart_startup.py
    page_cache/
        trace.py
        test_basic_read.py
        test_offset_semantics.py
        test_cache_reuse.py
        test_mutation.py
        test_large_read.py
        test_concurrent_fill.py
        test_pressure.py
        test_fail_io.py
        test_fail_alloc.py
        test_fail_waiter.py
        test_mutation_race.py
        test_namespace_coherence.py
        test_uncertain_identity.py
    storage/
        test_fat_identity.py
        test_fat_write_readback.py
    domains/
        test_vfs_domain_load.py
        test_reject_fs_domain_replace.py
        test_block_domain_replace.py
    block/test_read_crash_recovery.py
    apps/
        test_hello_runtime.py
        test_llama2_model_load.py
```

Guest-mode changes preserve orthogonality:

- Split the combined `page-cache` main mode into `basic`, `offset`, `reuse`, `mutation`, and `large` modes; existing concurrent/failure/race/namespace/identity modes remain independent.
- Split `dtest` into `reject-fs` and `replace-block` modes so unsupported FsDomain rejection and successful block-domain replacement are separate tests.
- Basic read and offset tests may use the ordinary QEMU image; trace assertions use the trace-enabled image; hook-driven scenarios use the trace image with their narrow mode.

Legacy QEMU mapping:

| Legacy scenario/group | New pytest node |
| --- | --- |
| `baseline` | `qemu/boot/test_shell_boot.py` |
| `smp-1/2/4/8` | `qemu/smp/test_hart_startup.py[1-hart/.../8-hart]` |
| `page-cache` main | `page_cache/test_basic_read.py`, `test_offset_semantics.py`, `test_cache_reuse.py`, `test_mutation.py`, `test_large_read.py` |
| `page-cache-concurrent` | `page_cache/test_concurrent_fill.py` |
| `page-cache-pressure` | `page_cache/test_pressure.py` |
| `page-cache-fail-io` | `page_cache/test_fail_io.py` |
| `page-cache-fail-alloc` | `page_cache/test_fail_alloc.py` |
| `page-cache-failure` | `page_cache/test_fail_waiter.py` |
| `page-cache-mutate` | `page_cache/test_mutation_race.py` |
| `page-cache-namespace` | `page_cache/test_namespace_coherence.py` |
| `page-cache-identity` | `page_cache/test_uncertain_identity.py` |
| `fat-identity` | `storage/test_fat_identity.py` |
| `fat-write` | `storage/test_fat_write_readback.py` |
| `disk-load` | `domains/test_vfs_domain_load.py` |
| `block-swap` | `domains/test_reject_fs_domain_replace.py` and `domains/test_block_domain_replace.py` |
| `blk-crash` | `block/test_read_crash_recovery.py` |
| `hello` | `apps/test_hello_runtime.py` |
| `llama2` | `apps/test_llama2_model_load.py` |

Marker compatibility: `default_suite` preserves legacy `all` coverage using the new nodes; `page_cache_suite` selects `tests/qemu/page_cache/`; `compat` selects `hello` and `llama2`. Directory selection (`pytest tests/qemu/page_cache/`) is the primary selection mechanism.

Keep block crash assertions with the crash case, FAT readback with the write case, and shared page-cache trace parsing in `tests/qemu/page_cache/trace.py`. Each test owns its expected markers and trace assertions.

### K3 pytest layout and fixture

- Move the existing ostool boot/upload transport into a focused test-support helper.
- Hold an OS lock keyed by physical board identity across all phases and cleanup; across hosts require an exclusive board-service session or a board reserved to one runner.
- Keep separate logs for each phase and attempt. Default to three attempts for boot failures; a reached marker followed by an assertion failure fails immediately and is not retried.
- Run cleanup in `finally` while the board is still reserved and report both original and cleanup failures.
- `storage/test_sd_write.py` is skipped unless explicitly selected with `--allow-sd-write` and never runs in the default suite. It writes only `/mnt/SDWRITE.TXT` and cleans with U-Boot `fatrm`, verifying removal.
- Diagnostic/shell/PCIe/storage/AI/IME/vector tests keep their existing markers, counts, agreement checks, forbidden patterns, timeouts, and post-wait behavior.

```text
tests/k3/
    conftest.py
    boot/
        test_diagnostic_boot.py
        test_shell_boot.py
    storage/
        test_sd_read.py
        test_sd_write.py
    pcie/test_link_down_fallback.py
    ai/
        test_a100_topology.py
        test_bind_affinity.py
        test_reject_affinity.py
        test_core_compute.py
        test_preemption.py
    vector/
        test_state_context.py
        test_reject_cross_class_migration.py
    ime/
        test_gemm_int8.py
        test_gemm_int4_fp16.py
        test_parallel_scaling.py
```

Legacy K3 mapping:

| Legacy scenario/group | New pytest node |
| --- | --- |
| `diag-1/2/8` | `k3/boot/test_diagnostic_boot.py` parameterized by hart count |
| `shell-1/2/8` | `k3/boot/test_shell_boot.py` parameterized by hart count |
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

Legacy K3 `all` membership (`diag-2`, `shell-2`, `shell-8`, `storage-read`, `pcie-fallback`) is preserved with marker `default_suite`.

## Verification and migration

1. Add pinned tools and the Cargo export path. Validate ordinary and trace variants first. Confirm unchanged exports do not trigger packaging and test source/linker/config input invalidation.
2. Build QEMU images, then migrate the QEMU suite. Check collection parity, individual and group selection, timeout logs, private disk isolation, and immutable base disk hash.
3. Build K3 images and inspect FIT addresses and ELF layout. Build two shell variants concurrently with distinguishable initramfs contents and verify their embedding. Migrate the board suite and verify phase logs, exclusion, retry limits, and SD-write gating on hardware or report unavailable hardware separately.
4. Measure a cold build, an unchanged build, and recovery after deleting one final image. Track Cargo invocations separately from actual compilation and packaging. Change a guest program, a disk-only input, an init domain, and the kernel linker script independently. Build ordinary, trace, crash, and multiple hart counts together. Add and remove a domain in a temporary checkout to verify graph regeneration.
5. Force a compiler or packaging failure, confirm pytest refuses to boot after a failed build, then verify recovery without deleting the build directory. Compare clean builds in two directories and report byte reproducibility separately from incremental reuse.
6. Retire both legacy build and test runners after parity. Keep focused PTY and board transport utilities. Record measured results, missing hardware or optional asset checks, and stale commands in author-owned documentation at closeout.

Build behavior acceptance tests under `tests/build/` should cover adapter freshness, atomic export, timestamp preservation, target-directory isolation, input invalidation, failure recovery, and clean-build reproducibility. QEMU tests cover all legacy scenarios plus model skip behavior. K3 fixture tests cover collection without hardware, lock/cleanup/retry/gating logic, and hardware scenarios where available.

## Implementation order and significant revisions

Suggested commit boundaries preserve test-with-behavior coupling:

1. Pinned tools, Meson skeleton, domain resolver, Cargo adapter, and adapter behavior tests.
2. QEMU image targets, packaging helpers, manifest, and build-graph tests.
3. QEMU pytest transport/readiness fixtures, split guest modes (`page-cache`, `dtest`), behavior-named category tests, and legacy marker mapping; retire old QEMU entry points after parity.
4. K3 Meson targets, per-configuration initramfs embedding, FIT/NVMe/SD-write variants, and build checks.
5. K3 pytest fixture, board lock/retry/cleanup/SD-write gate, and behavior-named category tests; retire old K3 entry points after parity.
6. Measurements, legacy mapping documentation, final design corrections, summary, index, and memory closeout.

Key decisions recorded on 2026-12-31:

- Original design fixed the migration from legacy QEMU/K3 shell and Python entry points to Meson/Ninja/pytest while keeping Cargo responsible for Rust builds.
- Detailed plan records configurable hart arrays, separate model/NVMe disks, per-configuration K3 initramfs paths, Cargo target-directory isolation, pytest session build fixture and image markers, private QEMU disks, and board locking/SD-write gating before implementation begins.
- 2026-12-31 test-organization revision: legacy scenario names (`baseline`, `smp-N`, flat `page-cache-*`, `diag-N`, `shell-N`, `ai-16`) hid responsibilities and mixed checks. Tests now use `tests/<platform>/<category>/test_<behavior>.py`, parameterize only identical behavior across configurations, split mixed guest modes, and keep transport fixtures separate from test readiness/assertions. Impact: more page-cache test files, split `page-cache` and `dtest` guest modes, and legacy aliases retained only as compatibility markers.
- 2026-12-31 closeout implementation notes: the build-system helpers are implemented as `build-system/domains.py`, `cargo_adapter.py`, `package.py`, and `manifest.py`. Packaging uses deterministic Python newc cpio/gzip helpers and staged FAT/FIT outputs; K3 shell initramfs paths are supplied per configuration via `K3_INITRD_PATH` and generated `OUT_DIR/k3_initrd.rs`; K3 SD-write variants are generated for configured harts; optional model disk is a separate target. `tests/build/` covers adapter, packaging, graph, and board fixture behavior. QEMU suite passed 26 tests; K3 representative image builds and FIT/embedding checks passed, while board hardware execution remains unverified. Board runs require explicit `--board-lock-id` and `--board-reserved`/environment confirmation; Cargo tool paths and C cross compiler inputs are tracked.
