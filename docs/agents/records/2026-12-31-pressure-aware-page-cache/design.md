# Stage design — Pressure-aware file page cache

## Overview

Keep one VFS page index and one frame per file-page generation. Separate the active read-cache quota from physical headroom for mapped pages. The kernel decides whether a new cache allocation can consume a frame. VFS decides which file pages can release one. A sleepable worker connects the two even when no process is touching a mapped file. The expected behavior and acceptance workloads are in the [stage goal](goal.md).

## Ownership and capacity transitions

Current `PageCache::admit()` compares ready, loading and retired counts with one capacity and can reuse an evicted frame directly. `lookup_for_map()` and `add_ticket_for_page()` already move the first mapped page between victim indexes. Make acquisition and release of the first/last ticket the single accounting transition for all paths, including a mapping joining a read-initiated fill. See [cache bookkeeping](../../../../src/domains/common/vfs/vfs/src/page_cache/bookkeeping.rs).

| Event | Charge and disposition |
|---|---|
| Read miss | Reserve one active slot before starting I/O. At 256 slots, reuse an eligible active victim or use the existing transient-pin read fallback. Read-ahead or a streaming read cannot displace a healthy mapped working set. |
| Mapping miss | Reserve a load for the key, then request one physical cache frame. Untouched virtual pages consume no file-cache reservation. Concurrent reads and faults join the same load. |
| First mapping ticket | Transfer a live active frame to the mapped class under the cache lock and release its active slot. A read hit or additional alias leaves its class unchanged. |
| Last ticket | Admit the frame to the active class only if a slot is available and global reclaim is idle. Otherwise detach it for release. A short-lived read pin defers the physical release. |
| Mutation, revoke or failure | Cancel unused reservations. Retain the generation's physical charge through retirement and fencing. Keep uncertain fence outcomes quarantined. A delayed ticket release cannot change a newer generation. |

Track logical reservations separately from physical frames. Partition physical charges by lifecycle (allocated loading, active ready, mapped ready, retired including quarantined), and report quarantine as a subset. During a transfer or pending destructor retain a charge until ownership passes to another generation or the physical free completes. An active reservation without a frame consumes quota but contributes zero resident bytes. Pending map attempts that fail before ticket installation must relinquish their mapped-load reservation or convert to an available active slot.

## Physical allocator and watermarks

Initialize managed capacity from the usable allocator range after platform and allocator reservations. Use actual rounded allocation sizes at the physical allocator boundary. Today both `alloc_frame_trackers()` and kernel `FrameTracker::drop()` call the allocator directly. Route them and the raw frame/page paths through common accounting updated under the allocator lock. Kernel heap capacity is separate. The domain bridge must continue to register and remove successful allocations in `DOMAIN_RESOURCE`. See [physical allocator](../../../../src/base/mem/src/frame.rs) and [domain allocation bridge](../../../../src/kernel/src/domain_helper/syscall.rs).

Initial tuning values, in frames:

```text
low  = max(64, ceil(managed / 64))
high = max(low + 32, ceil(managed / 32))
```

Validate `0 < low < high < managed` at setup. Report both thresholds and permit deterministic overrides in test images. Stop net cache growth when a one-frame allocation would leave fewer than `low` free. Perform that check and the allocation in one critical section. Extend the domain allocator interface with a cache-specific fallible operation distinguishing success, reserve denial and actual allocation failure. Other consumers can use the reserve. A successful allocation reaching the low watermark, a denied cache allocation, or an unsatisfied ordinary single-frame request records pressure. Latch it until the free count recovers to `high` or the worker reports no progress. Do not permanently suppress future progress when free memory stays low.

## Notification and reclaim execution

Use one sleepable reclaim task. The Task domain already creates a yielding test kernel thread in [task initialization](../../../../src/domains/common/task/task/src/init.rs). Replace that demonstration loop with a registered worker after VFS is callable. The kernel owns the pressure sequence, worker registration and completion sequence. Registration samples existing pressure. A worker compares the sequence and condition before parking; publication marks pending work before wakeup. Ignore duplicate wakeups, handle wake-before-park, and unregister before reusing a worker identity. Existing scheduler primitives are in [the scheduler](../../../../src/kernel/src/task/scheduler.rs).

The allocation fast path records an event without heap allocation or a domain call. Dropping the allocator lock alone does not prove scheduling is safe: an outer caller can hold a scheduler or page-table lock. Deliver the pending wake at a scheduler-safe point (including timer/idle processing), outside unrelated locks. Cache hits need no pressure query.

1. The worker samples free memory and requests up to `min(high - free, 32)` physical frames per batch while below target. Acquire the current VFS proxy for the operation. Include the whole batch in the VFS replacement barrier.
2. Pop eligible clean active pages from the existing victim index first. Then select mapped victims from the mapped index. Close ticket admission, revoke aliases, wait for all relevant TLB acknowledgments and release the last pin before freeing. Never hold the allocator lock or the cache lock across callbacks, fencing, waits or frame destruction.
3. Bound temporary space in **tickets** as well as **frames**. Currently `begin_revoke_mapped_victim()` collects every alias into a `Vec` before chunking. Keep a revoking generation discoverable and copy at most one preallocated ticket batch at a time. Remove acknowledged tickets under lock, tolerate concurrent unmaps using exact ticket identity, and finish only when all translations are clear. Prior to enabling pressure reclaim, audit downstream task/fence paths for allocation proportional to alias count.
4. Return actual frames freed and a reason for partial completion (temporarily pinned, no victims, replacement busy or fence error). A frame transferred to a new cache load counts as internal reuse, never as an allocator return. Resample global free memory after each batch. Another consumer can use a returned frame immediately.
5. Yield between productive batches. With temporary blockers, park until pin release, load completion or another eligibility change. With no reclaimable cache, complete the request without spinning. Re-arm when a new eligible generation appears or fresh demand arrives. A fence error preserves the physical charge and wakes affected waiters with a real error.

