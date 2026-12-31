# Stage goal — Map VFS file cache frames into user address spaces

## Stage name and start date

`vfs-mmap-page-cache`, 2026-12-31. Closed (partial) on 2026-12-31; see [summary.md](summary.md).

## Background and expected outcome

The [frame-backed cache](../2026-12-31-frame-backed-page-cache/summary.md) already owns physical frames, generation-scoped pins, and a bounded resident budget. Today a file fault in `task/src/syscall/mmap.rs` calls `read_at` into a shared buffer and copies the bytes into a new task-owned frame. A cache hit therefore saves file I/O but still allocates a frame for each mapping.

A lazy, read-only private mapping of a cache-eligible regular FAT file should install the VFS frame directly in its user page table. Independent opens, processes and ordinary reads share the same current file page. VFS owns its storage; the address space holds a mapping reference for exactly as long as hardware can access it. Cross-domain transfers must respect the [isolation rules](../../rules/alienos-design.md).

## Scope and boundaries

Target `MAP_PRIVATE` with `PROT_READ`. Include the minimum address-space lifetime, revocation and remote TLB synchronization needed to keep that contract on SMP. Preserve anonymous, device and executable behavior used by existing workloads. A writable PTE must never expose a shared cache frame. Unsupported file modes must have documented behavior; writable file sharing, copy-on-write and writeback are separate work.

The current shared frame budget applies to ordinary reads and file mappings. When demand requires a frame and ordinary eviction cannot supply one, reclaim clean mapped file pages by revoking their resident translations. Preserve the file-backed virtual regions so later accesses can fault the pages back in. Mapping references alone must never prevent progress. Capacity limits for separate fixed and active pools may change later; the ability to reclaim mapped frames under pressure is required in this stage.

Prefetch, policy events, swap and new namespace semantics remain later work. This stage still needs safe behavior when file identity is uncertain or the VFS domain is being replaced.

## Acceptance criteria

- [x] **Lazy sharing.** Creating a mapping does not load untouched pages. Fault at a nonzero file offset through two independent opens in different address spaces, and read the same page through an fd. Exercise both read-first and fault-first order. Guest data and test-only observations establish one fill and one backing frame generation across the installed mappings, with no per-mapping data frame or full-page copy. File faults leave the open-file offset unchanged.
- [x] **Bounds and permissions.** The final partial page contains file bytes followed by zeros. A fault on a page starting at or beyond EOF fails in the faulting task. Writing a read-only mapping fails without altering the file or another reader. Permission changes and overlapping fixed mappings either update permissions and ownership consistently or fail without disturbing the old mapping. Exercise both resident and untouched pages.
- [ ] **Mutation visibility.** After a successful write or shrink returns, a synchronized reader on another hart with a previously populated PTE observes current bytes, a zeroed tail, or an EOF fault as appropriate. Race a fault with mutation and with unmap/address reuse. An old fill or pending PTE installation cannot resurrect revoked data. A late release for an old generation cannot decrement the new generation.
- [ ] **Lifetime.** Closing the originating fd preserves the mapping. Exercise partial unmap, fork, shared address spaces where supported, exec and exit. Removing one alias preserves the others. Retired frames remain charged until all temporary references and hardware translations are gone, including remote TLB acknowledgments. Repeating map/fault/unmap and process teardown returns mapping and retired counts to baseline without double release.
- [x] **Progress under mapped-page pressure.** With the existing shared budget unchanged, keep a read-only mapping of a file at least twice the cache capacity open. Touch every page sequentially, then revisit every page in reverse order and verify its offset-specific contents. Complete both passes within the guest test timeout without an application unmap, failed fault or private copy fallback. Test observations must show pressure-driven mapped-frame eviction, a subsequent refault of an identified victim and a resident high-water mark within the budget, including loading and retired frames.
- [ ] **Safe eviction across aliases.** On SMP, populate aliases of a victim in two address spaces and exercise them on different harts. Under pressure, observe all victim PTEs revoked and the relevant TLB invalidations acknowledged before the physical frame is reused for different data. Access both original virtual addresses again without remapping. Each must recover the original file bytes and read-only permissions. Repeat under concurrent faults and check that pins and reverse mappings return to baseline after teardown.
- [ ] **Failure recovery.** Exercise fill and allocation failure independently of budget pressure, including concurrent cold faults. Verify that a real failure releases temporary resources, wakes waiters and allows retry. A transient in-flight pin must protect its frame until release, after which waiting demand can progress.
- [ ] **Isolation and replacement.** Exercise uncertain file identity and the current namespace fallback without cross-file reuse. A VFS replacement attempt with outstanding mapped frames or a mapping acquisition in flight cannot free those frames. Verify safe rejection or coordinated draining, and that a failed replacement leaves the old mappings usable.
- [x] **Regression evidence.** Use RISC-V guest operations driven by Meson/pytest. Run the sharing and teardown path on QEMU with 1, 2, 4 and 8 harts, and exercise cross-hart mutation and revocation with at least two harts. Run the existing page-cache suite and QEMU compatibility tests. Record target, command, observed results and optional skips. See the [testing rule](../../rules/testing.md).

## Changes to the goal

2026-12-31: The initial proposal allowed a fault to fail when mapped pages filled the cache. The revised goal requires eviction and successful refault under the existing shared budget. The next design record should specify the mapping acquisition and release protocol, mutation ordering, mapped-victim selection and progress under pressure and how the tests observe frame identity without exposing physical addresses to user programs.

2026-12-31: Stage closed (partial). Lazy sharing, bounds/permissions, pressure progress and full regression evidence passed. Mutation visibility, lifetime, safe eviction across aliases, failure recovery and isolation/replacement have explicit unexercised subchecks (cross-hart pinning/trace acknowledgments, pending-acquire VA-reuse race, concurrent cold mapped-fault failure, in-flight replacement timing, explicit exec/teardown baseline counters and protocol-internal trace events); see [summary.md](summary.md) for each check and follow-up.
