# Recording and handing off a development stage

Begin with an outcome that can be verified independently and the constraints that apply to it. Use the [templates](../templates/README.md) and write in English. Preserve code identifiers, paths, and commands exactly. Follow the [version control workflow](vcs.md) for branch, history, commit, and merge conventions.

1. Open a stage under `records/yyyy-mm-dd-<short-description>/` using its start date and a short, lowercase, hyphenated English name. Keep the path stable. Write the acceptance criteria in `goal.md` and the approach and verification plan in `design.md`. Add the stage to the [records index](../records/README.md) and link it from [current memory](../memory.md).
2. Keep the design aligned with the implementation. When a goal or key decision changes, record the date, the original decision, the reason, and the impact. Store supporting experiments in the stage directory and link them from the relevant record.
3. When pausing or handing off work, update the stage status and current memory with verified progress, blockers, and the next action. On resuming, check the recorded stopping point against the current code.
4. At closeout, update the design to describe the final implementation. In `summary.md`, pair each acceptance criterion with the check performed and the observed result. Identify outstanding checks and follow-up work, and refer to relevant code symbols and paths rather than commit revisions. If the stage ends early, record why and what can be reused. Cross-link the goal, design, and summary, then update the index and memory.
5. File reusable findings under technical shortcuts and established procedures under workflows. Confirm new mandatory rules with the project author before recording them. When revisiting a topic, verify findings, consolidate duplicates, and repair links. If a historical summary contains an error, append a dated correction with supporting evidence.

The stage is ready to close when its index entry links to the goal and summary, current memory reflects the latest state, and each topic entry points to its source.
