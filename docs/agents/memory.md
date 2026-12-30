# Current memory

Last updated on 2026-12-31.

## Active stage

None. The [VFS read page cache](records/2026-12-30-vfs-read-page-cache/goal.md) stage is [closed](records/2026-12-30-vfs-read-page-cache/summary.md) on branch `vfs-read-page-cache`; merging into `main` is intentionally pending. All stage acceptance criteria were exercised through RISC-V QEMU integration scenarios.

Key commits on the stage branch:

- `54000db` records the initial stage goal and design.
- `db76ba2` aligns FAT write and truncate lock ordering.
- `16b73fb` adds bounded page-cache bookkeeping.
- `59b9966` connects ordinary FAT `read_at` calls to the VFS cache and includes the FAT identity and QEMU test programs.
- `2466160` records the design and RISC-V integration test rule.
- `d3fb9a9` bounds the syscall read transport and adds deterministic trace-gated test hooks and edge scenarios.
- Final `docs(vfs)` closeout commit updates the design, summary, goal, index, and this memory.

## Verified behavior

- `scripts/qemu/test.py --build page-cache-suite` passed 9 scenarios: main page cache, concurrent cold fill, concurrent pressure, I/O failure, allocation failure, waiter failure, mutation race, namespace/inode reuse, and uncertain-identity fallback.
- `scripts/qemu/test.py --build all` passed 17 scenarios covering SMP 1/2/4/8, disk-load, FAT write/identity, page-cache scenarios then present, block crash, and block swap. `hello` and the later pressure scenario were validated by `compat` and `page-cache-suite`; production code was unchanged after that run.
- `scripts/qemu/test.py --no-build compat` passed `hello` and `llama2` using the optional local TinyStories model/tokenizer files.
- `scripts/qemu/test.py --build fat-identity` passed.
- `scripts/check-cargo-locks.sh` verified 45 Cargo workspaces.

The cache has a 256-page budget, a BTreeMap page index, and a FIFO victim index. Page fills reserve capacity and carry a fill identifier; invalidated fills cannot publish, and pinned detached pages stay charged until release. `sys_read` uses a bounded 64 KiB chunk buffer reused across a large read on the same open-file offset. Writes/truncate invalidate affected ranges; FAT rename/unlink disables cache admission for the rest of the VFS instance. Test-only hooks and trace events compile only under the existing `page-cache-trace` feature and are inert unless a test path arms them.

## Known limitations and follow-up work

- Cache waiters still use `basic::yield_now()` polling; a scheduler-backed sleeping wait queue remains follow-up work because the kernel wait primitive lacks atomic condition registration.
- Full FAT `FsDomain` replacement fencing is unsupported by the current TCB; VFS and block-domain replacement scenarios pass.
- The llama2 compatibility scenario requires optional external model files not committed to the repository.
- Full open-unlinked and atomic replacement semantics remain deferred per the stage goal change.
- VFS domain host unit tests are not runnable because the dependency chain includes RISC-V inline assembly; they were left out in favor of RISC-V integration scenarios.

## Next stage and long-term direction

The next planned stage connects read-only file-backed `mmap(MAP_PRIVATE, PROT_READ)` faults to these VFS cache pages, with mapping lifetime and revocation rules. Existing file-backed faults already read through `KernelFile::read_at`, but mapping-level cache references and invalidation remain to be designed.

The long-term framework collects read and file-fault events in the kernel, publishes access patterns to a customizable user-space policy runtime, routes by file path, and accepts prefetch and eviction recommendations. The first application is reducing embedded small-LLM weight-loading latency. eBPF is a later event-collection option. Swap and LLM KV-cache management are outside this disk file-cache project.
