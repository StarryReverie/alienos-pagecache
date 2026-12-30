# FAT file identity design

Assign a mount number when constructing a FAT superblock and an inode number when constructing an inode within it. Return both through the existing stat value. Directory lookup retains the inode for repeated successful lookups by name. Alternate mount dentries created by the same superblock share its root inode. These numbers identify in-memory objects during a domain lifetime. Cache activation still requires confirming alias handling and scoping the numbers across domain replacement.

## Known namespace limitations

FAT delete_file truncates before removing a name. rename_to attempts destination removal before rename and drops the cached names. Its cross-directory branch attempts removal in the source directory. Full open-unlinked file semantics and atomic replacement are deferred. Future cache integration must fence fills across attempted mutations, including failed operations, and bypass caching for handles whose identity cannot be revalidated.

## Verification pending

Exercise independent opens, cold reads after namespace changes, concurrent lookup and rename, and separate mounts before enabling the cache.

[Goal](goal.md) · [Closeout and test results](summary.md)
