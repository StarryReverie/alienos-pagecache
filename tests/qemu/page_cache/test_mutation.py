from __future__ import annotations

import pytest

from tests.qemu.page_cache.run import run_page_cache
from tests.qemu.page_cache.trace import fills, section


@pytest.mark.image("qemu-trace-smp-2")
@pytest.mark.default_suite
@pytest.mark.page_cache_suite
def test_mutation_invalidation(qemu):
    console = run_page_cache(qemu, "mutation", "PAGE_CACHE_MUTATION_OK")
    cold = section(console, "PAGE_CACHE_MUTATION_BEGIN", "PAGE_CACHE_MUTATION_WRITE")
    write = section(console, "PAGE_CACHE_MUTATION_WRITE", "PAGE_CACHE_MUTATION_TRUNCATE")
    truncate = section(console, "PAGE_CACHE_MUTATION_TRUNCATE", "PAGE_CACHE_MUTATION_OK")
    assert fills(cold) == ["0", "1"]
    assert fills(write) == ["1"]
    assert fills(truncate) == ["1"]
