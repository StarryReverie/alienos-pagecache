# Stage design — Map read-only file cache frames

## Overview

A file region describes what a virtual address means. Its resident PTE is disposable. Under pressure the task domain removes the PTE while retaining the region, its file handle, offset and protections. The next load takes the ordinary file fault again. The [goal](goal.md) requires this to work even when every resident frame has aliases. Keep the existing 256-frame budget for this stage.

Today `do_load_page_fault` in `task/src/syscall/mmap.rs` calls `ShimFile::read_at` and copies a shared buffer into a fresh owning frame. VFS already stores `PageInfo`, a generation, a valid length and the sole owning `FrameTracker` in its cache bookkeeping. Reuse that frame and the existing fill/wait path. Do not construct an owning frame tracker from the returned physical address.

This revision anchors the protocol in the existing VFS, Task, kernel, and platform code and records the supporting changes those paths need.

## Current code and required supporting changes

### VFS page cache

`vfs/src/page_cache.rs` and `vfs/src/page_cache/bookkeeping.rs` already provide a bounded cache with generations, single-flight loading, waiter tickets, retired entries and ordinary victim ordering. They do not track mapping references: `PageCache::admit` returns `Full` when no unpinned ordinary victim exists, and `read` bypasses to the backend. `Mutation` only counts active mutations and invalidates cached pages; it does not revoke PTEs or wait for TLB fences. Namespace mutation suspends admission after the change and is therefore the existing permanent-uncertainty signal.

Extend `bookkeeping.rs` with mapping tickets per generation, a second ordered victim set for ready pages that have mapping tickets, revoking/quarantined states, capacity waiters and frame-charge accounting. Add mapping acquire/release and replacement-preparation operations to `VfsDomain`. Keep all cache state transitions under the existing cache lock; run file I/O, Task callbacks, fences and waits outside it.

### Task mmap and address spaces

`Task.address_space` is currently an `Arc<Mutex<VmSpace<VmmPageAllocator>>>`, `MMapInfo` is a `Vec<MMapRegion>` owned by `Task`, and `Task.mmap` is shared by every clone, including non-`CLONE_VM` forks. `do_munmap` only accepts a complete region, `do_mprotect` does not split regions or validate ownership, and `do_execve` replaces `VmSpace` without draining the old mapping state. `do_exit` also has no address-space teardown.

Introduce a shared `AddressSpace` object containing a stable instance ID, the `VmSpace`, mapping metadata, page slots and clearing state, with a task-domain registry keyed by instance ID. Move `MMapInfo` into the address space so `CLONE_VM` shares it and `fork` clones only region metadata. Track owners explicitly and tear down the address space when the last owner exits.

`VmSpace`/`VmArea` stores owning `PhysPage` objects and `VmIo` reads their bytes through `PhysPage::as_bytes`. A borrowed cache PTE must not expose VFS frame bytes through that interface. Use a non-owning borrowed page wrapper for PTEs and handle file-mapped ranges in Task copy paths as described below. `VmmPageAllocator::alloc_frame` must use the fallible frame allocation path so PTE installation failure can be rolled back.

### Kernel, platform, and cross-domain calls

`platform::remote_sfence_vma` exists in the RISC-V SBI wrapper but is not exposed through the platform API and its `SbiRet` error is not checked. Normal secondary-hart startup also does not mark every online hart in `platform::online_mask`; fix bring-up so the fence target set includes every hart that can execute with translations. New harts must start with flushed translations.

The kernel VFS replacement branch in `sys_update_domain` calls `VfsDomainProxy::replace` without checking VFS mapping state. Add prepare/cancel operations and serialize VFS replacement attempts around the proxy replacement. The VFS domain can obtain `TaskDomain` during `init` through `basic::get_domain("task")`, as devfs already does, and invoke a dedicated non-serialized Task revoke entry that does not depend on `current_task()`.

The page-fault trap currently passes only the faulting address and treats a Task fault error with `expect`. Pass read/write fault classification to Task and add a fault-failure path that terminates the faulting task without panicking the kernel.

## Ownership and interfaces

