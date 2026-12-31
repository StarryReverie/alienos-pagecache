from __future__ import annotations

import pytest

from tests.k3.harness import K3Phase, SHELL, run_phases


@pytest.mark.image("k3-shell-smp-16")
def test_preemption(k3_board):
    run_phases(
        k3_board,
        [
            K3Phase(
                "preempt",
                SHELL,
                post_commands=("ai /tests/aipreempt",),
                required=(
                    r"PREEMPT_PID .*cpu=(8|9|10|11|12|13|14|15)",
                    r"PREEMPT_DONE cpu=(8|9|10|11|12|13|14|15).*ok=1",
                ),
                forbidden=(
                    r"PREEMPT_DONE .*ok=0",
                    r"PREEMPT_PIN_FAILED",
                    r"PREEMPT_FORK_FAILED",
                    r"panicked at",
                ),
                post_wait=25.0,
                boot_timeout=180,
                timeout=900,
            )
        ],
    )
