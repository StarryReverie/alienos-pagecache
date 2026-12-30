# Code boundaries and refactoring

## Audit

Start with the changeset and neighboring modules. Trace input to observable output before evaluating existing wrappers. Identify boundaries that enforce invariants, govern lifetimes, or separate layers with one-way dependencies. Explain which wrappers compensate for incidental plumbing or test setup and where responsibilities belong. Deliver findings and proposed changes during the audit.

## Refactor

When implementing a refactor, preserve observable behavior. Place related steps together so callers can complete an operation without managing intermediate state. Simplify the underlying mechanism where that removes wrappers, while keeping unrelated responsibilities separate. Preserve [cross-domain isolation and ownership](cross-domain-interactions.md) throughout.

## Sources

- [too-many-boundaries](https://github.com/MidAutumnMoon/TaysiTsuki/blob/3b4638eb0789722a9418a2209252deea0fac3bfd/home/agents/skills/too-many-boundaries/SKILL.md)
- [tighten-code](https://github.com/MidAutumnMoon/TaysiTsuki/blob/3b4638eb0789722a9418a2209252deea0fac3bfd/home/agents/skills/tighten-code/SKILL.md)
