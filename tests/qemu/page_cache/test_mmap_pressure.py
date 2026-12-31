from __future__ import annotations

import pytest

from tests.qemu.page_cache.run import run_page_cache
from tests.qemu.page_cache.trace import fills, section, stats


@pytest.mark.image("qemu-trace-smp-2")
@pytest.mark.default_suite
@pytest.mark.page_cache_suite
def test_mmap_pressure(qemu):
    pages = 2 * 256 + 8
    console = run_page_cache(
        qemu, "mmap-pressure", "PAGE_CACHE_MMAP_PRESSURE_OK", timeout=90.0
    )
    region = section(
        console, "PAGE_CACHE_MMAP_PRESSURE_BEGIN", "PAGE_CACHE_MMAP_PRESSURE_OK"
    )
    snapshots = stats(region)
    assert len(snapshots) >= 3
    before, forward, reverse = snapshots[:3]
    for snapshot in snapshots:
        assert snapshot["active_quota"] == 256
        assert snapshot["active_slots"] <= snapshot["active_quota"]
        assert snapshot["active_ready"] + snapshot["active_loading"] == snapshot["active_slots"]
    assert forward["mapped_ready"] == pages
    assert reverse["mapped_ready"] == pages
    assert forward["active_evictions"] == before["active_evictions"]
    assert reverse["evictions"] == forward["evictions"]
    assert reverse["misses"] == forward["misses"]
    assert reverse["failed"] == 0
    assert len(fills(region)) == pages
