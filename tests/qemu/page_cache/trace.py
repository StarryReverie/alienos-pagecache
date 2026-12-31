from __future__ import annotations

import re

FILLS = r"VFS_PAGE_CACHE_FILL (\d+)"
HITS = r"VFS_PAGE_CACHE_HIT (\d+)"
REJECTS = r"VFS_PAGE_CACHE_REJECT (\d+)"
STAT_FIELDS = (
    "ready",
    "loading",
    "retired",
    "pinned",
    "resident_pages",
    "resident_bytes",
    "failed",
    "hits",
    "misses",
    "evictions",
    "invalidations",
    "active_quota",
    "active_slots",
    "active_loading",
    "mapped_loading",
    "active_ready",
    "mapped_ready",
    "allocated_loading",
    "quarantined",
    "active_evictions",
    "pressure_releases",
    "active_pressure_releases",
    "mapped_pressure_releases",
)


def section(console: str, begin: str, end: str) -> str:
    if begin not in console:
        raise AssertionError(f"missing page-cache marker {begin!r}")
    rest = console.split(begin, 1)[1]
    if end not in rest:
        raise AssertionError(f"missing page-cache marker {end!r}")
    return rest.split(end, 1)[0]


def fills(text: str) -> list[str]:
    return re.findall(FILLS, text)


def hits(text: str) -> list[str]:
    return re.findall(HITS, text)


def rejects(text: str) -> list[str]:
    return re.findall(REJECTS, text)


def cache_events(text: str) -> list[str]:
    return re.findall(r"VFS_PAGE_CACHE_(?:FILL|HIT|REJECT)", text)


def stats(text: str) -> list[dict[str, int]]:
    entries = []
    pattern = r"VFS_PAGE_CACHE_STATS " + " ".join(
        rf"{field}=(\d+)" for field in STAT_FIELDS
    )
    for match in re.finditer(pattern, text):
        entries.append(dict(zip(STAT_FIELDS, (int(value) for value in match.groups()))))
    return entries
