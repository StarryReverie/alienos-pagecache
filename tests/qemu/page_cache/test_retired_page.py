from __future__ import annotations

import pytest

from tests.qemu.page_cache.run import run_page_cache
from tests.qemu.page_cache.trace import section, stats


@pytest.mark.image("qemu-trace-smp-2")
@pytest.mark.default_suite
@pytest.mark.page_cache_suite
def test_retired_lifetime(qemu):
    console = run_page_cache(qemu, "retired", "PAGE_CACHE_RETIRED_OK")
    region = section(console, "PAGE_CACHE_RETIRED_BEGIN", "PAGE_CACHE_RETIRED_OK")
    snapshots = stats(region)
    assert len(snapshots) >= 2
    pinned = snapshots[0]
    released = snapshots[-1]
    assert pinned["pinned"] == 1
    assert pinned["retired"] == 0
    assert released["pinned"] == 0
    assert released["retired"] == 0
    assert released["loading"] == 0
