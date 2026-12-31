from __future__ import annotations

import pytest

from tests.qemu.memory.run import run_memory
from tests.qemu.memory.trace import expected_watermarks, memory_stats


@pytest.mark.image("qemu-trace-smp-2")
@pytest.mark.default_suite
@pytest.mark.memory_suite
def test_frame_accounting(qemu):
    console = run_memory(qemu, "accounting", "MEMORY_ACCOUNTING_OK")
    region = console.split("MEMORY_ACCOUNTING_BEGIN", 1)[1]
    snapshots = memory_stats(region)
    assert len(snapshots) >= 3
    before, mapped, freed = snapshots[:3]

    assert before["managed"] > 0
    low, high = expected_watermarks(before["managed"])
    assert before["low"] == low
    assert before["high"] == high
    assert 0 < low < high < before["managed"]
    assert before["free"] <= before["managed"]
    assert mapped["free"] <= before["free"] - 16
    assert freed["free"] >= mapped["free"] + 16
    assert freed["free"] <= before["free"]


@pytest.mark.parametrize(
    "memory_mb,min_managed",
    [
        pytest.param(
            2048,
            300000,
            id="default",
            marks=pytest.mark.image("qemu-trace-smp-2"),
        ),
        pytest.param(
            256,
            30000,
            id="lowmem",
            marks=pytest.mark.image("qemu-trace-lowmem-smp-2"),
        ),
    ],
)
@pytest.mark.default_suite
@pytest.mark.memory_suite
def test_memory_profile(qemu, memory_mb, min_managed):
    console = run_memory(qemu, "stats", "MEMORY_STATS_OK")
    region = console.split("MEMORY_STATS_BEGIN", 1)[1]
    stats = memory_stats(region)
    assert stats
    snapshot = stats[0]
    total_pages = memory_mb * 1024 * 1024 // 4096
    low, high = expected_watermarks(snapshot["managed"])
    assert snapshot["managed"] >= min_managed
    assert snapshot["managed"] < total_pages
    assert snapshot["low"] == low
    assert snapshot["high"] == high
    assert 0 < low < high < snapshot["managed"]
    assert snapshot["free"] <= snapshot["managed"]


@pytest.mark.parametrize(
    "profile",
    [
        pytest.param(
            "default",
            marks=pytest.mark.image("qemu-trace-smp-2"),
        ),
        pytest.param(
            "lowmem",
            marks=pytest.mark.image("qemu-trace-lowmem-smp-2"),
        ),
    ],
)
@pytest.mark.default_suite
@pytest.mark.memory_suite
def test_cache_reserve_denied(qemu, profile):
    console = run_memory(qemu, "stats", "MEMORY_STATS_OK")
    region = console.split("MEMORY_STATS_BEGIN", 1)[1]
    stats = memory_stats(region)
    assert stats
    initial = stats[0]
    managed = initial["managed"]
    low = min(initial["free"], managed - 33)
    high = low + 32
    marker = "MEMORY_RESERVE_DENIED_OK"
    console = run_memory(qemu, f"reserve-denied {low} {high}", marker, timeout=60.0)
    region = console.split("MEMORY_RESERVE_CHECK_BEGIN", 1)[1]
    snapshots = memory_stats(region)
    assert len(snapshots) >= 2
    before, after = snapshots[:2]
    assert before["low"] == low
    assert before["high"] == high
    assert after["pressure_events"] >= before["pressure_events"] + 1
    assert after["latched"] == 1
    assert after["last_request"] == 1
    assert after["last_free_before"] < low
    assert after["last_free_after"] == after["last_free_before"]
