# FAT file identity closeout

Closed on 2026-12-30 with partial acceptance. The FAT adapter now exposes mount-scoped inode numbers through the existing stat interface. This stage ends at the adapter boundary. Enabling a VFS cache still depends on the outstanding checks below.

## Acceptance evidence

| Criterion | Check and outcome |
|---|---|
| Object identity on repeated opens | Partial. Creating a file and looking it up by the same name returned equal stat pairs. Independent VFS opens and proxy traversal remain untested. |
| Distinguish ordinary files | Passed for two different files on one in-memory FAT mount. |
| Supported aliases and distinct mount instances | Untested. Each superblock receives a mount number in code. The example exercises one mount. |
| Same-name recreation | Untested. The example unlinks a file but does not recreate it and compare identities. |
| Publication across namespace changes, including partial failure | Deferred to cache integration. No page-fill publication path exists yet. |

Both host checks were rerun at closeout from the repository root:

```sh
cargo check --offline --manifest-path src/rvfs-ref/fat-vfs-ref/Cargo.toml
cargo run --offline --manifest-path src/rvfs-ref/fat-vfs-ref/Cargo.toml --example fatfs
```

## Findings and handoff

The former constant inode number made distinct files indistinguishable. Mount and inode counters resolve that collision within the tested adapter lifetime. The [host example](../../../../src/rvfs-ref/fat-vfs-ref/examples/fatfs.rs) checks the two stat pairs directly. No lower-level dependency patch was needed.

Start the next investigation by comparing the stat pairs observed through independent VFS opens with those returned by FAT. Then test alias, mount, and recreation cases. Before cache activation, establish how namespace mutations and domain replacement fence old fills and handles. Full open-unlinked and atomic replacement semantics remain deferred under the [known limitations](design.md#known-namespace-limitations).

[Stage goal](goal.md) · [Implemented design](design.md)
