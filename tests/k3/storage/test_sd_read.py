from __future__ import annotations

import pytest

from tests.k3.harness import K3Phase, SHELL, run_phases


@pytest.mark.image("k3-shell-smp-2")
@pytest.mark.default_suite
def test_sd_read(k3_board):
    run_phases(
        k3_board,
        [
            K3Phase(
                "storage",
                SHELL,
                post_commands=(
                    "mapfile -t lines < /mnt/HELLO.TXT; "
                    "echo K3_SD_READ=${lines[0]}",
                ),
                required=(r"K3_SD_READ=alien k3 sd mount ok",),
            )
        ],
    )
