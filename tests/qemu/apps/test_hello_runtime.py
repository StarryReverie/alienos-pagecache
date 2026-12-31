from __future__ import annotations

import pytest

from tests.qemu.harness import prepare_shell


@pytest.mark.image("qemu-smp-2")
@pytest.mark.default_suite
@pytest.mark.compat
def test_hello_runtime(qemu):
    prepare_shell(qemu)
    qemu.command("hello", r"(?m)^C_HELLO_DONE rc=0\s*$")
    qemu.assert_clean()
