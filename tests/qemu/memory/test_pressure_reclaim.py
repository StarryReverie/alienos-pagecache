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


@pytest.mark.image("qemu-trace-smp-2")
@pytest.mark.default_suite
@pytest.mark.memory_suite
def test_idle_mapper_reclaimed_by_anonymous_consumer(qemu):
    file_pages = 520
    run_memory(qemu, "warm-active", "MEMORY_WARM_ACTIVE_OK", timeout=60.0)
    console = run_memory(
        qemu,
        f"idle-pressure {file_pages} 512",
        "MEMORY_IDLE_OK",
        timeout=120.0,
    )
    full_region = console.split("MEMORY_IDLE_BEGIN", 1)[1]
    before_region = full_region.split("MEMORY_IDLE_BEFORE_BEGIN", 1)[1].split(
        "MEMORY_IDLE_PHASE1_BEGIN", 1
    )[0]
    after_region = full_region.split("MEMORY_IDLE_AFTER_BEGIN", 1)[1].split(
        "MEMORY_IDLE_VERIFY_BEGIN", 1
    )[0]
    warm_region = full_region.split("MEMORY_IDLE_WARM_BEGIN", 1)[1].split(
        "MEMORY_IDLE_SECOND_BEGIN", 1
    )[0]
    second_region = full_region.split("MEMORY_IDLE_SECOND_BEGIN", 1)[1]

    before = cache_stats(before_region)[0]
    after = cache_stats(after_region)[0]
    warm = cache_stats(warm_region)[0]
    second = cache_stats(second_region)[0]
    assert "MEMORY_IDLE_CHILD_OK" in full_region
    phase1_region = full_region.split("MEMORY_IDLE_PHASE1_BEGIN", 1)[1].split(
        "MEMORY_IDLE_PHASE2_BEGIN", 1
    )[0]
    phase2_region = full_region.split("MEMORY_IDLE_PHASE2_BEGIN", 1)[1].split(
        "MEMORY_IDLE_CHILD_OK", 1
    )[0]
    phase1 = cache_stats(phase1_region)[0]
    phase2 = cache_stats(phase2_region)[0]
    assert phase1["active_pressure_releases"] > before["active_pressure_releases"]
    assert phase1["mapped_pressure_releases"] == before["mapped_pressure_releases"]
    assert phase2["mapped_pressure_releases"] > phase1["mapped_pressure_releases"]
    assert after["active_ready"] < before["active_ready"]
    assert after["mapped_ready"] < before["mapped_ready"]
    assert warm["mapped_ready"] == file_pages
    assert second["mapped_ready"] == file_pages
    assert second["misses"] == warm["misses"]
    assert second["evictions"] == warm["evictions"]
    assert second["quarantined"] == 0


@pytest.mark.image("qemu-trace-pressure-smp-2")
@pytest.mark.default_suite
@pytest.mark.memory_suite
def test_file_mapping_traversal_exceeds_available_memory(qemu):
    pages = 18000
    console = run_memory(
        qemu,
        f"beyond-ram {pages}",
        "MEMORY_BEYOND_OK",
        timeout=240.0,
    )
    region = console.split("MEMORY_BEYOND_CHECK_BEGIN", 1)[1]
    snapshots = cache_stats(region)
    assert snapshots
    final = snapshots[-1]
    assert final["mapped_pressure_releases"] > 0
    assert final["pressure_releases"] > 0
    assert final["quarantined"] == 0


@pytest.mark.image("qemu-trace-smp-2")
@pytest.mark.default_suite
@pytest.mark.memory_suite
def test_mapped_cache_unmap_during_reclaim(qemu):
    console = run_memory(
        qemu,
        "revoke-race",
        "MEMORY_REVOKE_RACE_OK",
        timeout=120.0,
    )
    region = console.split("MEMORY_REVOKE_RACE_BEGIN", 1)[1]
    snapshots = cache_stats(region)
    assert len(snapshots) >= 3
    before, paused, after = snapshots[:3]
    assert before["mapped_ready"] == 1
    assert paused["mapped_ready"] == 0
    assert paused["retired"] >= 1
    assert paused["quarantined"] == 0
    assert after["mapped_ready"] == 0
    assert after["retired"] == 0
    assert after["pinned"] == 0
    assert after["quarantined"] == 0
    assert after["mapped_pressure_releases"] >= before["mapped_pressure_releases"] + 1


@pytest.mark.image("qemu-trace-smp-2")
@pytest.mark.default_suite
@pytest.mark.memory_suite
def test_mapped_cache_fence_failure_quarantines_and_releases(qemu):
    console = run_memory(
        qemu,
        "fence-quarantine",
        "MEMORY_FENCE_OK",
        timeout=120.0,
    )
    region = console.split("MEMORY_FENCE_CHECK_BEGIN", 1)[1]
    snapshots = cache_stats(region)
    assert len(snapshots) >= 3
    before, after, released = snapshots[:3]
    assert before["quarantined"] == 0
    assert after["quarantined"] == before["quarantined"] + 1
    assert after["quarantined"] > 0
    assert after["retired"] >= 1
    assert after["mapped_ready"] < before["mapped_ready"]
    assert after["mapped_pressure_releases"] == before["mapped_pressure_releases"]
    assert released["quarantined"] == 0
    assert released["retired"] == 0
    assert released["mapped_ready"] == after["mapped_ready"]
    assert released["pinned"] == 0
