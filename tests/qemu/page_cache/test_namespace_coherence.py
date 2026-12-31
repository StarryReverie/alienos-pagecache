from __future__ import annotations

import pytest

from tests.qemu.page_cache.run import run_page_cache


@pytest.mark.image("qemu-trace-smp-2")
@pytest.mark.default_suite
@pytest.mark.page_cache_suite
def test_namespace_coherence(qemu):
    run_page_cache(qemu, "namespace", "PAGE_CACHE_NAMESPACE_OK")
