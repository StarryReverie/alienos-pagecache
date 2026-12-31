# VFS read page cache design

[Stage goal](goal.md)

## Overview

Ordinary FAT file reads through `KernelFile::read_at` use a VFS-owned cache of 4 KiB pages with a 256-page budget. The cache is keyed by the FAT domain incarnation, mount number, inode number, and page index. Special files and handles whose identity cannot be verified use the backend directly.

## Page bookkeeping and reclamation

The cache keeps an ordered page index (`BTreeMap<PageKey, Entry<T>>`) for bounded range invalidation and a FIFO victim index of ready, unpinned pages. A missing page reserves a slot and receives a fill identifier before the FAT request starts. The caller copies the backend data into private VFS storage and publishes it only while the fill identifier and FAT incarnation are still current. Invalidated fills are detached and remain charged against capacity until their loader finishes or a reader releases a pin. The valid byte count of a page is its private buffer length.

The capacity accounting includes resident entries and in-flight or detached fills: `entries.len() + detached.len() <= capacity` is maintained whenever a reservation or reclamation occurs. A sequential read larger than capacity therefore evicts unneeded pages instead of growing the cache. Readers release the cache lock before file I/O or scheduler calls.

## Offset and read transport semantics

Offset-changing operations acquire a per-open-file turn before I/O and advance the offset by the bytes returned. Small reads execute one `vfs_read`; `sys_read` handles requests larger than `READ_CHUNK_SIZE` (64 KiB) as a sequence of chunks using one bounded shared `DVec` buffer that is reused across chunks. A final partial chunk allocates only the remaining size. Each chunk copies its returned bytes to user space and advances the same open-file offset through the normal `vfs_read` path. A later chunk error after bytes were copied becomes a short read; an error on the first chunk is returned. The large-read guest check verifies the full byte sequence, EOF, and the resulting file position.

Shared `DVec` allocation still uses the existing infallible allocator; the bounded chunk size caps the temporary shared buffer per read call but does not make that allocator fallible.

## Mutation, namespace, and identity coordination

Writes and truncation mark mutation active, invalidate the affected page range, then call FAT. Sparse writes and extension include the previous tail in the invalidation range. Reads bypass cache admission while mutation is active. A fill that races with invalidation detaches instead of publishing; its caller retries and observes the updated file data.

A FAT rename or unlink attempt clears all cached pages and suspends FAT cache admission for the remaining VFS lifetime because the FAT adapter can create aliases with unrelated inode numbers. This also covers partially successful namespace operations. New files after unlink or rename therefore use the backend directly instead of stale cached pages. Handles for which `identity` cannot produce a valid domain/mount/inode pair bypass the cache.

## Failure recovery and waiters

On a fill I/O or allocation error, `complete(..., None)` removes the loading reservation. A reader with no copied bytes returns the error; a reader with earlier copied bytes returns a short read. Later reads can reserve and retry the page. Waiters currently call `basic::yield_now()` and retry lookup. The kernel wait primitive does not provide an atomic condition check plus wait registration, so this stage keeps yield polling and validates concurrent cold fills, waiter completion after failure, and sustained concurrent pressure through deterministic RISC-V scenarios. A scheduler-backed sleeping wait queue remains a follow-up improvement.

## Test instrumentation

The existing `page-cache-trace` feature is the only test-build feature. When enabled, VFS prints `VFS_PAGE_CACHE_FILL`, `VFS_PAGE_CACHE_HIT`, and `VFS_PAGE_CACHE_REJECT` events. The same feature compiles minimal deterministic hooks that stay inert unless a guest opens a path containing `cache-hook-<mode>-p<page>-`:

- `identity`: force identity lookup to fall back to the backend.
- `io`: return one injected `EIO` for the selected page fill.
- `alloc`: return one injected `ENOMEM` for the selected page fill.
- `pause`: pause the fill until another reader observes the loading state.
- `failure`: pause until another reader observes loading, then fail once.
- `mutate`: pause after the backend read until the served page is invalidated.

Normal production builds compile these hooks out. All page-cache scenarios share one trace-enabled image and run in separate QEMU boots.

## Verification

Follow the [RISC-V integration testing rule](../../rules/riscv-integration-testing.md). Runtime acceptance uses only guest file syscalls through the real VFS and FAT domains.

2026-12-31 correction: the legacy `scripts/qemu` commands recorded in this historical design were retired by the Meson and pytest migration. Current QEMU, K3, and build-behavior test commands and node mappings are recorded in [tests/README.md](../../../../tests/README.md).

- `scripts/qemu/test.py --build fat-identity` checks stat identity through independent guest opens and distinct files.
- `scripts/qemu/test.py --build page-cache-suite` runs the main cache scenario plus concurrent fill, concurrent pressure, I/O failure, allocation failure, waiter failure, mutation race, namespace/inode-reuse, and uncertain-identity scenarios. The main scenario checks two cold fills, two warm hits through an independent open, a tail refill after write and truncate, and a single read larger than cache capacity.
- `scripts/qemu/test.py --build all` runs the existing SMP, disk-load, FAT write/identity, hello C runtime, page-cache suite, block crash, and block-swap regressions.
- `scripts/qemu/test.py --build compat` runs `hello` and `llama2`; the llama2 check requires the optional `stories260K.bin` and `tok512.bin` files in `src/user/capps/models`.

There are no host unit tests for the VFS domain: its dependency chain includes RISC-V inline assembly, so `cargo test` cannot build it for the host. Acceptance relies on RISC-V integration scenarios instead.

## Known limits and follow-up work

- The sleeping wait queue is deferred while yield polling remains validated by the concurrent and pressure scenarios.
- FAT `FsDomain` replacement is not supported by the current TCB; the existing VFS/block-domain replacement scenarios pass, but full FAT domain replacement fencing remains unverified.
- The llama2 compatibility scenario depends on optional external model files that are not committed.
- Full open-unlinked and atomic replacement semantics remain deferred as recorded in the stage goal.

## Significant design revisions

- 2026-12-30: Initial small-read milestone established the 256-page budget, per-incarnation keys, reservation/fill identifiers, bounded invalidation, mutation guard, and conservative namespace-disable policy. Reason: first stage acceptance and FAT identity limits.
- 2026-12-31: Large-read transport changed from one full-length shared `DVec` to a 64 KiB chunk loop reusing one bounded buffer. Reason: keep temporary shared buffers bounded while preserving the same open-file offset across chunks. Impact: `sys_read` copies and reports short reads per chunk; the guest checks offset progression across chunks.
- 2026-12-31: Deterministic test hooks were added under the existing `page-cache-trace` feature instead of a new feature. Reason: avoid multiplying domain build configurations and keep production builds free of hooks. Impact: test scenarios share one trace-enabled image and arm hooks by test file path.
- 2026-12-31: Yield polling was retained for this stage after deterministic concurrent and pressure scenarios passed. Reason: the current kernel wait operation cannot atomically register a waiter with its condition check, making a direct sleeping queue vulnerable to lost wakeups. A sleeping wait queue remains follow-up work.
- 2026-12-31: Un-runnable VFS host unit tests were not included in the implementation. Reason: the VFS domain links RISC-V assembly and cannot be built for host `cargo test`; RISC-V integration acceptance is the project rule. Impact: bookkeeping behavior is covered through guest stress, failure, and mutation scenarios instead.
