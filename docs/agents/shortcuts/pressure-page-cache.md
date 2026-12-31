# Where are pressure-aware page cache watermarks, reclaim workers and waiters?

Search terms: physical frame watermark, pressure latch, reclaim worker, `try_alloc_cache_frames`, `vfs_reclaim_batch`, `try_new_wait`, mapped victim, quarantine, `cache_blk`.

Start with the [stage closeout](../records/2026-12-31-pressure-aware-page-cache/summary.md) and [design](../records/2026-12-31-pressure-aware-page-cache/design.md).

## Short answer

- Physical accounting, watermarks, pressure latch/sequence and cache-specific allocation outcomes live in `FrameAllocatorState` in [frame.rs](../../../src/base/mem/src/frame.rs); the kernel domain bridge is [domain_helper/syscall.rs](../../../src/kernel/src/domain_helper/syscall.rs).
- Kernel pressure wakeup/external waiters are in [memory_pressure.rs](../../../src/kernel/src/memory_pressure.rs); the sleepable Task reclaim worker loop is in [task/src/init.rs](../../../src/domains/common/task/task/src/init.rs).
- VFS active/mapped quota, bounded ticket revoke, quarantine lifecycle, replacement barrier and trace hooks are in [page_cache.rs](../../../src/domains/common/vfs/vfs/src/page_cache.rs), [bookkeeping.rs](../../../src/domains/common/vfs/vfs/src/page_cache/bookkeeping.rs) and [hooks.rs](../../../src/domains/common/vfs/vfs/src/page_cache/hooks.rs).
- Task address-space revocation/`Clearing` fences and anonymous mmap wait/rollback are in [resource.rs](../../../src/domains/common/task/task/src/resource.rs), [syscall/mmap.rs](../../../src/domains/common/task/task/src/syscall/mmap.rs) and [basic/src/vm/frame.rs](../../../src/domain-lib/basic/src/vm/frame.rs).
- `cache_blk` remains a separate shared-heap-backed block cache bounded to 2048 4 KiB pages (8 MiB); block-cache pressure reclaim and dynamic page-backed kernel/shared heaps are follow-up work. The constant is in [cache_blk/src/lib.rs](../../../src/domains/drivers/cache_blk/cache_blk/src/lib.rs).

## When this applies

Use this when changing frame allocation/watermarks, cache admission, reclaim worker wakeups, mapped-page revocation, replacement barriers, anonymous single-frame waits or pressure-related guest tests. Behavior and acceptance tests are under [tests/qemu/memory](../../../tests/qemu/memory/) and [tests/qemu/domains](../../../tests/qemu/domains/).

Checked on 2027-01-01 against QEMU 66-test regression, build tests 24 and Cargo locks 7 workspaces.
