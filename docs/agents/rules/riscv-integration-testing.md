# RISC-V integration testing

## Scope

Apply this rule when accepting changes to AlienOS runtime behavior, including VFS and the file page cache.

## Rule and rationale

Run acceptance tests in a RISC-V AlienOS guest or on supported RISC-V hardware. Drive the feature through the same interfaces and components used in production. For the file page cache, issue normal file syscalls against the real VFS and filesystem domains.

Check observable results such as returned bytes, lengths, offsets, errors, and backend I/O. Use counters or controlled test hooks when needed to make races and failure paths reproducible. Hooks may pause or observe the production path while that path still performs the operation under test.

White-box checks can help diagnose implementation behavior. A test that imports private implementation source into a guest executable or invokes cache internals directly cannot count as integration acceptance.

## How to check compliance

Provide a checked-in test program and a repeatable runner, such as [the QEMU regression runner](../../../scripts/qemu/test.py). Require the guest to report success only after all assertions pass, and make failures visible to the runner. Record the command, target, and results in the stage summary. Match each acceptance claim to the production behavior the scenario exercised.

## Source or confirmation

The project author requested RISC-V integration acceptance through production interfaces.
