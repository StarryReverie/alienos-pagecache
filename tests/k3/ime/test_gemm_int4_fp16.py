from __future__ import annotations

import pytest

from tests.k3.harness import K3Phase, SHELL, run_phases


@pytest.mark.image("k3-shell-smp-16")
def test_gemm_int4_fp16(k3_board):
    run_phases(
        k3_board,
        [
            K3Phase(
                "types",
                SHELL,
                post_commands=("ai /tests/imetypes",),
                required=(
                    r"IME_CORE\W+cpu=(8|9|10|11|12|13|14|15)",
                    r"IME_INT4 .*bad=0",
                    r"IME_HALF .*bad=0",
                    r"mib_s=",
                    r"IME_DONE .*ok=1",
                ),
                forbidden=(
                    r"IME_FAIL",
                    r"IME_SKIP",
                    r"IME_PIN_FAILED",
                    r"panicked at",
                ),
                counts=((r"IME_BENCH", 4),),
                post_wait=25.0,
                boot_timeout=180,
                timeout=900,
            )
        ],
    )
