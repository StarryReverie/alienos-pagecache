# Stage design — Map read-only file cache frames

[Stage goal](goal.md) · [Closeout](summary.md)

## Overview

A lazy `MAP_PRIVATE`, read-only mapping of a cache-eligible regular FAT file installs the VFS-owned cache frame directly in the faulting task's user page table. The virtual region owns file-region metadata and file lifetime; the resident PTE is disposable. Under pressure, the task domain removes resident PTEs while retaining regions, file handles, offsets and protections, and the next access faults the frame back in through the ordinary cache path.

The implementation keeps the shared 256-frame budget. Ordinary reads and file mappings share the same cache entries, fills, loading waiters, generations and victim accounting. A resident borrowed PTE holds no owning `FrameTracker` and exposes only its physical address; it never exposes VFS payload bytes or kernel virtual addresses to Task-domain copy helpers.

## Ownership and interfaces

| Owner | State and responsibility |
|---|---|
| VFS | `PageCache` owns the `FrameTracker` and valid byte count, live/loading/retired generations, mapping tickets per generation, quarantined and revoking generations, ordinary and mapped victim sets, incremental statistics, and the FIFO mapping-capacity waiter queue. `ReadCache` also owns mutation admission, namespace admission suspension and the replacement gate. |
| Task | `AddressSpace` contains a stable instance ID, `VmSpace`, `MMapInfo` regions/slots, and an explicit `PageSlot` per fetched virtual page (`Pending`, `Resident`, `Clearing`, or `Private`). A registry keyed by instance ID resolves revocations without `current_task()`. `BorrowedPage` implements `PhysPage` for a cache PTE with only the physical address and panics if byte access is requested. |
| Kernel/platform | `sys_fence_all_harts` issues the local `sfence.vma` flush and SBI remote fences for the other online harts, excluding the local hart from the remote mask. VFS replacement is serialized in the kernel and fenced by prepare/cancel calls. Online harts are recorded during bring-up. |

Scalar shared interface types live in `src/domain-lib/interface/src/mmap.rs`: `MapRequest`, `MapTicket`, `MappedFrame`, `MapAcquireOutcome`, `RevokeAck`, and revoke status constants. `VfsDomain` adds `vfs_map_acquire`, `vfs_map_release`, `vfs_prepare_replace` and `vfs_cancel_replace`; `TaskDomain` adds `task_revoke_mappings`. Shared-heap `DVec`/`DBox` provide fallible allocation (`try_new_uninit`, `try_from_slice`) for bounded revoke batches. A ticket carries the address-space ID, virtual page, attempt, VFS instance and generation; release and revoke compare the full identity.

## Fault and publication protocol

1. `do_mmap` validates nonzero length, 4 KiB-aligned file offset, checked range arithmetic and a regular file for non-anonymous mappings. File mappings accept only `MAP_PRIVATE` without `PROT_WRITE` or `PROT_EXEC`. `MAP_FIXED` overlap is checked against the full target interval before adding a region. A file mapping records the open file reference, offset and protection and allocates no data frame and performs no file I/O. Anonymous, device and executable paths retain their existing handling.
2. On a file-region load/store fault, `do_load_page_fault` validates access against the region protection and either accepts an existing resident slot/PTE or reserves a `Pending` slot under `address_space.mmap`. The pending record captures a fresh monotonically allocated attempt, `MapRequest { space_id, vaddr, attempt }`, region start/version and file offset. Faults on a `Pending` or `Clearing` slot wait and retry; stale resident slots are removed before retry.
3. Outside the mapping lock, Task calls the file's `map_acquire`. VFS validates the FAT regular-file identity, page alignment, admission policy and current EOF, then either reuses a ready cached generation by inserting a ticket, waits for an in-flight fill/admission, or admits a loading slot. A missing key uses the ordinary victim set first and a mapped victim second. The single-flight loader validates backend short reads and EOF, zero-fills the tail, and after publication inserts the mapping ticket under the cache lock. A rejected/stale fill returns no reusable ticket.
4. Back in Task, the exact pending attempt, region start/version, file offset and current region version/file identity are checked under the same mapping lock used by revoke and install. Only then does `install_borrowed_pte` map the supplied physical address read-only/user into `VmSpace`, and the slot changes from `Pending` to `Resident` in that critical section. On mismatch, installation failure or cancellation, the pending slot is removed and the exact ticket is released outside the lock.
5. A revoke that races an acquisition cancels a matching `Pending` slot; a delayed acquire response then fails the pending match and cannot publish a PTE. If installation wins, revocation observes `Resident`, changes it to `Clearing`, removes the PTE and fences. A subsequent remover joins the existing clearing operation. The clearing record is retained when a fence fails.

