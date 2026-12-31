# Stage goal — Let file mappings use spare physical memory

## Stage name and start date

`pressure-aware-page-cache`, 2026-12-31. Closed (partial) on 2027-01-01; see [summary.md](summary.md).

## Background and expected outcome

The [file mapping stage](../2026-12-31-vfs-mmap-page-cache/summary.md) made clean mapped frames reclaimable. Its 520-page forward/reverse workload exhausted a shared 256-frame limit even with free physical memory. Keep the ordinary read cache bounded at 256 pages. Let mapped file pages grow on demand up to the physical allocator's safety reserve. When another consumer needs that memory, it must be able to obtain it while the process owning the mappings stays idle.

## Scope and boundaries

Cover clean VFS file pages, the common physical frame allocator, background reclaim, and ordinary single-frame demand in a sleepable context. Preserve generation and ticket ownership, cross-hart invalidation, namespace fallback and domain replacement semantics. Contiguous high-order allocation guarantees, kernel heap reclamation, swap, writeback and user-directed policy are separate work.

## Acceptance criteria

- [x] **520-page mapped working set.** With sufficient headroom, warm the existing 520-page mapping and read it in reverse. Check every page's bytes. During the second pass observe zero pressure revocations and zero capacity refaults.
- [ ] **Two-memory-profile controlled growth.** Partial: run the same controlled growth experiment with two different amounts of allocator-managed QEMU memory. Before the first pressure event, growth continues beyond 256 pages. At the trigger, free memory has reached the documented watermark within one triggering allocation. Account for page tables, metadata and other allocations. Increasing managed memory increases the working set that remains resident.
- [ ] **Hot mapping with separate large stream.** Partial: keep that mapping hot while streaming a different file larger than the active budget. Active occupancy including active load reservations stays at or below 256. With adequate global headroom, the stream causes no mapped-page pressure revocation.
- [ ] **Idle mapper and consumer beyond initial free.** Partial: Process A warms and holds mappings, then issues no further file operations. Process B obtains and touches more anonymous single-frame memory than was initially free, with enough clean cache to satisfy the difference. B completes within the guest timeout. Observe actual returns to the allocator, first from eligible active victims and then from mapped victims when needed.
- [x] **Release, refault and beyond-RAM traversal.** Release B's memory. A refaults the original addresses with the right bytes and permissions. After one warm-up pass, another pass has zero capacity refaults. Also exercise a working set larger than available memory and verify forward and reverse traversal completes under sustained pressure.
- [ ] **Single frame charge and lifetime.** Partial: Across independent opens, aliases, partial unmap and process teardown, a physical frame has one charge. Retired and quarantined frames remain accounted for until released. No stale alias survives physical reuse. After teardown, mapping references and in-flight reclaim return to their starting levels.
- [ ] **SMP and failure-path stress coverage.** Partial: Exercise concurrent demand on SMP, temporary pins, wake-before-wait, exhausted victims, allocation failure and replacement during reclaim. Bound retries and record guest results, pressure thresholds, actual releases and skipped configurations under the [integration testing rules](../../rules/testing.md).

## Changes to the goal

Initial proposal. The physical reserve and measured working set determine the mapped capacity on each machine.

2027-01-01: Stage closed (partial). The 520-page mapped working set, release/refault/beyond-RAM traversal and full regression evidence passed. Two-memory-profile controlled growth, combined hot-mapping/separate-stream, combined idle-mapper/beyond-initial-free, complete frame-reuse/stale-alias lifetime evidence and some SMP/failure/no-progress stress subchecks remain partial as detailed in [summary.md](summary.md). The fixed 64 MiB kernel heap remains separate; the block cache was bounded to 2048 4 KiB pages to preserve kernel-heap headroom, with dynamic page-backed kernel/shared heaps and block-cache pressure reclaim left as follow-up work.
