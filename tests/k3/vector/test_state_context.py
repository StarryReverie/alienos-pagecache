from __future__ import annotations

import pytest

from tests.k3.harness import K3Phase, SHELL, run_phases


@pytest.mark.image("k3-shell-smp-16")
def test_state_context(k3_board):
    run_phases(
        k3_board,
        [
            K3Phase(
                "vstate",
                SHELL,
                post_commands=("vstate", "ai /tests/vstate"),
                required=(
                    r"VSTATE_DONE cpu=[0-7]",
                    r"VSTATE_DONE cpu=(8|9|10|11|12|13|14|15)",
                    r"vlenb=32",
                    r"vlenb=128",
                ),
                post_wait=10.0,
                boot_timeout=180,
                timeout=900,
            )
        ],
    )
