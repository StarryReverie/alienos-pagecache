# Meson builds and pytest integration tests closeout

[Stage goal](goal.md) · [Design](design.md)

Closed on 2026-12-31 with the QEMU suite verified and K3 hardware execution unverified because no board was available in this environment.

## Acceptance results and evidence

| Criterion | Check and observed result |
| --- | --- |
| Build all existing QEMU and K3 configurations including trace/fault injection, diagnostic/shell, optional NVMe, and optional model assets | Partial/configured. QEMU full `pytest tests/qemu` run (26 tests) built all QEMU image targets (SMP 1/2/4/8, trace, crash, and model image; model files present locally). K3 configuration exposes diagnostic, shell, SD-write, PCIe options, extra harts, and optional NVMe targets; `tests/build/test_meson_graph.py` verifies the target manifest and extra options. Representative K3 builds succeeded for `k3-diag-smp-1`, `k3-shell-smp-1`, and `k3-shell-write-smp-1`; the complete K3 hart matrix and NVMe hardware variant were not all compiled or run on hardware. |
| Repeated build performs no compilation or image packaging; changed source/linker/feature/packaging input rebuilds affected outputs; parallel configurations have isolated artifacts | Passed for measured cases and adapter tests. Unchanged `qemu-smp-2` build: 2.52s, 0 rebuilt artifacts, 45 fresh artifacts, no mtime changes, no packaging. Deleting `qemu_disk_base.img` then rebuilding `qemu-smp-1`: 2.59s, only the disk repackaged. Touching guest Rust source rebuilt one binary and preserved byte-identical export mtimestamps. Touching `hello.c` rebuilt and repackaged the disk. Touching an init domain rebuilt one domain binary; byte-identical output avoided downstream packaging. A content change to `src/tools/link.ld` reset the kernel target directory (`external_input_reset=1`) and recompiled the kernel target in 63.45s. Cargo target directories are keyed by platform/hart/feature/log/base configuration; `tests/build/test_cargo_adapter.py` covers atomic export, unchanged mtime, missing artifact rejection, failure preservation, and input reset. |
| Every existing scenario maps to a discoverable pytest node; guest assertions, host disk checks, board cleanup and failure diagnostics survive migration; case helpers stay local | Passed. `pytest --collect-only tests/` collected 47 tests from `tests/qemu` and `tests/k3`. QEMU mapping and K3 mapping are recorded in `tests/README.md`. `tests/build` passed 22 tests. Full QEMU pytest run passed 26 tests including boot, SMP startup, storage identity/write readback, domains, block crash/swap, all 13 page-cache behavior cases, hello, and llama2 (model assets present locally). K3 harness tests cover retry, assertion-no-retry, cleanup failure reporting, and board locking. |
| QEMU tests share immutable build products and use private writable disks; board runs hold exclusive access through cleanup; physical SD writes require explicit selection and authorization | Passed for implemented behavior. QEMU fixture copies the base FAT disk into a per-test private path with reflink fallback and checks the base disk hash before/after every test; the full 26-test run passed. K3 `BoardLock` exclusivity/release is tested in `tests/build/test_k3_harness.py`. `--allow-sd-write` is required for `test_sd_write.py`; running it without the flag produced a clean skip without requesting an image build. Real board SD-write execution could not be exercised without hardware. |
| Verify QEMU suites and K3 scenarios on their respective platforms; report hardware or optional cases that could not be exercised separately | QEMU suite verified: `pytest -q --build-dir /tmp/meson-stage2 tests/qemu` result `26 passed in 196.33s`. K3 representative image builds and FIT/entry checks verified; K3 board scenarios were collected and harness logic tested but not executed because no K3 board/ostool hardware was available. Llama2 test passed with optional model files downloaded locally (not committed). |
| Pinned development shell supplies new tools; preserve all Cargo lockfiles and use `cargo build --locked`; retire old build/test entry points after parity | Passed. `flake.nix` pins Meson, Ninja, and pytest; tool invocation verified with `meson 1.12.1`, `ninja 1.13.2`, `pytest 9.1.1`. Cargo adapter invokes `cargo build --locked`; `scripts/check-cargo-locks.sh` verified 45 Cargo workspaces. Old `scripts/qemu` and `scripts/k3` runners removed; PTY and ostool transport helpers retained under `tests/support/`. |

