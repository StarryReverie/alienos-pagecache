from __future__ import annotations

import pytest

from tests.qemu.page_cache.run import run_page_cache
from tests.qemu.page_cache.trace import fills, hits, section


@pytest.mark.parametrize(
    "harts",
    [
        pytest.param(1, marks=pytest.mark.image("qemu-trace-smp-1")),
        pytest.param(4, marks=pytest.mark.image("qemu-trace-smp-4")),
        pytest.param(8, marks=pytest.mark.image("qemu-trace-smp-8")),
    ],
)
@pytest.mark.default_suite
@pytest.mark.page_cache_suite
def test_waiter_smp(qemu, harts):
    qemu.wait_boot()
    console = run_page_cache(qemu, "concurrent", "PAGE_CACHE_CONCURRENT_OK")
    region = section(console, "PAGE_CACHE_CONCURRENT_BEGIN", "PAGE_CACHE_CONCURRENT_OK")
    assert fills(region) == ["0"]
    assert hits(region) == ["0"]
