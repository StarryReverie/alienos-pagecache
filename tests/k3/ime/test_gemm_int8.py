from __future__ import annotations

import pytest

from tests.k3.harness import K3Phase, SHELL, run_phases


@pytest.mark.image("k3-shell-smp-16")
def test_gemm_int8(k3_board):
    run_phases(
        k3_board,
        [
            K3Phase(
                "ime",
                SHELL,
                post_commands=("ai /tests/imecore",),
                required=(
                    r"IME_CORE\W+cpu=(8|9|10|11|12|13|14|15)",
                    r"vlenb=128",
                    r"IME_GEMM .*bad=0",
                    r"macs_s=",
                    r"mib_s=",
                    r"IME_DONE .*ok=1",
                ),
                counts=((r"IME_BENCH", 3),),
                forbidden=(
                    r"IME_FAIL",
                    r"IME_SKIP",
                    r"IME_PIN_FAILED",
                    r"panicked at",
                ),
                post_wait=20.0,
                boot_timeout=180,
                timeout=900,
            )
        ],
    )
