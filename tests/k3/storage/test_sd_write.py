from __future__ import annotations

import pytest

from tests.k3.harness import K3Phase, SHELL, run_phases


@pytest.mark.image("k3-shell-write-smp-2")
@pytest.mark.requires_sd_write
def test_sd_write(k3_board):
    run_phases(
        k3_board,
        [
            K3Phase(
                "write",
                SHELL,
                post_commands=(
                    "echo K3_SDW_DATA > /mnt/SDWRITE.TXT",
                    "mapfile -t lines < /mnt/SDWRITE.TXT; "
                    "echo K3_SDW_READ=${lines[0]}",
                ),
                required=(r"K3_SDW_READ=K3_SDW_DATA",),
            ),
            K3Phase(
                "persist",
                SHELL,
                post_commands=(
                    "mapfile -t lines < /mnt/SDWRITE.TXT; "
                    "echo K3_SDW_PERSIST=${lines[0]}",
                ),
                required=(r"K3_SDW_PERSIST=K3_SDW_DATA",),
            ),
        ],
        cleanup_phases=(
            K3Phase(
                "cleanup",
                SHELL,
                pre_commands=("fatrm mmc 0:1 SDWRITE.TXT",),
                post_commands=(
                    "[ -e /mnt/SDWRITE.TXT ] && echo K3_SDW_STILL "
                    "|| echo K3_SDW_GONE",
                ),
                required=(r"K3_SDW_GONE",),
            ),
        ),
    )
