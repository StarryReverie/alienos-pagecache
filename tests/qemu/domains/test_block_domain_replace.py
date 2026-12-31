from __future__ import annotations

import pytest

from tests.qemu.harness import prepare_shell


@pytest.mark.image("qemu-smp-2")
@pytest.mark.default_suite
def test_block_domain_replace(qemu):
    prepare_shell(qemu)
    qemu.command("/tests/dtest replace-block", r"(?m)^SWAP_OK\s*$")
    text = qemu.text()
    assert "SWAP_FAIL" not in text
    qemu.assert_clean()
