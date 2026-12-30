# Current memory

Last updated on 2026-12-30.

## Active stage

The VFS read cache is the next stage. The [FAT prerequisite closed with partial acceptance](records/2026-12-30-fat-file-identity/summary.md). Adapter build and host identity assertions passed. First trace two independent VFS opens through the proxy to FAT and compare their stat pairs. Alias, mount, recreation, and namespace fencing checks remain open before cache activation.

## Next stage

Connect read-only file mappings (`MAP_PRIVATE`, `PROT_READ`) to the same VFS cache frames used by ordinary reads. Define mapping references, invalidation, unmapping, and safe release. The VM layer establishes and revokes mappings while the VFS manages cached file data.

## Long-term roadmap

The kernel collects access events from reads and file-backed page faults and publishes access characteristics to a customizable user-space policy runtime. The runtime routes events by file path and feeds prefetch and eviction recommendations back to the kernel. Paths guide policy selection. File object identity governs cache sharing.

The first application is hiding disk I/O latency during small LLM weight loading on embedded devices. Consider eBPF for later event collection and publication. Swap, anonymous-page policy, and LLM KV cache management fall outside the disk file cache framework.
