from __future__ import annotations

import re

from tests.qemu.harness import prepare_shell


def run_memory(handle, arguments: str, marker: str, timeout: float = 30.0) -> str:
    prepare_shell(handle)
    handle.command(
        f"/tests/memory {arguments}",
        rf"(?m)^{re.escape(marker)}\s*$",
        timeout,
    )
    handle.assert_clean()
    return handle.text()
