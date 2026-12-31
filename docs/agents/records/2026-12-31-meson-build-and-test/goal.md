# Stage goal — Meson builds and pytest integration tests

Replace the QEMU and K3 build and test entry points with Meson, Ninja, and pytest. Keep Cargo and the existing RISC-V toolchains responsible for Rust compilation. See the [design](design.md).

## Acceptance criteria

- Build all existing QEMU and K3 configurations, including trace and fault injection, K3 diagnostic and shell modes, optional NVMe images, and optional model assets.
- A repeated build performs no compilation or image packaging. Changing a source, linker script, feature, or packaging input rebuilds its affected outputs. Parallel configurations receive their own artifacts.
- Every existing scenario maps to a discoverable pytest node. Existing guest assertions, host disk checks, board cleanup and failure diagnostics survive migration. Case-specific helpers stay with their tests.
- QEMU tests share immutable build products and use private writable disks. Board runs hold exclusive access through cleanup, and physical SD writes require explicit selection and authorization.
- Verify QEMU suites and K3 scenarios on their respective platforms. Report hardware or optional cases that could not be exercised separately.
- The pinned development shell supplies the new tools. Preserve all tracked Cargo lockfiles and use `cargo build --locked`. Retire the old build and test entry points after parity checks.

## Changes to the goal

Initial goal recorded on 2026-12-31.

2026-12-31: Stage closed with QEMU verification complete, K3 representative build and fixture verification complete, and physical K3 board execution reported as unverified hardware; see [summary.md](summary.md).
