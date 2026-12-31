from __future__ import annotations

import pytest

from tests.k3.harness import K3Phase, SHELL, run_phases


@pytest.mark.image("k3-shell-smp-16")
def test_reject_cross_class_migration(k3_board):
    run_phases(
        k3_board,
        [
            K3Phase(
                "vbind",
                SHELL,
                post_commands=("vbind", "ai /tests/vbind"),
                required=(
                    r"VBIND_REJECT cpu=[0-7] ret=-22",
                    r"VBIND_REJECT cpu=(8|9|10|11|12|13|14|15) ret=-22",
                ),
                post_wait=8.0,
                boot_timeout=180,
                timeout=900,
            )
        ],
    )
