from __future__ import annotations

import pytest

from tests.qemu.page_cache.run import run_page_cache
from tests.qemu.page_cache.trace import fills, section


@pytest.mark.image("qemu-trace-smp-2")
@pytest.mark.default_suite
@pytest.mark.page_cache_suite
def test_mmap_sharing(qemu):
    console = run_page_cache(qemu, "mmap-sharing", "PAGE_CACHE_MMAP_SHARING_OK")
    fault = section(console, "PAGE_CACHE_MMAP_SHARING_FAULT_BEGIN", "PAGE_CACHE_MMAP_SHARING_FAULT_END")
    read = section(console, "PAGE_CACHE_MMAP_SHARING_READ_BEGIN", "PAGE_CACHE_MMAP_SHARING_READ_END")
    assert fills(fault) == ["1"]
    assert fills(read) == ["1"]
