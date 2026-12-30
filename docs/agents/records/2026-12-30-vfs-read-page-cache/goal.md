# Stage goal — VFS page cache for ordinary file reads

Opened on 2026-12-30. Status: Goal defined.

## Background and expected outcome

This is the first stage of the disk file page cache framework. Serve ordinary `read()` calls on cacheable regular disk files from a VFS cache of 4 KiB file pages. Repeated reads of small files, concurrent reads, and sequential reads of files much larger than the cache must work without a user-space policy runtime.

## Scope and boundaries

This stage covers demand loading, reuse, coherence with file changes, and the capacity reclamation needed for continued reads. File-backed mappings join the cache in the next stage. Predictive prefetch and policy-directed eviction belong to later stages. Interface design, synchronization, capacity values, and replacement algorithms remain open for the design phase.

## Acceptance criteria

- [x] Zero-length, unaligned, cross-page, and end-of-file reads return the correct bytes and count. The last page exposes only bytes inside the file. A later page failure yields a short read if any bytes were read, and an error otherwise. Reads sharing an open file description advance its offset by the number of bytes returned.
- [x] Independent file descriptors for the same file reuse cached data. Concurrent requests for the same cold page trigger one page fill. A resident hit requires no backend file-data read. Measure page fills separately from block requests.
- [x] Reads started after a successful write or truncate observe the updated contents and length. A fill racing with modification cannot publish stale data. Namespace changes and inode reuse prevent stale hits for new files. Handles with uncertain identity bypass caching.
- [x] A sequential read continues past cache capacity with bounded resource use that accounts for resident pages and in-flight fills. Hits, reclamation at capacity, and narrow range invalidation avoid full-cache scans. Verify with a file larger than capacity, repeated hot reads, and concurrent reads.
- [x] After I/O or allocation failure, waiters finish, temporary resources are released, and later reads can retry.
- [x] Special files retain their read behavior. Existing read-only file mappings and llama2.c weight loading pass compatibility checks.

- [x] A single read larger than cache capacity uses bounded shared transfer buffers and preserves its offset semantics across chunks.

## Changes to the goal

Initial goal recorded on 2026-12-30.

2026-12-30: FAT identity is a prerequisite. Full open-unlinked and replacement semantics are deferred.

2026-12-31: Stage closed with the acceptance evidence recorded in [summary.md](summary.md).
