from __future__ import annotations

import pytest

from tests.qemu.page_cache.run import run_page_cache
from tests.qemu.page_cache.trace import section, stats


@pytest.mark.image("qemu-trace-smp-2")
@pytest.mark.default_suite
@pytest.mark.page_cache_suite
def test_capacity_bypass(qemu):
    console = run_page_cache(qemu, "capacity", "PAGE_CACHE_CAPACITY_OK")
    region = section(console, "PAGE_CACHE_CAPACITY_BEGIN", "PAGE_CACHE_CAPACITY_OK")
    snapshots = stats(region)
    assert len(snapshots) >= 2
    pinned, released = snapshots[0], snapshots[-1]
    assert pinned["resident_pages"] == 1
    assert pinned["ready"] == 1
    assert pinned["pinned"] == 1
    assert pinned["loading"] == 0
    assert pinned["evictions"] == 0
    assert released["pinned"] == 0
    assert released["retired"] == 0
    assert released["resident_pages"] <= 1
