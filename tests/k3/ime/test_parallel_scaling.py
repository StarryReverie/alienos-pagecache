from __future__ import annotations

import pytest

from tests.k3.harness import K3Phase, SHELL, run_phases


@pytest.mark.image("k3-shell-smp-16")
def test_parallel_scaling(k3_board):
    run_phases(
        k3_board,
        [
            K3Phase(
                "parallel",
                SHELL,
                post_commands=("ai /tests/imepar",),
                required=(
                    r"PAR_IMPL .* w4_ratio_x100=.* w8_macs_s=",
                    r"PAR_KERNEL sweep",
                    r"PAR_SCALE name=1 harts=1 ",
                    r"PAR_SCALE name=2 harts=2 ",
                    r"PAR_SCALE name=4same harts=4 ",
                    r"PAR_SCALE name=4spread harts=4 ",
                    r"PAR_SCALE name=8 harts=8 .*bad=0",
                    r"PAR_DONE .*harts=8 .*bad=0 ok=1",
                ),
                forbidden=(
                    r"PAR_FAIL",
                    r"PAR_SKIP",
                    r"PAR_PIN_FAILED",
                    r"PAR_FORK_FAIL",
                    r"PAR_PIPE_FAIL",
                    r"PAR_CHILD_FAIL",
                    r"panicked at",
                ),
                counts=((r"PAR_SCALE", 5),),
                post_wait=30.0,
                boot_timeout=180,
                timeout=900,
            )
        ],
    )
