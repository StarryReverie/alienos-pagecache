from __future__ import annotations

import re

MEMORY_FIELDS = (
    "managed",
    "free",
    "low",
    "high",
    "pressure_events",
    "latched",
    "last_request",
    "last_free_before",
    "last_free_after",
)

MEMORY_PATTERN = r"VFS_PAGE_CACHE_MEMORY " + " ".join(
    rf"{field}=(\d+)" for field in MEMORY_FIELDS
)


def memory_stats(text: str) -> list[dict[str, int]]:
    entries = []
    for match in re.finditer(MEMORY_PATTERN, text):
        entries.append(dict(zip(MEMORY_FIELDS, (int(value) for value in match.groups()))))
    return entries


def expected_watermarks(managed: int) -> tuple[int, int]:
    low = max(64, (managed + 63) // 64)
    high = max(low + 32, (managed + 31) // 32)
    return low, high