## Measured results

- QEMU full suite: 26 passed, 47 total tests collected across QEMU+K3, `tests/build`: 22 passed.
- Unchanged `qemu-smp-2`: 2.52s; no compilation, no output mtime change, no image packaging.
- Delete `qemu_disk_base.img`, rebuild `qemu-smp-1`: 2.59s; only disk packaging ran.
- Guest source touch (`src/user/apps/dtest/src/main.rs`): 2.84s; one Cargo binary rebuilt; byte-identical export preserved timestamps.
- C guest source touch (`src/user/capps/hello.c`): 2.73s; C binary rebuilt and FAT disk repackaged.
- Init domain touch (`src/domains/drivers/null/gnull/src/main.rs`): 3.22s; one domain binary rebuilt; byte-identical output skipped downstream packaging.
- Kernel linker content change (`src/tools/link.ld`): 63.45s; kernel adapter external input reset triggered target-directory rebuild; final bytes identical so no downstream packaging ran.
- FAT packaging twice with the same inputs produced identical SHA-256 hashes; initramfs packaging is deterministic in `tests/build/test_package.py`.
- K3 `k3-diag-smp-1`, `k3-shell-smp-1`, and `k3-shell-write-smp-1` built; FIT entry address verified as `0x102200000`; shell and shell-write initramfs SHA-256 values differ and each kernel's generated include references its own archive path.

## Problems, causes, and resolutions

- Meson has no user-defined functions in the supported language; the build graph uses data-driven `foreach` loops and target dictionaries rather than helper functions.
- Initial FAT packaging failed because `--dir domains` invoked `mmd` twice and text specs reversed destination/content; fixed explicit directory creation and destination-first text specs.
- K3 initramfs was previously read from a shared source-tree file, risking cross-configuration embedding; replaced by a build-script-generated `OUT_DIR/k3_initrd.rs` with `K3_INITRD_PATH` and rerun-if-changed tracking.
- QEMU packaging targets initially ran on every build because Cargo target commands are always invoked for freshness; preserving mtime on byte-identical exports and Meson's restat behavior made unchanged builds skip packaging.
- Legacy QEMU test organization mixed configuration and behavior names and duplicated responsibilities; tests were reorganized into behavior categories, mixed guest modes split (`page-cache` and `dtest`), and old scenario markers retained only as compatibility selections.

## Retired legacy helpers

The obsolete manual helper targets `src/Makefile`, `src/user/apps/Makefile`, `src/user/capps/Makefile`, and `src/user/musl/Makefile` were removed rather than retained as stale files. `src/user/capps/models/README.md` now documents the `meson compile -C build qemu-models-smp-2` workflow. Stale-command cleanup follows the [documentation rule](../../rules/documentation.md).

## Open issues and follow-up work

- K3 board scenarios (`boot`, `storage`, `pcie`, `ai`, `vector`, `ime`) require physical BananaPi/K3 hardware and were not executed here.
- Full K3 hart matrix compilation (all 1/2/8/16 targets), PCIe option build variants, and optional NVMe image hardware validation remain to be exercised on appropriate hosts.
- Optional llama2 model files are not committed; the test skips when both files are absent and passed locally when present.
- Full clean-build byte comparison across two independent full build directories was not measured; determinism was verified for the packaging helpers and selected outputs.
- The next planned stage remains read-only file-backed `mmap(MAP_PRIVATE, PROT_READ)` fault integration with the VFS page cache; long-term access-event/policy framework work remains unchanged.

## Related changes and reference material

- Stage changes: stage goal/design, pinned tools and Cargo adapter/domain resolver, QEMU Meson targets and packaging helpers/image manifest, QEMU pytest migration, K3 Meson targets and embedded initramfs handling, K3 pytest migration with board lock/retry/cleanup/SD-write gating, and closeout documentation.
- Key paths: `meson.build`, `meson_options.txt`, `build-system/domains.py`, `build-system/cargo_adapter.py`, `build-system/package.py`, `build-system/manifest.py`, `tests/conftest.py`, `tests/qemu/`, `tests/k3/`, `tests/support/`, `tests/README.md`, `src/base/platform/build.rs`, `src/base/platform/src/k3_riscv/mod.rs`.
