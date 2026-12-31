from __future__ import annotations

import pytest

from tests.k3.harness import K3Phase, SHELL, run_phases


@pytest.mark.image("k3-shell-smp-2")
def test_reject_affinity(k3_board):
    run_phases(
        k3_board,
        [
            K3Phase(
                "reject",
                SHELL,
                post_commands=("whereami", "ai /tests/whereami"),
                required=(
                    r"WHEREAMI cpu=[0-1] mask=",
                    r"AI_BIND_FAILED ret=-22",
                ),
                post_wait=8.0,
                timeout=900,
            )
        ],
    )
