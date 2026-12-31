from __future__ import annotations

import pytest


@pytest.mark.image("qemu-smp-2")
def test_shell_boot(qemu):
    qemu.wait_boot()
    qemu.wait_shell()
    qemu.command("echo BOOT_SHELL_OK", r"(?m)^BOOT_SHELL_OK\s*$")
    qemu.assert_clean()
