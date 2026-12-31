from __future__ import annotations

import pytest

from tests.qemu.harness import prepare_shell


@pytest.mark.image("qemu-smp-2")
@pytest.mark.default_suite
def test_reject_fs_domain_replace(qemu):
    prepare_shell(qemu)
    qemu.command("/tests/dtest reject-fs", r"(?m)^SWAP_REJECT_OK\s*$")
    text = qemu.text()
    assert "SWAP_FAIL" not in text
    qemu.assert_clean()
