from __future__ import annotations

import pytest

from tests.qemu.page_cache.run import run_page_cache
from tests.qemu.page_cache.trace import cache_events, section


@pytest.mark.image("qemu-trace-smp-2")
@pytest.mark.default_suite
@pytest.mark.page_cache_suite
def test_uncertain_identity(qemu):
    console = run_page_cache(qemu, "identity", "PAGE_CACHE_IDENTITY_OK")
    region = section(console, "PAGE_CACHE_IDENTITY_BEGIN", "PAGE_CACHE_IDENTITY_OK")
    assert cache_events(region) == []
