from __future__ import annotations

import re

FILLS = r"VFS_PAGE_CACHE_FILL (\d+)"
HITS = r"VFS_PAGE_CACHE_HIT (\d+)"
REJECTS = r"VFS_PAGE_CACHE_REJECT (\d+)"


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
