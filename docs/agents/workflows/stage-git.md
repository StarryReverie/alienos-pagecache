# Git workflow for development stages

1. Start from the main branch. Create a dedicated branch named after the short description in the stage record directory. For example, use `fat-file-identity` for `records/2026-12-30-fat-file-identity/`.
2. Make the first commit a scoped Conventional Commit containing the stage's `goal.md` and `design.md`.
3. Split the implementation into coherent commits. Use Conventional Commit types such as `feat` and `fix`, and include a scope wherever it identifies the affected subsystem. Put new or updated tests for each behavior change in the same commit as its implementation.
4. Verify the implementation against the goal. Commit the summary, final design corrections, index, memory, and any relevant shortcuts together in a scoped `docs` commit. Record any unverified acceptance criteria and the resulting stage status.
5. Switch back to the main branch and merge the stage branch with `git merge --no-ff`. Use a Conventional Commit message for the merge. Keep work for other stages on their own branches.
