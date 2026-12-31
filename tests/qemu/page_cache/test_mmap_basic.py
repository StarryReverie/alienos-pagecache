from __future__ import annotations

import pytest

from tests.qemu.page_cache.run import run_page_cache


@pytest.mark.image("qemu-trace-smp-2")
@pytest.mark.default_suite
@pytest.mark.page_cache_suite
def test_mmap_basic(qemu):
    run_page_cache(qemu, "mmap-basic", "PAGE_CACHE_MMAP_BASIC_OK")
