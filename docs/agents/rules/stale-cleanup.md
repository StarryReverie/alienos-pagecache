# Project rule — Remove stale artifacts and references proactively

## Scope

Apply when working on code, scripts, build or test tooling, documentation, or a stage closeout and an obsolete file, entry point, helper target, command, link, setting, or reference is found.

## Rule and rationale

Remove or replace stale things in the same change instead of leaving them in place, deferring cleanup, or merely listing them as stale. Stale entry points and references mislead users and agents, conceal which interface is authoritative, and become more expensive to remove as they age.

- Check tracked callers and references before removing a file; update or remove callers, live documentation, rules, scripts, and indices together.
- Remove obsolete helper Makefiles, scripts, and build entry points once their replacement is verified; do not keep them as "stale" follow-up.
- Live documentation must not retain commands pointing at removed files. Historical stage records preserve history; when they contain obsolete commands or links that could mislead, append a dated correction with the current replacement and supporting evidence instead of silently rewriting the historical record.
- Do not record stale items as a permanent summary section. If a cleanup cannot be completed in the current change, keep it as an explicit actionable blocker rather than an accepted state.

## How to check compliance

- Repository-wide searches for removed paths, commands, and names return no live references, excluding clearly labeled legacy-mapping tables and dated historical corrections.
- Removed files are deleted from Git and all links/commands in rules, tests, and live documentation resolve to existing paths.
- Stage summaries and memory describe completed cleanup rather than listing accepted stale artifacts.

## Known exceptions

Historical stage records may retain descriptions of interfaces that existed during that stage, with a dated correction appended when current readers could otherwise follow removed commands. Legacy-to-current mapping tables may name old scenarios explicitly when they label them as legacy.

## Source or confirmation

The project author confirmed on 2026-12-31 that stale artifacts must be cleaned proactively and that this requirement must be recorded as a project rule.
