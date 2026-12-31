from __future__ import annotations

import pytest

from tests.k3.harness import K3Phase, run_phases


@pytest.mark.parametrize(
    "harts",
    [
        pytest.param(1, marks=pytest.mark.image("k3-diag-smp-1"), id="1-hart"),
        pytest.param(
            2,
            marks=[
                pytest.mark.image("k3-diag-smp-2"),
                pytest.mark.default_suite,
            ],
            id="2-hart",
        ),
        pytest.param(8, marks=pytest.mark.image("k3-diag-smp-8"), id="8-hart"),
        pytest.param(16, marks=pytest.mark.image("k3-diag-smp-16"), id="16-hart"),
    ],
)
def test_diagnostic_boot(k3_board, harts):
    assert int(k3_board.target.info["smp"]) == harts
    run_phases(k3_board, [K3Phase("boot", "K3_BOOT_OK")])
