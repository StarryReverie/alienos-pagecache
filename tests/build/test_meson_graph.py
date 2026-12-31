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
    assert "qemu-trace-lowmem-smp-2" in manifest["qemu"]
    assert "qemu-trace-pressure-smp-2" in manifest["qemu"]
    assert "qemu-trace-smp-8" in manifest["qemu"]
    assert "qemu-crash-smp-2" in manifest["qemu"]
    assert "k3-diag-smp-1" in manifest["k3"]
    assert "k3-shell-smp-16" in manifest["k3"]
    assert "k3-shell-write-smp-2" in manifest["k3"]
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
        "qemu-trace-lowmem-smp-2",
        "qemu-trace-pressure-smp-2",
        "qemu-crash-smp-2",
        "k3-diag-smp-1",
        "k3-shell-smp-2",
        "k3-shell-write-smp-2",
    } <= names
    assert "qemu_kernel_smp_1" in names
    assert "qemu_disk_base" in names
    assert "qemu_disk_pressure" in names
    assert {
        "qemu_domains_normal",
        "qemu_domain_trace_gvfs",
        "qemu_domain_crash_gvirtio_mmio_block",
        "k3_domains_shell",
        "k3_domain_shell_write_gk3_sd",
    } <= names
    assert "qemu_domain_normal_gvfs" not in names


def test_meson_graph_options_add_extra_harts_and_k3_variants(tmp_path: Path):
    build = tmp_path / "build"
    setup = subprocess.run(
        [
            "meson",
            "setup",
            str(build),
            str(ROOT),
            "-Dextra_qemu_harts=12",
            "-Dextra_k3_harts=32",
            "-Dk3_nvme_image=true",
            "-Dk3_pcie_probe=true",
            "-Dk3_pcie_init=true",
        ],
        capture_output=True,
        text=True,
    )
    assert setup.returncode == 0, setup.stdout + setup.stderr
    manifest = json.loads((build / "image-manifest.json").read_text())
    assert "qemu-smp-12" in manifest["qemu"]
    assert "k3-diag-smp-32" in manifest["k3"]
    assert "k3-shell-nvme-smp-2" in manifest["k3"]
    introspect = subprocess.run(
        ["meson", "introspect", "--targets", str(build)],
        capture_output=True,
        text=True,
        check=True,
    )
    names = {item["name"] for item in json.loads(introspect.stdout)}
    assert "qemu-smp-12" in names
    assert "k3-diag-smp-32" in names
    assert "k3-shell-nvme-smp-2" in names
    assert "k3_nvme_image" in names