## Borrowed PTEs and user copies

`BorrowedPage` contains only `PhysAddr`; its byte and atomic accessors panic so a borrowed cache frame can never be read or written through `VmSpace`'s `PhysPage` interface. `VmSpace` uses it only for mapping/PTE operations. `clone_vm_space` skips resident borrowed pages selected from the parent mapping metadata; a fork child faults independently and obtains its own ticket.

Task user-copy paths dispatch before `VmIo`:

- `read_bytes_from_user` clones matching region metadata, and for file-backed regions reads current file bytes through the open file's VFS `read_at` path in bounded 64 KiB requests, zero-filling short tails and respecting read permission. Other regions continue through `VmSpace::read_bytes`.
- `write_bytes_to_user` rejects file-backed regions with `EFAULT` because such mappings are read-only.
- File-region copies snapshot metadata without holding locks across VFS calls, and never dereference a borrowed `PhysPage` as backing bytes.

## Mapped-page reclaim and invalidation

`PageCache` maintains two recency-ordered victim sets: `victims` for ready unpinned pages without mapping tickets, and `mapped_victims` for ready unpinned pages with mapping tickets. A temporary read/fill pin removes a page from victim selection; releasing the final pin restores it to the appropriate set. Mapping tickets alone leave a page reclaimable through `mapped_victims`.

On an admission miss:

1. `admit` first tries the ordinary victim set. If capacity is occupied only by mapped or unpinned-pin reasons, `map_acquire` selects a mapped victim with `begin_revoke_mapped_victim`: the live entry becomes a zero-pin retired entry, its generation is marked `revoking`, and its current tickets are snapshotted while the cache lock is held.
2. `revoke_tickets` cuts the snapshot into batches of 32 tickets, allocates each shared `DVec` fallibly before invoking `TaskDomain::task_revoke_mappings`, and fails with `ENOMEM` before detaching PTEs if batch storage cannot be allocated. Task allocates the acknowledgment vector fallibly as well.
3. For each ticket, Task resolves the target `AddressSpace` by instance ID and performs `revoke_ticket`: cancel a matching pending acquisition, or move a resident slot to `Clearing`, remove the PTE, issue `fence_all_harts` and then clear the slot. Fence failure returns `REVOKE_PENDING_FENCE` and leaves the `Clearing` slot in place; VFS quarantines the generation and returns `EIO`.
4. After Task acknowledges, `finish_revoke_generation` removes the generation's tickets and revoking/quarantined markers and frees the retired frame only when its temporary pin count is zero. The frame charge remains in the resident/retired accounting until that point.

Unsatisfied mapping admissions wait with `yield_now` retry. `MapWaiterGuard` maintains a FIFO `map_waiters` queue; an older queued waiter blocks new admissions until it is served, and freed capacity is rechecked before a new fill starts. The queue entry is removed on drop. When all capacity is temporarily pinned or revoking, the waiter remains queued until the pin releases or revoke completion makes progress. Ordinary read admission uses the existing kernel wait/wakeup ticket path and bypasses admission when no ordinary victim is available.

