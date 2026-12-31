from __future__ import annotations

import pytest

from tests.qemu.page_cache.run import run_page_cache
from tests.qemu.page_cache.trace import fills, section


@pytest.mark.image("qemu-trace-smp-2")
@pytest.mark.default_suite
@pytest.mark.page_cache_suite
def test_fail_alloc(qemu):
    console = run_page_cache(qemu, "fail-alloc", "PAGE_CACHE_FAIL_ALLOC_OK")
    region = section(console, "PAGE_CACHE_FAIL_ALLOC_BEGIN", "PAGE_CACHE_FAIL_ALLOC_OK")
    assert fills(region)
