from __future__ import annotations

import pytest

from tests.qemu.harness import prepare_shell


@pytest.mark.image("qemu-trace-smp-2")
@pytest.mark.default_suite
def test_vfs_replace_during_reclaim(qemu):
    prepare_shell(qemu)
    qemu.command("dvfs replace-reclaim", r"(?m)^SWAP_RECLAIM_OK\s*$", timeout=60.0)
    text = qemu.text()
    assert "SWAP_FAIL" not in text
    qemu.assert_clean()
