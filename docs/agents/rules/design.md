# Code design

## When a proposal fits the code poorly

Identify the observable outcome and explain where the proposed mechanism conflicts with existing code. Look for simpler mechanisms already used nearby. Compare direct paths with the flags and exceptions a shared path would require. Present the alternative, its trade-offs, and any assumptions that need the author's agreement before implementation.

## When reviewing for blind spots

Follow callers and dependencies beyond the files already under discussion. Check interactions and edge cases against the proposed behavior. Report concrete gaps and their consequences, or explain which checks support the design. Keep this pass read-only.

## Boundary audit

Start with the changeset and neighboring modules. Trace input to observable output before evaluating existing wrappers. Identify boundaries that enforce invariants, govern lifetimes, or separate layers with one-way dependencies. Explain which wrappers compensate for incidental plumbing or test setup and where responsibilities belong. Deliver findings and proposed changes during the audit.

## Refactor

When implementing a refactor, preserve observable behavior. Place related steps together so callers can complete an operation without managing intermediate state. Simplify the underlying mechanism where that removes wrappers, while keeping unrelated responsibilities separate. Preserve [cross-domain isolation and ownership](alienos-design.md#cross-domain-isolation-and-ownership) throughout.

## Sources

- [all-roads-lead-to-rome](https://github.com/MidAutumnMoon/TaysiTsuki/blob/3b4638eb0789722a9418a2209252deea0fac3bfd/home/agents/skills/all-roads-lead-to-rome/SKILL.md)
- [reflect-and-push-back](https://github.com/MidAutumnMoon/TaysiTsuki/blob/3b4638eb0789722a9418a2209252deea0fac3bfd/home/agents/skills/reflect-and-push-back/SKILL.md)
- [too-many-boundaries](https://github.com/MidAutumnMoon/TaysiTsuki/blob/3b4638eb0789722a9418a2209252deea0fac3bfd/home/agents/skills/too-many-boundaries/SKILL.md)
- [tighten-code](https://github.com/MidAutumnMoon/TaysiTsuki/blob/3b4638eb0789722a9418a2209252deea0fac3bfd/home/agents/skills/tighten-code/SKILL.md)
