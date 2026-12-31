# Where are file-backed mmap frames shared, revoked and fenced?

Search terms: mmap, page cache, MapTicket, AddressSpace, revoke, fence, borrowed PTE.

Start with the [stage design and closeout](../records/2026-12-31-vfs-mmap-page-cache/summary.md). The shared interface types and domain operations are in [mmap.rs](../../../src/domain-lib/interface/src/mmap.rs), [vfs.rs](../../../src/domain-lib/interface/src/vfs.rs) and [task.rs](../../../src/domain-lib/interface/src/task.rs).

VFS owns cache frames and mapping tickets in [page_cache.rs](../../../src/domains/common/vfs/vfs/src/page_cache.rs) and [bookkeeping.rs](../../../src/domains/common/vfs/vfs/src/page_cache/bookkeeping.rs): `map_acquire`, `map_release`, `begin_revoke_mapped_victim`, `finish_revoke_generation`, mutation and replacement gates. Task owns regions, per-page `PageSlot` state, borrowed PTEs, address-space lookup and teardown in [resource.rs](../../../src/domains/common/task/task/src/resource.rs) and [syscall/mmap.rs](../../../src/domains/common/task/task/src/syscall/mmap.rs). Kernel serialization and full-hart fences are in [domain_helper/syscall.rs](../../../src/kernel/src/domain_helper/syscall.rs), with online hart membership in [platform/lib.rs](../../../src/base/platform/src/lib.rs).

Guest scenarios are under [tests/qemu/page_cache](../../../tests/qemu/page_cache/), with behavior implementations in [page_cache/mmap_cases.rs](../../../src/user/musl/ftest/src/bin/page_cache/mmap_cases.rs). Checked on 2026-12-31.
