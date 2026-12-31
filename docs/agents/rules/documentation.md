# Documentation

## Comments

Default to the current changeset and edit comments and documentation only. Remove descriptions already evident from names, signatures, attributes, language rules, or the function body.

Keep facts a reader cannot infer locally, including cross-file contracts, external quirks, layout constraints, non-obvious calculations, and caller obligations. Record design trade-offs in the relevant design document. State the missing fact directly. Flag contradictions with the implementation and identify places where a clearer name, stronger type, or assertion would address the underlying issue.

## Stale documentation and references

Remove or replace stale documentation, comments, commands, links, and references in the same change instead of leaving them in place, deferring cleanup, or merely listing them as stale. Stale documentation misleads users and agents and conceals which interface is authoritative.

- Live documentation must not retain commands pointing at removed files. Historical stage records preserve history; when they contain obsolete commands or links that could mislead, append a dated correction with the current replacement and supporting evidence instead of silently rewriting the historical record.
- When removing a file, update or remove documentation, rules, scripts, and indices together; callers and build tooling follow the [maintenance rule](maintenance.md).
- Do not record stale items as a permanent summary section. If a cleanup cannot be completed in the current change, keep it as an explicit actionable blocker rather than an accepted state.

## How to check compliance

- Repository-wide searches for removed paths, commands, and names return no live references, excluding clearly labeled legacy-mapping tables and dated historical corrections.
- All links and commands in rules, tests, and live documentation resolve to existing paths.
- Stage summaries and memory describe completed cleanup rather than listing accepted stale artifacts.

## Known exceptions

Historical stage records may retain descriptions of interfaces that existed during that stage, with a dated correction appended when current readers could otherwise follow removed commands. Legacy-to-current mapping tables may name old scenarios explicitly when they label them as legacy.

## Sources

- [comments-and-docs](https://github.com/MidAutumnMoon/TaysiTsuki/blob/3b4638eb0789722a9418a2209252deea0fac3bfd/home/agents/skills/comments-and-docs/SKILL.md)
- The project author confirmed on 2026-12-31 that stale artifacts and references must be cleaned proactively and that this requirement must be recorded as a project rule.
