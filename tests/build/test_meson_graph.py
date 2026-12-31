from __future__ import annotations

import json
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def test_meson_graph_configures_qemu_targets(tmp_path: Path):
    build = tmp_path / "build"
    setup = subprocess.run(
        ["meson", "setup", str(build), str(ROOT)],
        capture_output=True,
        text=True,
    )
    assert setup.returncode == 0, setup.stdout + setup.stderr
    manifest = json.loads((build / "image-manifest.json").read_text())
    assert "qemu-smp-1" in manifest["qemu"]
    assert "qemu-trace-smp-2" in manifest["qemu"]
    assert "qemu-crash-smp-2" in manifest["qemu"]
    introspect = subprocess.run(
        ["meson", "introspect", "--targets", str(build)],
        capture_output=True,
        text=True,
        check=True,
    )
    names = {item["name"] for item in json.loads(introspect.stdout)}
    assert {
        "qemu-smp-1",
        "qemu-smp-2",
        "qemu-smp-4",
        "qemu-smp-8",
        "qemu-trace-smp-2",
        "qemu-crash-smp-2",
    } <= names
    assert "qemu_kernel_smp_1" in names
    assert "qemu_disk_base" in names
