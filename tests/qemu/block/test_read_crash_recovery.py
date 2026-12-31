from __future__ import annotations

import pytest

from tests.qemu.harness import prepare_shell


@pytest.mark.image("qemu-crash-smp-2")
@pytest.mark.default_suite
def test_read_crash_recovery(qemu):
    prepare_shell(qemu)
    qemu.wait_for(r"blk crash trick")
    qemu.wait_for(r"catch unwind error")
    qemu.wait_for(r"domain crash, try restart domain")
    qemu.wait_for(r"try reread block")
    qemu.command(
        "mapfile -t lines < /tests/hello.txt; echo M6_FILE:${lines[0]}",
        r"(?m)^M6_FILE:alien isolation block read ok\s*$",
    )
    qemu.assert_clean(allow_domain_panic=True)