| Owner | State and responsibility |
|---|---|
| VFS | File identity, valid bytes, frame ownership, live and retired generations, admission, victim selection and a set of mapping tickets per generation. A ticket holds one reference until it is explicitly released. |
| Task | File region and open file reference, resident or pending slot per virtual page, PTE edits, address-space registry and lookup by stable instance ID. Threads sharing a page table share this state. |
| Kernel/platform | Synchronous translation invalidation on the local and remote online harts, and fencing the outgoing VFS instance during replacement. |

Add scalar shared interface types in `interface` for a task mapping request (address-space instance, virtual page, unique attempt), a full mapping ticket (also carrying VFS instance and generation), the frame reply (physical address, valid byte count, ticket), revoke acknowledgments, and outcomes for frame, private-copy fallback, or retry. Add a VFS operation on an open file handle taking an aligned file offset and request; it checks EOF and identity, inserts the ticket before returning the physical address, and never exports `kva`, an `Arc`, or a pointer to either domain's tables.

Add generation-checked release on VFS and a Task-domain batch revoke operation taking full tickets. The latter returns completion only after pending cancellation or PTE removal and fencing. Compare full ticket identities even when a virtual address, address-space ID, or VFS generation is reused. Allocate address-space instance, attempt, and VFS instance identities monotonically with checked exhaustion. Use interface-supported shared containers for batches and add fallible shared-container construction so bounded revoke batches can fail with `ENOMEM` before detaching PTEs.

## Fault and publication protocol

1. At mapping creation validate type, alignment, length and checked offset/range arithmetic. Reject unsupported shared or writable regular-file modes and execute upgrades explicitly. Store a strong open-file reference and effective protection in the region. For eligible private read-only mappings allocate no frame and perform no data I/O.
2. On a load fault, under address-space synchronization validate the access and reserve a pending slot with a fresh ticket attempt and the region version. Capture the region version, file reference and offset; release synchronization before entering VFS. Duplicate faults on the same virtual page wait for the pending attempt to finish or cancel. A fault on a present PTE that denies the requested access takes the protection-error path.
3. In VFS use the same file identity, keyed lookup, single-flight loader and zero-filled frame as ordinary reads. Check EOF against current size and mutation state; reject a full page beyond EOF and reject unexpected short backend data before EOF. While holding the cache lock, verify the acquired generation is still live and admission is open, then insert its mapping ticket before returning its physical address. A fill result or waiter token on a retired generation cannot create a new ticket.
4. Back in Task, reacquire address-space synchronization. Install the non-owning read-only user PTE only if the exact pending ticket, region version, file offset and access still match. Commit the resident slot in the same critical section and wake contenders. On cancellation, failed installation or changed region, discard the response and release its exact ticket outside the lock. If the original region disappeared, restart from a fresh lookup. Roll back metadata allocation failures before publishing a PTE; map failure from page-table allocation releases the ticket and clears the pending slot.
5. Revoke and install serialize on the same slot. A revoke that arrives before the acquire response cancels the pending ticket; the delayed response can never install. If install wins, revoke takes the resident path and fences. The Task retains a clearing record through fence completion; another remover joins that completion. A missing ticket is safe to acknowledge only once any previous clearing for it has finished. A canceled response may carry a historical physical address; Task must not dereference it.

Keep file lookup and I/O outside spin locks. Within Task use mapping-state lock then page-table lock for every path touching both. Never call VFS or wait for a fence while holding either lock. Extract work under the VFS cache lock, drop it before Task callbacks, allocation that may block, file I/O or sleeping. Revoke callbacks must finish using Task/kernel state only; the initiating VFS operation consumes the acknowledgment directly. `task_revoke_mappings` must resolve the target address space by instance ID and must not require `current_task()`. No fault may wait for a worker holding the same serialized proxy entry.

## Borrowed PTEs and user copies

Represent a resident borrowed mapping with a non-owning page descriptor containing only the physical address. It holds no `FrameTracker` and does not provide readable or writable backing bytes to Task. Install and remove it through `VmSpace` only for PTE and protection work; `fork` cloning skips borrowed resident pages using the Task mapping metadata and the child faults independently.

Task copy-to-user and copy-from-user paths must dispatch by range before calling `VmSpace::VmIo`:

