from __future__ import annotations

import pytest

from tests.qemu.page_cache.run import run_page_cache


@pytest.mark.image("qemu-smp-2")
@pytest.mark.default_suite
@pytest.mark.page_cache_suite
def test_basic_read(qemu):
    run_page_cache(qemu, "basic", "PAGE_CACHE_BASIC_OK")
