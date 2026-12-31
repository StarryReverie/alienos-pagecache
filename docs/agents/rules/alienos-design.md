# AlienOS design

## Scope

Apply this rule when changing a domain interface, its callers, or its implementation.

## Cross-domain isolation and ownership

Each domain owns its private heap. A reference, raw pointer, or slice into that heap must never give another domain direct access to it. Passing an address through an interface does not change which domain owns the allocation.

Use the transfer mechanism defined by the interface. For interfaces that use shared-heap buffers, consult the [buffer ownership shortcut](../shortcuts/cross-domain-buffers.md) for the container definitions.

## Review and verification

1. Locate the operation in the [domain interfaces](../../../src/domain-lib/interface/) and inspect both sides of the call.
2. Trace each buffer from allocation through transfer to release. Check who retains access after success, after a failed call, and after a domain unloads.
3. From the repository root, use `meson setup build` and `meson compile -C build qemu-smp-2` to build the kernel and images. For domain changes, build/test the affected image with Meson and run the relevant `pytest tests/qemu/ --build-dir build` case, then exercise the affected path from user space. See [tests/README.md](../../../tests/README.md) for the target matrix.
