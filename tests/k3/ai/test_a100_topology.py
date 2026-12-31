from __future__ import annotations

import pytest

from tests.k3.harness import K3Phase, run_phases


@pytest.mark.image("k3-diag-smp-16")
def test_a100_topology(k3_board):
    run_phases(
        k3_board,
        [
            K3Phase(
                "boot",
                "K3_SMP_READY=16",
                required=(r"class=A100", r"vlenb=128"),
                boot_timeout=240,
                timeout=900,
            )
        ],
    )
