# VFS read page cache design

[Stage goal](goal.md)

## Small-read milestone

Keep the cache private to VFS. Identify pages by trusted FAT mount and inode numbers plus the 4 KiB page index. Verify the stat pair through independent VFS opens before enabling caching. Treat FAT domain replacement and uncertain namespace changes as identity boundaries. Special files and untrusted handles retain direct reads.

Use an ordered index for pages and a FIFO index for ready, unpinned entries. Reserve capacity before loading. A single loader owns each pending entry. Store the valid byte count with each page. Complete or discard a fill under the cache lock, then notify waiters. Readers pin pages while copying. Charge invalidated pages until their last pin is gone. Never block or perform filesystem I/O under the cache lock.

Writes and truncation use the existing backend. Coordinate mutation with fill publication and invalidate touched ranges, including the former tail on extension. Invalidate conservatively after errors that may have partially modified the backend. Fence namespace operations and writes through uncertain identities before exposing cached reads.

Serialize sequential reads, writes, and seeks on each open file description. Use a sleep protocol that handles notification before parking. Advance by the returned count, including on a short read.

## Large-read milestone

Revise the design before extending the transport. Bound both cache allocations and temporary shared buffers during one syscall larger than cache capacity. Keep offset ownership across that syscall's chunks.

## Verification

Start with host checks of cache admission and victim selection using a small budget. Add controlled fill, failure, and invalidation races. Verify real FAT reads through QEMU for independent opens, byte and offset correctness, mutation, and one large syscall. Measure fills independently of block requests.