## Foreground demand and progress

A cache hit remains usable during pressure. For misses, separate allocation of a new frame from zero-net-growth reuse of an eligible frame. Prefer physical repayment to pending external demand. After a reclaim round, re-evaluate external requests and give queued faults a fair opportunity to reuse frames under persistent pressure. Preserve FIFO admission among competing mapped faults. No waiter retains a victim-blocking read pin or an unused physical frame while waiting for a slot.

Only a verified sleepable single-frame caller may wait for reclaim and retry an ordinary allocation. Audit the actual anonymous-memory entry point: the existing eager mapping path can hold Task mapping locks during allocation, and the VFS worker needs Task to revoke PTEs. Reserve the address range, release locks before allocating/waiting, then revalidate and install or roll back on conflict. Propagate resource errors with partial allocations released. An allocation from interrupt context, a page-table critical section or the worker itself cannot recursively wait for reclaim. If a completed round has no recoverable frame and no outstanding release, return failure. Keep hardware fragmentation and high-order requests outside the single-frame progress guarantee.

## Verification and rollout

1. Land physical accounting, reserve-aware allocation and event delivery. Compare alloc/free deltas at quiescent points, including kernel tracker destruction and domain teardown. Verify crossing and wake-before-park on SMP.
2. Add quota transitions and tests for read-first/map-first sharing, multiple aliases and the final unmap. Reuse the current 520-page fixture with sufficient RAM. Its reverse pass should now incur zero capacity refaults. Preserve the previous eviction scenario by driving actual pressure in a separate run. See the [current pressure test](../../../../tests/qemu/page_cache/test_mmap_pressure.py).
3. Enable the worker, bounded reverse-map iteration and safe external wait/retry together. Run the idle-mapper/anonymous-consumer experiment. Prefill a deterministic file on disk; avoid holding a file-sized expected-data buffer in the guest. Log free memory after startup, after mapping, at the first trigger, at each batch completion and after releasing external demand.
4. Run two QEMU RAM sizes and verify distinct **allocator-reported managed sizes** before comparing them. Choose data files and FAT image sizes large enough to reach the low watermark; avoid exhausting disk space first. Record managed frames, both watermarks, non-cache usage and peak resident file bytes. Use phase counter deltas for quota eviction, mapped pressure revoke, mutation invalidation, refault, reuse, actual release and no-progress rounds. Report the triggering allocation size to explain any overshoot.
5. Exercise demand beyond available RAM, aliases on different harts, pin release, cancellation/error paths and VFS replacement. Run the affected RISC-V pytest suites and compatibility workloads. A controlled trace hook may expose state or delay a transition; the pressure acceptance workload must consume real guest physical frames.

## Test organization and implementation slices

Test files follow the [testing rule](../../rules/testing.md) behavior categories:

- `tests/qemu/memory/` with the `memory_suite` marker and a separate `memory` guest binary covers physical frame accounting, watermark overrides, pressure crossing, worker wake/park behavior, active/mapped release ordering for an idle mapper, anonymous-demand wait/retry/rollback, and working sets larger than available RAM.
- `tests/qemu/page_cache/` keeps file-cache quota transitions, read-first/map-first sharing, the 520-page mapped working set with zero capacity refaults under headroom, bounded mapped-victim ticket revoke, alias lifetime and file-fault retry under persistent pressure.
- `tests/qemu/domains/` covers VFS replacement during reclaim; existing domain load/replacement tests remain there.

The implementation slices are expected to land as coherent commits with their behavior tests and stage-state updates:

1. Account every physical allocator path, expose cache-specific allocation outcomes, watermarks, pressure state and deterministic test overrides.
2. Separate active read-cache quota from mapped frame charges and implement first/last-ticket, reservation, retirement and quarantine accounting.
3. Add the second QEMU memory profile, manifest/harness memory selection and any required pressure FAT image; update build-system tests and test layout documentation.
4. Add kernel pressure wake/worker registration and reclaim active cache pages through the parked worker.
5. Extend the worker to mapped victims with bounded ticket batches, batch fencing, quarantine/error propagation and the VFS replacement barrier; classify replacement-during-reclaim tests under `tests/qemu/domains/`.
6. Add sleepable ordinary single-frame wait/retry, external-demand priority and safe anonymous mapping reserve/install/rollback.
7. Retry queued file faults under persistent pressure with FIFO fairness and bounded retries, and complete the pressure workload coverage.
8. Run the full affected QEMU/build suites and close out with measured thresholds, releases, limitations and links.

## Significant design revisions

Initial proposal. The watermark values and batch size are starting parameters. Record measured values and reasons for adjustments at acceptance.

- 2027-01-01: The 18,000-page beyond-RAM traversal exhausted the fixed 64 MiB kernel heap around 10,430 fills because the separate `cache_blk` block-device cache held up to 16,384 4 KiB pages (64 MiB as 8 x 512-byte shared-heap DVec sectors). Bound `MAX_BLOCK_CACHE_FRAMES` to 2048 (8 MiB) in both cache_blk implementations. This preserves the 520-page working set plus FAT metadata while leaving kernel-heap headroom; block-cache pressure reclaim and dynamic page-backed kernel/shared heaps remain separate follow-up work.
