from __future__ import annotations

import os
import re
import time
from pathlib import Path

import pytest

from tests.qemu.harness import QemuHandle, copy_disk, sha256_file
from tests.support.pty import QemuSession

ROOT = Path(__file__).resolve().parents[2]


@pytest.fixture
def qemu(request, image_build, pytestconfig, tmp_path):
    marker = request.node.get_closest_marker("image")
    if marker is None:
        pytest.fail("qemu fixture requires an image marker")
    target_name = str(marker.args[0])
    if not target_name.startswith("qemu-"):
        pytest.fail(f"qemu fixture received non-QEMU target {target_name!r}")
    built = image_build.target(target_name)
    kernel = built.artifact("kernel")
    initramfs = built.artifact("initramfs")
    base_disk = built.artifact("disk")
    for path in (kernel, initramfs, base_disk):
        if not path.is_file():
            pytest.fail(f"missing QEMU image part: {path}")

    private_disk = tmp_path / "sdcard.img"
    copy_disk(base_disk, private_disk)
    base_hash = sha256_file(base_disk)
    log_dir = Path(pytestconfig.getoption("log_dir"))
    log_dir.mkdir(parents=True, exist_ok=True)
    stamp = time.strftime("%Y%m%d-%H%M%S")
    safe_node = re.sub(r"[^A-Za-z0-9_.-]+", "-", request.node.nodeid)
    log_path = log_dir / f"{stamp}-{safe_node}.log"

    argv = [
        "qemu-system-riscv64",
        "-M",
        "virt",
        "-bios",
        "default",
        "-m",
        f"{int(built.info.get('memory_mb', 2048))}M",
        "-smp",
        str(int(built.info["smp"])),
        "-nographic",
        "-kernel",
        str(kernel),
        "-initrd",
        str(initramfs),
        "-append",
        "rdinit=/init",
        "-drive",
        f"file={private_disk},if=none,format=raw,id=x0",
        "-device",
        "virtio-blk-device,drive=x0",
        "-device",
        "virtio-net-device,netdev=net0",
        "-netdev",
        "user,id=net0",
    ]
    session = QemuSession(argv, cwd=ROOT, env=os.environ.copy())
    handle = QemuHandle(
        target=built,
        session=session,
        private_disk=private_disk,
        base_disk=base_disk,
        base_hash=base_hash,
        log_path=log_path,
    )
    try:
        yield handle
    finally:
        failures = []
        try:
            handle.stop()
        except Exception as error:  # noqa: BLE001
            failures.append(error)
        try:
            handle.verify_base_disk()
        except Exception as error:  # noqa: BLE001
            failures.append(error)
        call_report = getattr(request.node, "_report_call", None)
        result = "FAIL" if call_report is not None and call_report.failed else "PASS"
        try:
            handle.save_log(result)
        except Exception as error:  # noqa: BLE001
            failures.append(error)
        if failures:
            raise failures[0]
