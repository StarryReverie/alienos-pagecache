from __future__ import annotations

import pytest

from tests.qemu.harness import prepare_shell


@pytest.mark.image("qemu-smp-2")
@pytest.mark.default_suite
@pytest.mark.page_cache_suite
def test_mmap_vfs_replace_reject(qemu):
    prepare_shell(qemu)
    qemu.command("dvfs map-reject", r"(?m)^SWAP_MAPPED_REJECT_OK\s*$")
    qemu.assert_clean()
