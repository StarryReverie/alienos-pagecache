# FAT file identity

Provide mount-scoped identity for cacheable ordinary files before enabling VFS caching. Verify repeated opens, supported aliases, distinct mounts, and same-name recreation. Namespace changes must prevent stale cache publication, including after partial failure. See the [design](design.md).

[Closeout and acceptance results](summary.md)
