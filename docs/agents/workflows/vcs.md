# Version control workflow

## Branches and commits

1. Start from the main branch. Create a dedicated branch named after the short description in the stage record directory. For example, use `fat-file-identity` for `records/2026-12-30-fat-file-identity/`.
2. Make the first commit a scoped Conventional Commit containing the stage's `goal.md` and `design.md`.
3. Split the implementation into coherent commits. Use Conventional Commit types such as `feat` and `fix`, and include a scope wherever it identifies the affected subsystem. Put new or updated tests for each behavior change in the same commit as its implementation.

## Branch history

Stage branches are local integration work, so edit their history to make the final sequence clear and simple before merging:

- Prefer structuring the work so prerequisite refactoring comes before the behavior change built on it. Do not implement first and refactor afterward when reordering the commits produces a clearer sequence.
- Drop commits or hunks that are canceled or superseded by later changes. Fold fixes into the commit that introduced the behavior they repair, and squash or reorder commits when that makes each remaining commit state one coherent change.
- Do not preserve exploratory detours merely to record every implementation step. The stage record documents the final outcome and decisions.

## Closeout and merge

4. Verify the implementation against the goal. Commit the summary, final design corrections, index, memory, and any relevant shortcuts together in a scoped `docs` commit. Record any unverified acceptance criteria and the resulting stage status.
5. Do not merge or push unless the author explicitly requests it. When the author requests a merge, switch back to the main branch and merge the stage branch with `git merge --no-ff`. Keep the default merge commit message (`Merge branch '<branch>'`) rather than rewriting it as a Conventional Commit; this distinguishes integration commits from authored change commits and matches normal Git tooling defaults. Keep work for other stages on their own branches. After the merge, delete the merged local stage branch unless it is still needed.

## Durable references

Avoid citing commit revisions, including short hashes, in repository files. History rewriting changes revisions, so recorded hashes become stale and misleading. Refer to work through stable identifiers instead: stage record links (`goal.md`, `design.md`, `summary.md`), feature or behavior names, file paths, and code symbols. When an external context requires an exact revision, use a durable tag or release reference rather than a local commit hash.
