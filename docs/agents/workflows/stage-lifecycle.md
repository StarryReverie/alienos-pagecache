# Stage lifecycle

Begin with an outcome that can be verified independently and the constraints that apply to it. Use the [templates](../templates/README.md) and write agent documents in English. Preserve code identifiers, paths, and commands exactly. Follow the [VCS workflow](vcs.md) for branch, history, commit, and merge conventions.

Project rules are the single source of mandatory constraints. Open the [rules index](../rules/README.md) and check every applicable rule; link to rules from stage records and workflows instead of repeating their text.

## Workflow

1. Open a stage under `records/yyyy-mm-dd-<short-description>/` using its start date and a short, lowercase, hyphenated English name. Keep the path stable. Write the acceptance criteria in `goal.md` and the approach and verification plan in `design.md`. Add the stage to the [records index](../records/README.md) and link it from [current memory](../memory.md).
2. Keep the design aligned with the implementation. When a goal or key decision changes, record the date, the original decision, the reason, and the impact. Store supporting experiments in the stage directory and link them from the relevant record.
3. When pausing or handing off work, update the stage status and current memory with verified progress, blockers, and the next action. On resuming, check the recorded stopping point against the current code.
4. At closeout, update the design to describe the final implementation. In `summary.md`, pair each acceptance criterion with the check performed and the observed result. Identify outstanding checks and follow-up work, and refer to relevant code symbols and paths rather than commit revisions. If the stage ends early, record why and what can be reused. Cross-link the goal, design, and summary, then update the index and memory.
5. File reusable findings under technical shortcuts and established procedures under workflows. Confirm new mandatory rules with the project author before recording them. When revisiting a topic, follow the applicable rules.

## Checklists

Use these checklists at each stage boundary. They cover stage mechanics only; the linked rules remain authoritative for requirements and compliance checks.

### Starting or resuming

- [ ] Read [current memory](../memory.md) and the current stage's `goal.md`, `design.md`, and, when present, `summary.md`.
- [ ] Open the [rules index](../rules/README.md) and verify every rule applicable to the task, including its compliance checks.
- [ ] Compare the recorded stopping point, branch state, and working tree against the current code.
- [ ] Confirm the acceptance criteria, scope boundaries, and verification plan.
- [ ] Follow the [VCS workflow](vcs.md) for branch creation or resumption.

### During implementation

- [ ] Recheck the [rules index](../rules/README.md) when entering a new subsystem or changing the modification scope.
- [ ] Keep `design.md` aligned with the implementation and record design revisions with the date, original decision, reason, and impact.
- [ ] Update stage status and current memory at each pause or handoff with verified progress, blockers, and the next action.
- [ ] Follow the [VCS workflow](vcs.md) for history, commits, merge requests, and pushing.
- [ ] If a recurring instruction needs to become mandatory, confirm it with the project author and record it in the relevant rule instead of duplicating it in stage records or workflows.

### Closeout

- [ ] Recheck the entire [rules index](../rules/README.md) for applicable rules and verify their compliance checks.
- [ ] Update `design.md` to describe the final implementation.
- [ ] In `summary.md`, pair every acceptance criterion with the check performed and observed result; mark partial and unverified criteria explicitly.
- [ ] Record problems with causes and resolutions, outstanding checks and follow-up work, with stable references as described in the [VCS workflow](vcs.md).
- [ ] If the stage ended early, record why and what can be reused.
- [ ] Cross-link the goal, design, and summary, and update the [records index](../records/README.md) and [current memory](../memory.md).
- [ ] File reusable findings under shortcuts and established procedures under workflows, then confirm index and topic links resolve.
- [ ] For delivery, follow the [VCS workflow](vcs.md) for any requested merge and post-merge cleanup.

The stage is ready to close when its index entry links to the goal and summary, current memory reflects the latest state, each topic entry points to its source, and every applicable rule has been checked.
