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
        assert snapshot["resident_pages"] <= 256
    assert forward["evictions"] > before["evictions"]
    assert reverse["misses"] > forward["misses"]
    assert len(fills(region)) >= 2 * pages - 256
