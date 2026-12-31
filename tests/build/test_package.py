from __future__ import annotations

import gzip
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PACKAGE = ROOT / "build-system" / "package.py"
MANIFEST = ROOT / "build-system" / "manifest.py"


def test_initramfs_is_reproducible(tmp_path: Path):
    source = tmp_path / "init"
    source.write_bytes(b"init-bytes")
    source.chmod(0o755)
    outputs = []
    for index in range(2):
        output = tmp_path / f"initramfs-{index}.cpio.gz"
        result = subprocess.run(
            [
                "python3",
                str(PACKAGE),
                "initramfs",
                "--output",
                str(output),
                "--file",
                f"{source}::init",
                "--symlink",
                "bin/sh::bash",
                "--text",
                "tests/note::hello world",
            ],
            capture_output=True,
            text=True,
        )
        assert result.returncode == 0, result.stderr
        outputs.append(output.read_bytes())
    assert outputs[0] == outputs[1]
    payload = gzip.decompress(outputs[0])
    assert b"init" in payload
    assert b"bin/sh" in payload
    assert b"hello world" in payload


def test_fat_packaging_contains_explicit_entries(tmp_path: Path):
    source = tmp_path / "program"
    source.write_bytes(b"elf")
    output = tmp_path / "disk.img"
    result = subprocess.run(
        [
            "python3",
            str(PACKAGE),
            "fat",
            "--output",
            str(output),
            "--size-mb",
            "16",
            "--text",
            "hello.txt::hello from fat",
            "--dir",
            "domains",
            "--file",
            f"{source}::domains/entry",
            "--file",
            f"{source}::root-entry",
        ],
        capture_output=True,
        text=True,
    )
    assert result.returncode == 0, result.stderr
    text = subprocess.run(
        ["mtype", "-i", str(output), "::/hello.txt"],
        capture_output=True,
        text=True,
        check=True,
    )
    assert text.stdout == "hello from fat"
    for path in ("::/domains/entry", "::/root-entry"):
        listed = subprocess.run(
            ["mtype", "-i", str(output), path],
            capture_output=True,
            check=True,
        )
        assert listed.stdout == b"elf"


def test_failed_fat_packaging_keeps_old_output(tmp_path: Path):
    output = tmp_path / "disk.img"
    output.write_bytes(b"old-output")
    result = subprocess.run(
        [
            "python3",
            str(PACKAGE),
            "fat",
            "--output",
            str(output),
            "--size-mb",
            "16",
            "--file",
            f"{tmp_path / 'missing'}::missing",
        ],
        capture_output=True,
        text=True,
    )
    assert result.returncode == 1
    assert output.read_bytes() == b"old-output"


def test_manifest_lists_qemu_targets(tmp_path: Path):
    output = tmp_path / "manifest.json"
    result = subprocess.run(
        [
            "python3",
            str(MANIFEST),
            "--output",
            str(output),
            "--qemu-harts",
            "1,2,4,8,12",
            "--have-models",
            "--k3-harts",
            "1,2,8,16,32",
            "--k3-nvme",
        ],
        capture_output=True,
        text=True,
    )
    assert result.returncode == 0, result.stderr
    import json

    manifest = json.loads(output.read_text())
    assert "qemu-smp-1" in manifest["qemu"]
    assert "qemu-smp-12" in manifest["qemu"]
    assert manifest["qemu"]["qemu-trace-smp-2"]["initramfs"] == "qemu_initramfs_trace.cpio.gz"
    assert manifest["qemu"]["qemu-trace-smp-2"]["memory_mb"] == 2048
    assert manifest["qemu"]["qemu-trace-lowmem-smp-2"]["memory_mb"] == 256
    assert manifest["qemu"]["qemu-trace-lowmem-smp-2"]["initramfs"] == "qemu_initramfs_trace.cpio.gz"
    assert manifest["qemu"]["qemu-trace-pressure-smp-2"]["disk"] == "qemu_disk_pressure.img"
    assert manifest["qemu"]["qemu-trace-smp-1"]["initramfs"] == "qemu_initramfs_trace.cpio.gz"
    assert manifest["qemu"]["qemu-crash-smp-2"]["initramfs"] == "qemu_initramfs_crash.cpio.gz"
    assert manifest["qemu"]["qemu-models-smp-2"]["disk"] == "qemu_disk_models.img"
    assert manifest["k3"]["k3-diag-smp-32"]["kernel"] == "k3_kernel_diag_smp_32"
    assert manifest["k3"]["k3-diag-smp-32"]["initramfs"] == "k3_initramfs_diag.cpio.gz"
    assert manifest["k3"]["k3-shell-smp-16"]["image"] == "k3_fit_shell_smp_16.itb"
    assert (
        manifest["k3"]["k3-shell-write-smp-2"]["initramfs"]
        == "k3_initramfs_shell_write.cpio.gz"
    )
    assert manifest["k3"]["k3-shell-nvme-smp-2"]["nvme"] == "k3_nvme.img"