Writes and truncation call `page_cache::mutate` before the backend operation. It increments the mutation count, bumps the trace epoch, collects affected generations (including tail pages for extension/shrink via the caller's range), revokes their mapping tickets, invalidates the live entries, finishes revoked generations and keeps admission bypassed for the operation's lifetime; `Mutation::drop` re-enables admission and wakes waiters. Backend failure still drops the guard. `namespace_mutation` marks FAT admission permanently suspended, revokes all generations, invalidates all cache pages and returns the guard; a failed revoke quarantines generations and leaves admission suspended. Ordinary reads on suspended/uncertain files fall back to the backend. `map_acquire` returns `MapAcquireOutcome::Fallback` for non-FAT, non-regular, uncertain-identity or namespace-suspended files; Task then uses its existing private-frame copy path with its own `Private` slot.

## Address-space lifetime and replacement

`AddressSpace::new` assigns a monotonic instance ID and registers a weak reference in `SPACES`; `lookup` upgrades it for revocation. Non-`CLONE_VM` `fork` clones page-table contents through `clone_vm_space` skipping borrowed resident virtual pages, and clones regions without slots. `CLONE_VM` shares the `Arc<AddressSpace>`, registry and mapping metadata.

Partial `munmap` splits regions, adjusts the right-hand file offset, cancels/clears affected slots, removes PTEs, fences once if resident mappings were present, and releases tickets. `teardown_mappings` takes all regions and slots, removes resident/clearing PTEs, fences once when tickets exist, and releases those tickets; `reset` uses it for `exec` before installing a new VM space and empty mapping metadata. `AddressSpace::drop` removes the registry entry and tears down remaining mappings when the last task reference disappears.

`do_mprotect` rejects write or execute upgrades on file regions, splits regions with adjusted file offsets, and revokes affected resident file pages before applying the new protection; `PROT_NONE` therefore removes resident PTEs and later read restoration faults them back. Untouched file pages remain lazy. `MAP_FIXED` overlap and invalid file modes fail before modifying existing regions or PTEs.

In `sys_update_domain`, a serialized VFS replacement branch calls `vfs_prepare_replace` before creating/swapping domains. `prepare_replace` returns `EBUSY` if replacement is already prepared, a mutation is active, mapping waiters exist, admission is `Replacing`, or `PageCache::can_replace` finds any loading slot, retired entry, ticket, quarantined generation, revoking generation or pin. Otherwise it saves admission, sets `Replacing`, and invalidates ordinary ready cache pages so the old instance has no live state to leak. Creation or proxy-replace failure calls `vfs_cancel_replace`, which restores the saved admission; successful replacement installs the new domain. Outstanding mapped frames therefore reject replacement and leave their mappings usable.

## Fault failure behavior

The user-trap page-fault path calls `TaskDomain::do_load_page_fault` and no longer panics on an unsatisfied mapping error. On error it prints `PAGE_FAULT_FAIL` with the error/address/access and calls `do_exit(139)`, using the normal task-exit path to remove the faulting task and release its references. A `CLONE_VM` sibling remains alive with its shared address space and mappings; the address space tears down only when the last task holding it exits. Full user-space `SIGSEGV`/`SIGBUS` delivery remains future work.

## Test observations and verification

Acceptance uses the [testing rule](../../rules/testing.md): normal guest `open`, `read`, `mmap`, `munmap`, `mprotect`, `write`, `truncate`, `fork`, process exit and file namespace operations through the real VFS/FAT/Task path. No physical address is exposed to guest programs.

The existing `page-cache-trace` feature remains the only test-build feature. Its existing fill/hit/reject lines, incremental stats snapshots and path-armed hooks (`io`, `alloc`, `frame`, `mutate`, `hit`, `stats`, `cap1`, `pause`, `failure`, `beforewait`) are reused by the mmap scenarios. The trace reports opaque page indices and counters, not physical addresses; the implementation did not add separate frame-ID/generation/ticket/fence trace events. Behavior-specific pytest files under `tests/qemu/page_cache/` cover basic mapping, sharing, partial unmap, bounds, protection, mutation, pressure, waiter progress, SMP aliases, failure recovery and VFS replacement. Sharing and lifecycle parameterize 1, 2, 4 and 8 harts; pressure and cross-hart alias scenarios run on the trace SMP-2 image. `dvfs map-reject` and the existing `test_vfs_domain_load` cover mapped replacement rejection and quiescent replacement respectively.

## Significant design revisions

Initial design for review proposed anchoring the protocol in existing VFS/Task/kernel/platform paths, non-owning borrowed PTEs, task-level copy dispatch, non-panicking fault termination, bounded revoke batches and mapped-victim reclaim.

2026-12-31 design review: anchored ownership, ticket, victim, mutation, replacement and lifetime protocols in the existing VFS cache, Task mmap, page-table, trap and platform paths; chose non-panicking task termination for unsatisfiable faults and Task-level range dispatch for file-mapped user copies instead of changing the external vmspace crate.

2026-12-31 closeout: VFS replacement preparation checks only active mapped/cache work (`can_replace` plus mutations, waiters and replacing state) and drops ordinary ready cache pages after closing admission, rather than requiring the entire cache empty. Reason: requiring ordinary cached reads to be absent rejected the existing quiescent `dvfs` VFS replacement flow. Impact: mapped tickets/loads/pins still return `EBUSY`, while quiescent replacement remains compatible.

2026-12-31 closeout: mapping-capacity waiters use the FIFO `map_waiters` queue with `yield_now` retry and reservation gating; no new blocking wait primitive was added to the mapping path. Reason: reuse the existing fault progress path and bound implementation scope. Impact: progress under pressure and pinned-capacity scenarios pass; sleeping mapping waiters remain a future optimization.

2026-12-31 closeout: test observations remain existing fill/hit/reject and stats counters plus hook-driven guest behavior; separate frame-ID/generation/ticket/fence trace events were not added. Reason: behavior tests and code review distinguish sharing, pressure, mutation, failure and replacement without exposing physical addresses. Impact: some protocol-internal observations (per-ticket revocation, remote fence acknowledgments, frame-ID identity) are code-review-verified rather than separately trace-verified; recorded in the closeout as partial criteria.
