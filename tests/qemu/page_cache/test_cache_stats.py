from __future__ import annotations

import pytest

from tests.qemu.page_cache.run import run_page_cache
from tests.qemu.page_cache.trace import section, stats


@pytest.mark.image("qemu-trace-smp-2")
@pytest.mark.default_suite
@pytest.mark.page_cache_suite
def test_cache_stats(qemu):
    console = run_page_cache(qemu, "stats", "PAGE_CACHE_STATS_OK")
    region = section(console, "PAGE_CACHE_STATS_BEGIN", "PAGE_CACHE_STATS_OK")
    snapshots = stats(region)
    assert len(snapshots) >= 4
    before, cold, warm, invalidated = snapshots[:4]
    assert before["resident_pages"] <= 256
    assert cold["resident_pages"] <= 256
    assert cold["ready"] >= before["ready"] + 2
    assert cold["loading"] == 0
    assert warm["hits"] >= cold["hits"] + 2
    assert invalidated["invalidations"] == warm["invalidations"] + 1
    assert invalidated["retired"] == 0
