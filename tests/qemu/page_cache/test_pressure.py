from __future__ import annotations

import pytest

from tests.qemu.page_cache.run import run_page_cache
from tests.qemu.page_cache.trace import fills, section


@pytest.mark.image("qemu-trace-smp-2")
@pytest.mark.default_suite
@pytest.mark.page_cache_suite
def test_pressure(qemu):
    console = run_page_cache(qemu, "pressure", "PAGE_CACHE_PRESSURE_OK", timeout=60.0)
    region = section(console, "PAGE_CACHE_PRESSURE_BEGIN", "PAGE_CACHE_PRESSURE_OK")
    assert fills(region)
