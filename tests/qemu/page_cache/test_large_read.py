from __future__ import annotations

import pytest

from tests.qemu.page_cache.run import run_page_cache
from tests.qemu.page_cache.trace import fills, hits, section


@pytest.mark.image("qemu-trace-smp-2")
@pytest.mark.default_suite
@pytest.mark.page_cache_suite
def test_large_read(qemu):
    console = run_page_cache(qemu, "large", "PAGE_CACHE_LARGE_OK")
    large = section(console, "PAGE_CACHE_LARGE_BEGIN", "PAGE_CACHE_LARGE_OK")
    large_fills = fills(large)
    expected = [str(index) for index in range(256 + 8)]
    assert large_fills[: len(expected)] == expected
    assert all(index == str(256 + 8) for index in large_fills[len(expected) :])
    assert hits(large) == []
