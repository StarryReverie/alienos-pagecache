# Maintenance

## Scope

Apply this rule when working on code, scripts, build or test tooling, or a stage closeout and an obsolete file, entry point, helper target, command, setting, or reference is found. Comments and documentation follow the [documentation rule](documentation.md).

## Stale artifacts

Remove or replace stale files, entry points, helper targets, settings, and code references in the same change instead of leaving them in place, deferring cleanup, or merely listing them as stale. Stale entry points mislead users and agents, conceal which interface is authoritative, and become more expensive to remove as they age.

- Check tracked callers and references before removing a file; update or remove callers, build scripts, tests, rules, documentation, and indices together.
- Remove obsolete helper Makefiles, scripts, and build entry points once their replacement is verified; do not keep them as "stale" follow-up.
- Do not record stale items as a permanent summary section. If a cleanup cannot be completed in the current change, keep it as an explicit actionable blocker rather than an accepted state.

## Dependency lockfiles

Commit dependency lockfiles for every buildable workspace or standalone package. Workspace members use their workspace lockfile. Generate and commit a lockfile when instantiating a domain template. Keep lockfiles visible to Git, including those used by libraries and tooling.

Use locked dependency resolution in normal builds and tests. Make dependency updates explicit and commit the updated lockfiles with the corresponding dependency changes. Run `scripts/check-cargo-locks.sh` to verify the registered Cargo workspaces from a checkout.

## How to check compliance

- Repository-wide searches for removed paths, commands, and names return no live references, excluding clearly labeled legacy-mapping tables and dated historical corrections.
- Removed files are deleted from Git and all callers, build scripts, tests, and indices resolve to existing paths.
- Stage summaries and memory describe completed cleanup rather than listing accepted stale artifacts.
- `scripts/check-cargo-locks.sh` reports every registered Cargo workspace as verified.

## Sources

- The project author confirmed on 2026-12-31 that stale artifacts and references must be cleaned proactively and that this requirement must be recorded as a project rule.
