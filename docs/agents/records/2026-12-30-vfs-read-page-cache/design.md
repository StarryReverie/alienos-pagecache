# VFS read page cache design

[Stage goal](goal.md)

## Small-read milestone

Ordinary FAT reads through `KernelFile::read_at` use a VFS-owned cache with a 256-page budget. Keys combine the FAT domain incarnation, mount number, inode number, and the 4 KiB page index. Special files and handles without a verified identity use the backend directly. The FAT stat path currently verifies the identity on each read.

The ordered page index supports bounded range invalidation. The FIFO victim index contains ready pages with no reader pins. A missing page reserves a slot before the FAT request. The caller copies data from the returned shared buffer into private VFS storage and publishes it only if the reservation and FAT incarnation are still current. The valid byte count is the private buffer length. Readers keep the page charged while copying. VFS releases its cache lock before file I/O or scheduler calls.

Offset-changing operations acquire a per-open-file turn before I/O and advance by the bytes returned. Contenders yield and recheck the cache or offset state. A scheduler-backed sleeping wait queue and concurrent pressure testing are follow-up work.

Writes and truncation mark mutation active, invalidate the affected pages, then call FAT. Reads bypass admission during mutation. Errors leave affected pages invalidated. Sparse writes and extension include the previous tail in the invalidation range. A FAT rename or unlink attempt clears cached pages and suspends FAT caching for the remaining VFS lifetime because FAT can recreate aliases with unrelated inode numbers. This also covers partially successful namespace operations.

## Large-read milestone

Revise the design before extending the transport. Bound both cache allocations and temporary shared buffers during one syscall larger than cache capacity. Keep offset ownership across that syscall's chunks.

## Verification

Follow the [RISC-V integration testing rule](../../rules/riscv-integration-testing.md).

Run `scripts/qemu/test.py --build fat-identity` to validate file identity through the guest syscall boundary. Independently open the same FAT file twice and a different file once. Compare stat identities and verify the contents from both independent opens.

Run `scripts/qemu/test.py --build page-cache` to verify the production VFS path using real FAT reads, writes, and truncation on RISC-V. Trace-enabled VFS builds emit fill and hit events. The runner checks two cold fills, two warm hits from a separate open, and a refilled tail page after each mutation. The guest also checks bytes, short reads at EOF, and seek behavior.

Controlled concurrent loads, failed backend I/O, namespace races, peak residency under pressure, domain replacement, and a single read larger than cache capacity remain follow-up acceptance work. Shared-buffer allocation still uses the existing infallible allocator.