- Normal anonymous, executable, device and private-copy regions keep the existing `VmSpace` path.
- For file-backed read-only regions, copy-from-user reads current bytes through the region's file handle and VFS read path into the caller's buffer; copy-to-user rejects because the mapping is not writable.
- Respect region protections, partial pages, EOF boundaries, and ranges crossing region boundaries. Snapshot region metadata without holding locks across VFS calls. Never call `PhysPage::as_bytes` on a borrowed cache page.

## Pressure reclaim and invalidation

Maintain two ordered victim sets: ready clean unreferenced pages first, then ready clean pages with mapping tickets. A short-lived read/fill pin excludes a page from selection; mapping references alone keep it eligible in the second set. Update membership on pin, release, map, retire and revoke. Use existing recency order; hardware reads on a resident PTE do not update it. Victim choice takes logarithmic time or better without scanning all tasks, VMAs or cache pages. Reverse lookup and revoke work scale with the selected aliases. Store metadata per resident or pending alias, never per page of an untouched region.

On an admission miss, try the ordinary victim first. If only mapped victims remain, mark one generation revoking under the cache lock, close new ticket admission to it, and retain its frame charge. Snapshot or drain its tickets in bounded batches outside that lock. Task marks each matching resident slot clearing, removes the PTE, and cancels matching pending slots. After publishing PTE writes, issue a local translation fence and synchronous remote translation fences for every other online hart that could hold a translation. Initially use a full flush per batch across all online harts; this also covers prior migration and aliases at unrelated VAs. Use the platform RFENCE operation `remote_sfence_vma`, check its result, and synchronize online-hart membership with bring-up. Future harts must start with flushed translations. Clear negative translation state on PTE installation as required by the architecture.

Only after acknowledgments and the last temporary pin may VFS recycle the frame. Transfer its charge directly to the waiting admission or release it once. Coalesce concurrent reclaim attempts on the same generation. Queue unsatisfied mapping admissions in arrival order and reserve freed capacity for waiting demand before new arrivals. If only temporary pins, loads or ongoing revocations remain, register a capacity waiter and recheck the predicate under the cache lock before sleeping. Wake on every transition that can make progress. Hold no victim-blocking pin while waiting for capacity. Preserve ordinary read bypass for existing transient-pin fallback; when mapped victims are available, reads can request their reclamation too. Saturation alone cannot fail an eligible mapping fault.

Writes and truncates use the same revoke primitive. Before backend mutation, close mapping admission under the mutation guard, invalidate overlapping live/loading generations, revoke mapped aliases and wait for fences. Include the old partial tail on extension and the new partial tail on shrink. Recheck file size and generation after any wait. Reopen admission and wake waiters on success or failure; subsequent faults reload actual backend contents. Namespace suspension drains existing cache-backed aliases. For permanently uncertain identity use the existing private-copy compatibility path with checked EOF and permissions; transient mutation waits and capacity pressure must never select this fallback.

On a failed remote fence keep the frame charged and quarantined and block reuse of the affected virtual slot until a successful fence. Propagate a real platform error and do not report successful revocation or perform a pending write. A retry of the same revoke joins or retries the clearing operation. Use bounded batch storage reserved before detaching PTEs so cleanup can make progress under memory pressure.

## Address-space lifetime and replacement

