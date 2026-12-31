# Stage design — Pressure-aware file page cache

[Stage goal](goal.md) · [Closeout](summary.md)

## Overview

Keep one VFS page index and one physical frame per file-page generation. The active read cache is bounded at 256 slots; clean mapped file pages use spare physical frames up to the frame allocator's safety reserve. The kernel decides whether a cache allocation can consume a frame, VFS decides which clean file pages can release one, and a sleepable Task reclaim worker connects the two even when no process touches a mapped file. The implementation and acceptance evidence are summarized in the [closeout](summary.md).

## Ownership and capacity transitions

`PageCache` in `src/domains/common/vfs/vfs/src/page_cache/bookkeeping.rs` owns live entries, loading slots, retired entries, active/mapped victim indexes, mapping tickets, `revoking` and `quarantined` generations, a `generation_keys` index, and incremental statistics. `ReadCache` owns mutation admission, mutation epoch, replacement preparation and the FIFO map-waiter queue. `Admit::Reserved` returns a single-flight loading slot; acquisition and release of the first and last mapping ticket is the accounting transition between active and mapped classes.

| Event | Charge and disposition |
|---|---|
| Read miss | Reserve one active slot before starting I/O. At 256 slots, reuse an eligible active victim; otherwise bypass or fall back to the backend without displacing a healthy mapped working set. |
| Mapping miss | Reserve a mapped load for the key, then request one physical cache frame through `try_alloc_cache_frames`. Untouched virtual pages consume no file-cache reservation. Concurrent reads and faults join the same loading generation. |
| First mapping ticket | Transfer a live active frame to the mapped class under the cache lock and release its active slot. Additional aliases leave the class unchanged. |
| Last ticket | If no other ticket remains, reactivate the page into the active class when a slot is free and reclaim is idle; otherwise detach and release it. A temporary read/fill pin defers physical release. |
| Mutation, revoke or failure | Cancel unused reservations. Retain the generation's physical charge through retirement and fencing. Resource failures restore mapped victims using a mutation epoch when safe; uncertain fence outcomes remain quarantined. A delayed ticket release cannot change a newer generation. |

Physical charges are tracked separately from logical reservations: active ready, active loading, mapped ready, mapped loading, allocated loading, retired and quarantined. `resident_pages = ready + allocated_loading + retired.len()`. A loading reservation without a frame contributes zero resident bytes.

## Physical allocator and watermarks

`FrameAllocatorState` in `src/base/mem/src/frame.rs` serializes allocation, free, watermark updates and accounting under `FRAME_ALLOCATOR`. All frame allocation paths (kernel `FrameTracker`, basic-domain `FrameTracker`, raw domain page/frame syscalls) route through this state and the kernel `DOMAIN_RESOURCE` bridge.

Watermarks are computed from allocator-managed frames:

```text
low  = max(64, ceil(managed / 64))
high = max(low + 32, ceil(managed / 32))
```

`0 < low < high < managed` is validated at initialization; test images can override them through `set_frame_watermarks_for_test`. `try_alloc_cache_frames` performs the reserve check and allocation atomically, returns `Frame`, `ReserveDenied` or `Exhausted`, and records pressure when a cache allocation would leave fewer than `low` free. Ordinary `try_alloc_frames` can use the reserve and records pressure on a low-watermark success or failed single-frame request. Pressure latches on `false -> true`, increments the allocator wake sequence, latches `last_request`/`last_free_before`/`last_free_after`, and clears when free recovers to `high` or the worker reports no progress.

Kernel heap capacity remains separate: the fixed 64 MiB `TalcAllocator` backs shared-heap allocations and internal kernel allocations. Dynamic page-backed kernel/shared heaps and pressure-aware block-cache reclaim remain follow-up work; the separate block-device cache is bounded to 2048 4 KiB pages (8 MiB) so large file traversal leaves kernel-heap headroom.

## Notification and reclaim execution

The kernel `memory_pressure` coordinator (`src/kernel/src/memory_pressure.rs`) tracks the registered Task worker TID, `LAST_WAKE_SEQUENCE`, and external waiter TIDs with a pending flag. The idle scheduler loop calls `pump()`, which samples the wake sequence before checking the pressure latch so a concurrent latch/sequence update cannot be swallowed; duplicate wakeups are safe, and wakeup publication precedes parking. When the latch clears (`!pressure_latched`) and external waiters are pending, `pump()` wakes them directly so free recovery outside the worker cannot strand demand. `register_worker` samples the existing pressure sequence; no worker identity reuse occurs.

