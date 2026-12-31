from __future__ import annotations

import pytest

from tests.qemu.harness import prepare_shell


@pytest.mark.image("qemu-smp-2")
@pytest.mark.default_suite
def test_vfs_domain_load(qemu):
    prepare_shell(qemu)
    qemu.command("dvfs", r"Test register and update vfs domain success")
    qemu.command("echo M1_DISK_OK", r"(?m)^M1_DISK_OK\s*$")
    qemu.assert_clean()
