# Dependency lockfiles

Commit dependency lockfiles for every buildable workspace or standalone package. Workspace members use their workspace lockfile. Generate and commit a lockfile when instantiating a domain template. Keep lockfiles visible to Git, including those used by libraries and tooling.

Use locked dependency resolution in normal builds and tests. Make dependency updates explicit and commit the updated lockfiles with the corresponding dependency changes. Run `scripts/check-cargo-locks.sh` to verify the registered Cargo workspaces from a checkout.