- Split a file region on partial `munmap`, adjusting the right segment's file offset. Cancel pending attempts and clear only affected resident PTEs. Ordinary unmap also requires a completed fence before releasing the ticket, even when the PTE was the last alias. Keep file references alive across fd close.
- For `fork`, clone file-region metadata into a new address space with a new instance ID, but omit borrowed PTEs from the existing deep page-table clone. Child faults independently and obtains its own ticket. For `CLONE_VM`, share the address-space object and mapping registry with the existing page table. Exec or last-owner teardown blocks new attempts, drains clearing slots, cancels pending work and releases tickets before destroying the page table. Hold retiring address-space state discoverable through acknowledgment; Task exit alone is insufficient to establish last ownership. Track explicit owners and remove the registry entry only after teardown completes.
- Reject overlapping fixed file mappings before editing any region or PTE, checking the full interval. Reject write/execute upgrades on cache-backed regions. Allow read protection restoration or `PROT_NONE` by splitting regions and revoking resident pages before return; untouched pages remain lazy. Since the page-table entry format cannot represent a valid no-permission leaf, `PROT_NONE` removes the resident PTE rather than installing it. Preserve existing private executable loading on its separate path. Reject unsupported writable or shared regular-file modes explicitly after checking current guest compatibility. Keep device and anonymous handling separate.
- In the kernel VFS replacement branch, serialize replacement attempts and prepare the old instance before proxy replacement. Under the same lock as admission, reject outstanding mapping acquisitions, tickets, loads, pins, mutations or revoke work with `EBUSY`; otherwise close admission. New operations cannot acquire old frames while closed. Cancel preparation on every pre-swap failure. Check the ticket's VFS instance on release so a stale release cannot affect a new instance. Verify that quiescent replacement and aborted replacement preserve existing supported behavior.

## Fault failure behavior

Faults that cannot be satisfied by the mapping contract — access at or beyond EOF, a write to a read-only mapping, an invalid protection, or an unrecoverable fill/allocation error — fail the faulting task rather than retrying forever or panicking the kernel. This stage does not implement full user-space signal delivery: terminate the faulting task through the existing exit/cleanup path with a failure status observable by `wait4`, release its slots and tickets, and tear down the address space only when the last owner exits. A `CLONE_VM` sibling remains alive with valid mappings. Keep this as a replaceable fault-failure hook so later SIGSEGV/SIGBUS delivery can replace termination without changing the mapping protocol.

## Trace and test observations

Use the existing `page-cache-trace` feature, not a new build feature. Correlate opaque frame IDs, generations, ticket cancellation, fence completion, frame reuse and refault events; trace IDs never expose physical addresses to user programs. Extend the existing hook-path mechanism for mapping acquisition, reclaim, mutation and delayed release failures. Guest tests use ordinary opens, reads, mmap/munmap/mprotect, fork/clone, write/truncate and user-visible memory accesses; test-only counters and pauses observe the production path. Group behavior-specific tests under `tests/qemu/page_cache/` and parameterize only identical checks across hart configurations. Keep pressure and cross-hart aliases on SMP configurations, and run sharing and teardown on 1, 2, 4 and 8 harts.

## Implementation and verification sequence

1. Add interface ticket/reclamation types and fallible batch containers, platform local/remote fence support and online-hart bookkeeping, VFS ticket bookkeeping and replacement gate, and Task address-space identity/registry structure. Preserve existing ordinary read tests and file-offset semantics.
2. Land the borrowed-page representation, clear/fence state and non-panicking fault-failure path. Connect lazy faults and lifetime operations: ordinary guest opens, reads, mappings and child processes for read-first and fault-first sharing, nonzero offsets, EOF, protections, close, fork, partial unmap, exec and exit; race a paused acquire response with unmap and VA reuse and assert no stale PTE installation.
3. Wire mutation and mapped-victim reclaim before enabling cache-backed mappings by default. Map at least twice capacity and verify per-offset patterns on forward and reverse passes. On distinct harts keep two aliases hot, force a victim frame to serve different data, then revisit both aliases. Check a synchronized guest read after write/truncate, failed fill/allocation, delayed temporary pin release, replacement contention and repeated teardown; verify peak frame charge stays within the budget and ticket/retired counts return to baseline.
4. Extend task copy paths for file mappings, trace hooks and guest test modes. Run the existing page-cache suite, QEMU compatibility and llama2 workloads, and the new sharing/teardown/pressure/SMP scenarios through the current Meson/pytest workflow. Record outcomes against each goal criterion in the stage summary.

## Significant design revisions

Initial design for review. Fixed and active pool limits remain future policy work; mapped-victim revocation, successful forward progress and safe frame reuse are required here.

2026-12-31 design review: anchored ownership, ticket, victim, mutation, replacement and lifetime protocols in the existing VFS cache, Task mmap, page-table, trap and platform paths; chose non-panicking task termination for unsatisfiable faults and Task-level range dispatch for file-mapped user copies instead of changing the external vmspace crate.