The Task reclaim worker (`kthread_pressure_worker` in `src/domains/common/task/task/src/init.rs`) samples allocator statistics, requests `min(high - free, 32)` frames per batch while pressure is latched, and calls `vfs_reclaim_batch` through the current VFS proxy. It yields after productive batches, parks on temporary pins, and calls `pressure_no_progress()` (clearing the latch and waking external waiters) when no progress is possible.

`reclaim_batch` in `src/domains/common/vfs/vfs/src/page_cache.rs` is covered by a `ReclaimingGuard` that clears the VFS replacement barrier on every exit path:

1. Eligible clean active pages are selected first from the active victim index. Their frames are dropped outside the cache lock and counted as `active_pressure_releases`.
2. Otherwise `begin_revoke_mapped_victim` moves one unpinned mapped generation to retired/revoking and returns it. At most 32 tickets are copied per batch into a preallocated `Vec` and a fallible shared `DVec`; each batch is sent to `TaskDomain::task_revoke_mappings`.
3. Task resolves each target `AddressSpace` by instance ID. A matching pending slot is cancelled without a fence; a resident slot becomes `Clearing`, its PTE is unmapped, and a single full-hart fence is performed per batch. A pre-existing `Clearing` slot also requires a fence because an earlier fence failure may have left stale translations. If `vm.unmap` fails, the resident slot is restored and the ticket is reported as pending fence instead of acknowledged. Successful fences remove clearing slots; fence failure reports `REVOKE_PENDING_FENCE` and leaves clearing records for later release.
4. VFS acknowledges `REVOKE_OK`/`REVOKE_MISSING` tickets under the cache lock even when a batch also contains pending-fence tickets. A pending fence quarantines the generation and returns `RECLAIM_FENCE_ERROR`; successful completion removes the generation's tickets/revoking/quarantine state and frees the retired frame only when its pin count is zero, counting `mapped_pressure_releases`.
5. Resource errors before task revocation do not quarantine: VFS restores the mapped victim into the victim index when the mutation epoch is unchanged, otherwise quarantines conservatively. `quarantine_generation` removes the active `revoking` marker and retains the physical charge; mapping acquisition falls back for quarantined keys, and releasing the last ticket clears dormant quarantine and the retired page.
6. Concurrent user unmap/teardown can remove tickets while a generation is `revoking`, but `release_mapping`/`release` do not remove the retired frame while revoking; the worker finishes ownership and releases/accounting remains balanced. The worker never holds the cache lock or allocator lock across Task calls, fencing, waits or frame destruction.

## Foreground demand and progress

Cache hits remain usable during pressure. For misses, normal reads allocate frames through the active cache path; mapped file faults use `map_acquire` and a mapped-class reservation. `read` and `map_acquire` are logically separated:

- `read` falls back to the backend on `LoadOutcome::NoFrame`, using `read_backend` or `read_backend_rest`, so ordinary reads do not fail merely because cache reserve is unavailable. If frames cannot be allocated while pressure is latched, `load_page` returns `NoFrame` instead of panicking.
- `map_acquire` retries `NoFrame` under pressure with a FIFO `map_waiters` queue, bounded at 4096 retries, and returns `ENOMEM`/`EBUSY` when progress is impossible. The Task fault retry path clears its stale pending slot on `MapAcquireOutcome::Retry` before yielding and retrying.
- Load completion and load failure notify reclaim eligibility when pressure is latched, so a worker parked behind a loading blocker can resume.
- Anonymous `do_mmap` reserves the region without holding locks across allocation, allocates pages through `FrameTracker::try_new_wait(1)`, then revalidates the region version and rollback/release semantics before installing. `try_new_wait` registers an external pressure waiter, waits via `wait_now` while free is zero and pressure is latched, wakes on worker progress/no-progress/free recovery, bounds rounds at 4096, and removes its waiter on exit.
- Writes, truncation and namespace mutations revoke mapping tickets in bounded 32-ticket batches using a cursor over `tickets` (`next_ticket_batch`) instead of materializing all tickets. Mutation failure quarantines only uncertain fence/task outcomes; non-quarantine resource failure leaves live entries usable and restores namespace admission when unchanged. `prepare_replace` rejects active mapped/cache work, mutations, waiters and reclaiming state with `EBUSY`; `cancel_replace` restores saved admission; successful replacement invalidates remaining ordinary ready pages.

