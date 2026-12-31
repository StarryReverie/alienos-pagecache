from __future__ import annotations

import pytest

from tests.k3.harness import K3Phase, SHELL, run_phases


@pytest.mark.image("k3-shell-smp-2")
@pytest.mark.default_suite
def test_link_down_fallback(k3_board):
    run_phases(
        k3_board,
        [
            K3Phase(
                "pcie",
                SHELL,
                post_commands=("echo K3_PCIE_DONE",),
                required=(
                    r"K3 PCIe: .*link down",
                    r"fatfs mount success",
                    r"K3_PCIE_DONE",
                ),
            )
        ],
    )
