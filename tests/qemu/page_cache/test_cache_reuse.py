from __future__ import annotations

import pytest

from tests.qemu.page_cache.run import run_page_cache
from tests.qemu.page_cache.trace import fills, hits, section


@pytest.mark.image("qemu-trace-smp-2")
@pytest.mark.default_suite
@pytest.mark.page_cache_suite
def test_cache_reuse(qemu):
    console = run_page_cache(qemu, "reuse", "PAGE_CACHE_REUSE_OK")
    cold = section(console, "PAGE_CACHE_REUSE_BEGIN", "PAGE_CACHE_REUSE_WARM")
    warm = section(console, "PAGE_CACHE_REUSE_WARM", "PAGE_CACHE_REUSE_OK")
    assert fills(cold) == ["0", "1"]
    assert fills(warm) == []
    assert hits(warm) == ["0", "1"]