## Verification and test organization

Tests use RISC-V QEMU guest operations through production `open`, `read`, `mmap`, `munmap`, `write`, `truncate`, fork, process and namespace interfaces. The existing `page-cache-trace` feature provides fill/hit/reject and stats/memory/watermark trace plus path-armed hooks (`pause`, `mutate`, `hit`, `cap1`, `frame`, `io`, `alloc`, `stats`, `memstats`, `watermark`, `watermarkrel`, `reclaimpause`, `reclaimrelease`, `reclaimwait`, `reclaimdone`, `mappedpause`, `mappedrelease`, `mappedwait`, `revokefail`). Production builds compile hooks out.

- `tests/qemu/memory/test_frame_accounting.py` covers allocator accounting/watermarks, managed profiles (2048 MB vs 256 MB), reserve denial with backend read fallback, and guest memory modes in `src/user/musl/ftest/src/bin/memory.rs`.
- `tests/qemu/memory/test_pressure_reclaim.py` covers active then mapped reclaim, bounded alias revoke, anonymous wait/retry beyond initially free memory, idle mapper phase ordering/refault, 18,000-page beyond-RAM traversal, in-flight unmap race and fence-failure quarantine/release.
- `tests/qemu/page_cache/` retains quota transitions, 520-page mapped pressure, read/mapping sharing, mutation/namespace coherence, waiter/SMP and failure tests; `test_mmap_mutation` now covers 60 aliases across two generations.
- `tests/qemu/domains/test_vfs_replace_during_reclaim.py` covers replacement rejection during paused reclaim and acceptance after completion.
- Build/test layout documentation is in `tests/README.md`; `build-system/make_pattern.py` generates the deterministic 18,000-page file for `qemu_disk_pressure.img`.

The full results and per-criterion evidence are in [summary.md](summary.md).

## Final implementation slices

1. Physical frame accounting, watermarks, pressure latch/sequence, cache-specific allocation outcomes and statistics hooks.
2. Active/mapped quota classes, ticket transitions, reservation/retirement/quarantine bookkeeping and generation index.
3. Low-memory QEMU profile, pressure FAT target and build-system coverage.
4. Kernel pressure coordinator and sleepable worker reclaiming active cache pages, including wake pump and external waiters.
5. Bounded mapped-victim revoke batches, per-batch Task fences, Clearing fence correctness, quarantine lifecycle and replacement barrier.
6. Sleepable anonymous single-frame wait/retry and safe mmap reserve/revalidate/rollback.
7. Persistent-pressure file-fault retry/FIFO fairness, backend read fallback, stress/race/fence coverage and `cache_blk` cap.

## Significant design revisions

Initial proposal. The watermark values and batch size were starting parameters.

- 2027-01-01: The 18,000-page beyond-RAM traversal exhausted the fixed 64 MiB kernel heap around 10,430 fills because the separate `cache_blk` block-device cache held up to 16,384 4 KiB pages (64 MiB as 8 x 512-byte shared-heap DVec sectors). Bound `MAX_BLOCK_CACHE_FRAMES` to 2048 (8 MiB) and shared one constant between cache_blk variants. This preserves the 520-page working set plus FAT metadata while leaving kernel-heap headroom; block-cache pressure reclaim and dynamic page-backed kernel/shared heaps remain separate follow-up work.
- 2027-01-01 closeout review: Fixed pressure pump lost-wake by sampling the wake sequence before latch checks and added external-waiter waking on latch clear/free recovery. Fixed mapped reclaim lifetime races by guarding `revoking` transitions in `release_mapping`/`release`, adding `ReclaimingGuard`, restoring mapped victims on resource failure with mutation-epoch validation, and separating dormant quarantine from active revoking. Fixed missing fences for `Clearing` Task slots and `vm.unmap` failure handling. Fixed quarantine mapping-fault spin by falling back quarantined keys and clearing dormant quarantine on last ticket release. Separated resource errors from uncertain fence errors and replaced all-ticket mutation snapshots with bounded cursor batches; added `generation_keys` to remove O(N) ticket-release scans. These fixes are folded into the original stage commits; detailed evidence and remaining partial acceptance items are in [summary.md](summary.md).
