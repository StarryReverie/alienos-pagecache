from __future__ import annotations

import pytest

from tests.qemu.page_cache.run import run_page_cache


@pytest.mark.parametrize(
    "harts",
    [
        pytest.param(1, marks=pytest.mark.image("qemu-trace-smp-1")),
        pytest.param(2, marks=pytest.mark.image("qemu-trace-smp-2")),
        pytest.param(4, marks=pytest.mark.image("qemu-trace-smp-4")),
        pytest.param(8, marks=pytest.mark.image("qemu-trace-smp-8")),
    ],
)
@pytest.mark.default_suite
@pytest.mark.page_cache_suite
def test_mmap_lifecycle(qemu, harts):
    qemu.wait_boot()
    run_page_cache(qemu, "mmap-lifecycle", "PAGE_CACHE_MMAP_LIFECYCLE_OK")
