from __future__ import annotations

import pytest

from tests.qemu.page_cache.run import run_page_cache


@pytest.mark.image("qemu-trace-smp-2")
@pytest.mark.default_suite
@pytest.mark.page_cache_suite
def test_mmap_smp_alias(qemu):
    run_page_cache(
        qemu, "mmap-smp-alias", "PAGE_CACHE_MMAP_SMP_ALIAS_OK", timeout=90.0
    )
