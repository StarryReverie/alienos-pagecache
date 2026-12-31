from __future__ import annotations

import pytest

from tests.k3.harness import K3Phase, SHELL, run_phases


@pytest.mark.parametrize(
    "harts",
    [
        pytest.param(1, marks=pytest.mark.image("k3-shell-smp-1"), id="1-hart"),
        pytest.param(
            2,
            marks=[
                pytest.mark.image("k3-shell-smp-2"),
                pytest.mark.default_suite,
            ],
            id="2-hart",
        ),
        pytest.param(
            8,
            marks=[
                pytest.mark.image("k3-shell-smp-8"),
                pytest.mark.default_suite,
            ],
            id="8-hart",
        ),
        pytest.param(16, marks=pytest.mark.image("k3-shell-smp-16"), id="16-hart"),
    ],
)
def test_shell_boot(k3_board, harts):
    assert int(k3_board.target.info["smp"]) == harts
    run_phases(k3_board, [K3Phase("shell", SHELL)])
