# Where does FAT file identity come from?

Search terms: FAT, stat, st_dev, st_ino, mount, inode.

[FatFsSuperBlock](../../../src/rvfs-ref/fat-vfs-ref/src/fs.rs) allocates a mount number and owns the inode counter. [FatFsInodeSame](../../../src/rvfs-ref/fat-vfs-ref/src/inode/mod.rs) records both at construction. Inspect [ordinary file attributes](../../../src/rvfs-ref/fat-vfs-ref/src/inode/file.rs) when tracing the pair into VFS.

These counters describe in-memory adapter objects. See the [verification matrix](../records/2026-12-30-fat-file-identity/summary.md) before using them as a cache key. Checked on 2026-12-30.
