# VFS read page cache closeout

[Stage goal](goal.md) · [Design](design.md)

Closed on 2026-12-31 with all goal acceptance criteria exercised through the RISC-V integration runner. The final implementation commit is `d3fb9a9` on branch `vfs-read-page-cache`.

## Acceptance results and evidence

| Criterion | Check and observed result |
|---|---|
| Zero-length, unaligned, cross-page, EOF, short-read/error, shared offset | Passed. `page-cache` checks zero-length read, cross-page unaligned reads, EOF, truncated tail bytes, and a duplicated descriptor sharing one offset. `page-cache-fail-io` checks an error-only first page failure, retry, a later-page failure returning a short count, and continued reading from the advanced offset. |
| Independent descriptors reuse pages; concurrent cold page fills once; resident hits avoid backend reads; fills measured separately | Passed. `page-cache` checks cold fills `0,1`, warm hits `0,1` through another descriptor, and no warm fill events. `page-cache-concurrent` pauses a fill until a waiter observes loading and observes one fill plus one hit. VFS trace counts page fills and hits independently from lower block-layer requests. |
| Write/truncate visibility; racing fill cannot publish stale data; namespace/inode reuse; uncertain identity bypass | Passed. `page-cache` observes new bytes after write and the truncated length; `page-cache-mutate` pauses after backend read, mutates the page, observes `VFS_PAGE_CACHE_REJECT 1`, a single refill, and updated bytes; `page-cache-namespace` checks unlink/recreate and rename/recreate; `page-cache-identity` checks backend fallback with no cache events. |
| Sequential reads past capacity; bounded residency/in-flight fills; hits, reclamation, narrow invalidation; concurrent pressure | Passed. `page-cache` reads `(256 + 8) * 4096` bytes, verifies each fill `0..263`, tail EOF behavior, and checks the resulting offset. Write and truncate invalidate/refill only page `1`. `page-cache-pressure` concurrently reads a 264-page file from three descriptors and verifies all bytes. |
| I/O or allocation failure recovery; waiters finish; temporary resources released; later retry | Passed. `page-cache-fail-io` and `page-cache-fail-alloc` observe one injected `EIO` and `ENOMEM`, then successful retry. `page-cache-failure` pauses a fill until a waiter observes loading, fails the loader, and confirms the waiter completes with the correct bytes. |
| Special files, read-only file mappings, llama2.c compatibility | Passed. Existing `all` scenarios passed with the cache integrated; `hello` passed; `llama2` passed with the optional TinyStories 260K model and tokenizer provided locally in `src/user/capps/models`. Special files and non-FAT/non-file handles use backend fallback in `page_cache::read`. |
| Single read larger than capacity uses bounded shared buffers and preserves offset semantics | Passed. `sys_read` uses `READ_CHUNK_SIZE = 64 * 1024` and reuses one bounded shared `DVec` across chunks; the guest verifies the full 264-page read, EOF, and position `LARGE_READ_SIZE`. |

Recorded QEMU runner results:

2026-12-31 correction: the legacy `scripts/qemu/test.py` commands below were retired by the Meson and pytest migration; current commands and legacy-to-node mappings are recorded in [tests/README.md](../../../../tests/README.md).

- `scripts/qemu/test.py --build page-cache-suite` — PASS, 9 scenarios (`page-cache`, `page-cache-concurrent`, `page-cache-pressure`, `page-cache-fail-io`, `page-cache-fail-alloc`, `page-cache-failure`, `page-cache-mutate`, `page-cache-namespace`, `page-cache-identity`).
- `scripts/qemu/test.py --build all` — PASS, 17 scenarios at the time of the run (SMP 1/2/4/8, disk-load, fat-write, fat-identity, the 8 page-cache scenarios then present, blk-crash, block-swap). The later `hello` and pressure scenario entries were validated individually by `page-cache-suite` and `compat`; production code was unchanged after that run.
- `scripts/qemu/test.py --no-build compat` — PASS, `hello` and `llama2`.
- `scripts/qemu/test.py --build fat-identity` — PASS.
- `scripts/check-cargo-locks.sh` — PASS, 45 Cargo workspaces verified; lockfiles were unchanged.

Implementation symbols:

- Bounded read transport: `sys_read` and `READ_CHUNK_SIZE` in `src/domains/common/syscall/syscall/src/fs/basic.rs`.
- Cache policy, bookkeeping, and hooks: `page_cache::read` and `ReadCache` in `src/domains/common/vfs/vfs/src/page_cache.rs`; `PageCache` in `page_cache/bookkeeping.rs`; trace and test hooks in `page_cache/hooks.rs`.
- Cache connection: `KernelFile::read_at` in `src/domains/common/vfs/vfs/src/kfile.rs`.
- Guest programs: `src/user/musl/ftest/src/bin/page-cache.rs` and `fat-identity.rs`.
- Runner and scenarios: `scripts/qemu/test.py`, `scripts/qemu/build.sh`.

## Problems, causes, and resolutions

- The previous `page-cache` failure (`left: 4098`, `right: 1081344`) was caused by the guest test truncating the file to `PAGE_SIZE + 2` before the large read. The large-read scenario now uses a separate file and verifies full bytes, EOF, and offset.
- The runner had parsed all events between `PAGE_CACHE_MUTATE` and `PAGE_CACHE_OK` as mutation refills. It now separates the mutation and large-read phases and adds per-scenario trace slices for the edge scenarios.
- Host unit tests in the VFS crate could not be built or run because its dependency chain includes RISC-V inline assembly. They were not included; deterministic behavior is covered by the RISC-V guest scenarios instead.
- Adding another test feature would multiply domain build configurations. Deterministic hooks were folded into the existing `page-cache-trace` feature and armed by test file paths, keeping production builds unchanged.

## Lessons and follow-up work

- Deterministic pause/failure hooks under an existing test feature make concurrency and failure paths reproducible without adding a build variant; all page-cache scenarios share one trace-enabled image.
- The kernel wait primitive still lacks atomic condition-wait registration; yield polling was validated for this stage, and a sleeping page-cache waiter queue remains follow-up work.
- Full FAT `FsDomain` replacement fencing is not verifiable because the current TCB does not support replacing `FsDomain`; existing VFS and block-domain replacement scenarios pass.
- Open-unlinked and atomic namespace replacement semantics remain deferred under the stage goal's recorded scope change.
- The llama2 compatibility check requires the optional external model files, which are intentionally not committed.
