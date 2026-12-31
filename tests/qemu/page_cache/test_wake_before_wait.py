from __future__ import annotations

import pytest

from tests.qemu.page_cache.run import run_page_cache
from tests.qemu.page_cache.trace import fills, hits, section


@pytest.mark.image("qemu-trace-smp-2")
@pytest.mark.default_suite
@pytest.mark.page_cache_suite
def test_wake_before_wait(qemu):
    console = run_page_cache(qemu, "beforewait", "PAGE_CACHE_BEFOREWAIT_OK")
    region = section(console, "PAGE_CACHE_BEFOREWAIT_BEGIN", "PAGE_CACHE_BEFOREWAIT_OK")
    assert fills(region) == ["0"]
    assert hits(region) == ["0"]
