from __future__ import annotations

import subprocess

import pytest

from tests.qemu.harness import prepare_shell


@pytest.mark.image("qemu-smp-2")
@pytest.mark.default_suite
def test_fat_write_readback(qemu):
    prepare_shell(qemu)
    qemu.command(
        "echo QEMU_FAT_OK > /tests/wtest.txt; read line < /tests/wtest.txt; echo GOT:$line",
        r"(?m)^GOT:QEMU_FAT_OK\s*$",
    )
    qemu.assert_clean()
    qemu.stop()
    result = subprocess.run(
        ["mtype", "-i", str(qemu.private_disk), "::/wtest.txt"],
        capture_output=True,
        text=True,
    )
    assert result.returncode == 0, result.stderr
    assert result.stdout.strip() == "QEMU_FAT_OK"
