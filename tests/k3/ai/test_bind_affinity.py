from __future__ import annotations

import pytest

from tests.k3.harness import K3Phase, SHELL, run_phases


@pytest.mark.image("k3-shell-smp-16")
def test_bind_affinity(k3_board):
    run_phases(
        k3_board,
        [
            K3Phase(
                "affinity",
                SHELL,
                post_commands=("whereami", "ai /tests/whereami"),
                required=(
                    r"WHEREAMI cpu=[0-7] mask=",
                    r"WHEREAMI cpu=(8|9|10|11|12|13|14|15) mask=0xff00",
                ),
                post_wait=8.0,
                boot_timeout=180,
                timeout=900,
            )
        ],
    )
