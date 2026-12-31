from __future__ import annotations

import pytest

from tests.qemu.memory.run import run_memory
from tests.qemu.memory.trace import memory_stats
from tests.qemu.page_cache.trace import stats as cache_stats


@pytest.mark.image("qemu-trace-smp-2")
@pytest.mark.default_suite
@pytest.mark.memory_suite
def test_active_cache_reclaimed_for_anonymous_demand(qemu):
    run_memory(qemu, "warm-active", "MEMORY_WARM_ACTIVE_OK", timeout=60.0)
    console = run_memory(qemu, "stats", "MEMORY_STATS_OK")
    region = console.split("MEMORY_STATS_BEGIN", 1)[1]
    stats = memory_stats(region)
    cache = cache_stats(region)
    assert stats
    assert cache
    initial = stats[0]
    assert cache[0]["active_ready"] > 0

    low = initial["free"] - 64
    high = low + 32
    pages = 96
    console = run_memory(
        qemu,
        f"active-pressure {low} {high} {pages}",
        "MEMORY_ACTIVE_PRESSURE_OK",
        timeout=60.0,
    )
    region = console.split("MEMORY_ACTIVE_CHECK_BEGIN", 1)[1]
    snapshots = memory_stats(region)
    cache_snapshots = cache_stats(region)
    assert len(snapshots) >= 2
    assert len(cache_snapshots) >= 2
    before, after = snapshots[:2]
    cache_before, cache_after = cache_snapshots[:2]
    assert before["low"] == low
    assert before["high"] == high
    assert after["pressure_events"] > before["pressure_events"]
    assert cache_after["active_pressure_releases"] > cache_before["active_pressure_releases"]
    assert cache_after["pressure_releases"] > cache_before["pressure_releases"]
    assert cache_after["active_ready"] < cache_before["active_ready"]


@pytest.mark.image("qemu-trace-smp-2")
@pytest.mark.default_suite
@pytest.mark.memory_suite
def test_mapped_cache_reclaimed_for_anonymous_demand(qemu):
    pages = 300
    anon_pages = 128
    console = run_memory(
        qemu,
        f"mapped-pressure {pages} {anon_pages}",
        "MEMORY_MAPPED_PRESSURE_OK",
        timeout=60.0,
    )
    region = console.split("MEMORY_MAPPED_CHECK_BEGIN", 1)[1]
    snapshots = memory_stats(region)
    cache_snapshots = cache_stats(region)
    assert len(snapshots) >= 2
    assert len(cache_snapshots) >= 2
    before, after = snapshots[:2]
    cache_before, cache_after = cache_snapshots[:2]
    assert cache_before["mapped_ready"] == pages
    assert after["pressure_events"] > before["pressure_events"]
    assert cache_after["mapped_pressure_releases"] > cache_before["mapped_pressure_releases"]
    assert cache_after["pressure_releases"] > cache_before["pressure_releases"]
    assert cache_after["mapped_ready"] < cache_before["mapped_ready"]


@pytest.mark.image("qemu-trace-smp-2")
@pytest.mark.default_suite
@pytest.mark.memory_suite
def test_mapped_alias_reclaimed_in_bounded_batches(qemu):
    aliases = 40
    console = run_memory(
        qemu,
        f"mapped-alias-pressure {aliases} 128",
        "MEMORY_MAPPED_ALIAS_OK",
        timeout=60.0,
    )
    region = console.split("MEMORY_MAPPED_ALIAS_CHECK_BEGIN", 1)[1]
    snapshots = memory_stats(region)
    cache_snapshots = cache_stats(region)
    assert len(snapshots) >= 2
    assert len(cache_snapshots) >= 2
    before, after = snapshots[:2]
    cache_before, cache_after = cache_snapshots[:2]
    assert cache_before["mapped_ready"] == 1
    assert after["pressure_events"] > before["pressure_events"]
    assert cache_after["mapped_pressure_releases"] == (
        cache_before["mapped_pressure_releases"] + 1
    )
    assert cache_after["quarantined"] == cache_before["quarantined"]
    assert cache_after["mapped_ready"] == 0


@pytest.mark.image("qemu-trace-lowmem-smp-2")
@pytest.mark.default_suite
@pytest.mark.memory_suite
def test_anonymous_allocation_waits_for_reclaimed_frames(qemu):
    run_memory(qemu, "warm-active", "MEMORY_WARM_ACTIVE_OK", timeout=60.0)
    console = run_memory(qemu, "stats", "MEMORY_STATS_OK")
    region = console.split("MEMORY_STATS_BEGIN", 1)[1]
    stats = memory_stats(region)
    cache = cache_stats(region)
    assert stats
    assert cache
    initial = stats[0]
    active = cache[0]["active_ready"]
    assert active > 32
    pages = initial["free"] + max(active // 2, 16)
    console = run_memory(
        qemu,
        f"pressure-exhaust {pages}",
        "MEMORY_EXHAUST_OK",
        timeout=120.0,
    )
    region = console.split("MEMORY_EXHAUST_CHECK_BEGIN", 1)[1]
    snapshots = memory_stats(region)
    cache_snapshots = cache_stats(region)
    assert len(snapshots) >= 2
    assert len(cache_snapshots) >= 2
    before, after = snapshots[:2]
    cache_before, cache_after = cache_snapshots[:2]
    assert after["pressure_events"] > before["pressure_events"]
    assert cache_after["active_pressure_releases"] > cache_before["active_pressure_releases"]
    assert cache_after["pressure_releases"] > cache_before["pressure_releases"]
