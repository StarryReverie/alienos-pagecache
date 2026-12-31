from __future__ import annotations

import pytest


@pytest.mark.default_suite
@pytest.mark.parametrize(
    "harts",
    [
        pytest.param(1, marks=pytest.mark.image("qemu-smp-1"), id="1-hart"),
        pytest.param(2, marks=pytest.mark.image("qemu-smp-2"), id="2-hart"),
        pytest.param(4, marks=pytest.mark.image("qemu-smp-4"), id="4-hart"),
        pytest.param(8, marks=pytest.mark.image("qemu-smp-8"), id="8-hart"),
    ],
)
def test_hart_startup(qemu, harts):
    assert qemu.smp == harts
    qemu.wait_harts()
    qemu.assert_clean()
