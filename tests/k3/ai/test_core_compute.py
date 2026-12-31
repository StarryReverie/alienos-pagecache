from __future__ import annotations

import pytest

from tests.k3.harness import K3Phase, SHELL, run_phases


@pytest.mark.image("k3-shell-smp-16")
def test_core_compute(k3_board):
    run_phases(
        k3_board,
        [
            K3Phase(
                "compute",
                SHELL,
                post_commands=("aicore", "ai /tests/aicore"),
                required=(
                    r"AI_OK .*vlenb=32",
                    r"AI_OK .*vlenb=128",
                    r"AI_DONE cpu=[0-7]",
                    r"AI_DONE cpu=(8|9|10|11|12|13|14|15)",
                    r"BENCH dot8 ",
                    r"BENCH fma32 ",
                    r"BENCH dot8_scalar ",
                ),
                forbidden=(r"AI_FAIL", r"AI_PIN_FAILED", r"panicked at"),
                agree=(r"AI_OK sum8=(-?\d+)",),
                post_wait=25.0,
                boot_timeout=180,
                timeout=900,
            )
        ],
    )
