from __future__ import annotations

import pytest

from tests.qemu.page_cache.run import run_page_cache
from tests.qemu.page_cache.trace import section, stats


@pytest.mark.image("qemu-trace-smp-2")
@pytest.mark.default_suite
@pytest.mark.page_cache_suite
def test_mmap_quota(qemu):
    console = run_page_cache(qemu, "mmap-quota", "PAGE_CACHE_MMAP_QUOTA_OK")
    region = section(
        console, "PAGE_CACHE_MMAP_QUOTA_BEGIN", "PAGE_CACHE_MMAP_QUOTA_OK"
    )
    snapshots = stats(region)
    assert len(snapshots) == 6
    before, read, mapped_first, mapped_second, one_unmapped, last_unmapped = snapshots

    assert before["active_quota"] == 256
    assert read["active_ready"] == before["active_ready"] + 1
    assert read["active_slots"] == before["active_slots"] + 1
    assert read["mapped_ready"] == before["mapped_ready"]

    assert mapped_first["active_ready"] == read["active_ready"] - 1
    assert mapped_first["active_slots"] == read["active_slots"] - 1
    assert mapped_first["mapped_ready"] == read["mapped_ready"] + 1

    assert mapped_second["active_ready"] == mapped_first["active_ready"]
    assert mapped_second["active_slots"] == mapped_first["active_slots"]
    assert mapped_second["mapped_ready"] == mapped_first["mapped_ready"]

    assert one_unmapped["active_ready"] == mapped_second["active_ready"]
    assert one_unmapped["active_slots"] == mapped_second["active_slots"]
    assert one_unmapped["mapped_ready"] == mapped_second["mapped_ready"]

    assert last_unmapped["active_ready"] == mapped_first["active_ready"] + 1
    assert last_unmapped["active_slots"] == mapped_first["active_slots"] + 1
    assert last_unmapped["mapped_ready"] == mapped_first["mapped_ready"] - 1
    for snapshot in snapshots:
        assert snapshot["active_slots"] <= snapshot["active_quota"]
        assert snapshot["active_ready"] + snapshot["active_loading"] == snapshot["active_slots"]
