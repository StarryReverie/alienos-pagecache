from __future__ import annotations

import pytest

from tests.qemu.harness import prepare_shell


@pytest.mark.image("qemu-smp-2")
@pytest.mark.default_suite
def test_fat_identity(qemu):
    prepare_shell(qemu)
    qemu.command("/tests/fat-identity", r"(?m)^FAT_IDENTITY_OK\s*$")
    qemu.assert_clean()
