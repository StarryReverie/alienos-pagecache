from __future__ import annotations

import pytest

from tests.qemu.page_cache.run import run_page_cache
from tests.qemu.page_cache.trace import fills, rejects, section


@pytest.mark.image("qemu-trace-smp-2")
@pytest.mark.default_suite
@pytest.mark.page_cache_suite
def test_mutation_race(qemu):
    console = run_page_cache(qemu, "mutate", "PAGE_CACHE_MUTATE_RACE_OK")
    region = section(
        console, "PAGE_CACHE_MUTATE_RACE_BEGIN", "PAGE_CACHE_MUTATE_RACE_OK"
    )
    assert rejects(region) == ["1"]
    assert fills(region) == ["1"]
