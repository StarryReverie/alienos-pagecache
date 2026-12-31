#!/usr/bin/env python3
"""Write the Meson image target manifest consumed by pytest."""

from __future__ import annotations

import argparse
import json
from pathlib import Path


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--qemu-harts", required=True)
    parser.add_argument("--have-models", action="store_true")
    parser.add_argument("--k3-harts", default="")
    parser.add_argument("--k3-nvme", action="store_true")
    args = parser.parse_args()

    qemu_harts = [int(item) for item in args.qemu_harts.split(",") if item]
    k3_harts = [int(item) for item in args.k3_harts.split(",") if item]
    manifest: dict[str, dict] = {"qemu": {}, "k3": {}}
    for harts in qemu_harts:
        manifest["qemu"][f"qemu-smp-{harts}"] = {
            "platform": "qemu",
            "smp": harts,
            "memory_mb": 2048,
            "kernel": f"qemu_kernel_smp_{harts}",
            "initramfs": "qemu_initramfs_normal.cpio.gz",
            "disk": "qemu_disk_base.img",
        }
        manifest["qemu"][f"qemu-trace-smp-{harts}"] = {
            "platform": "qemu",
            "smp": harts,
            "memory_mb": 2048,
            "kernel": f"qemu_kernel_smp_{harts}",
            "initramfs": "qemu_initramfs_trace.cpio.gz",
            "disk": "qemu_disk_base.img",
        }
    if 2 in qemu_harts:
        manifest["qemu"]["qemu-trace-lowmem-smp-2"] = {
            "platform": "qemu",
            "smp": 2,
            "memory_mb": 256,
            "kernel": "qemu_kernel_smp_2",
            "initramfs": "qemu_initramfs_trace.cpio.gz",
            "disk": "qemu_disk_base.img",
        }
        manifest["qemu"]["qemu-trace-pressure-smp-2"] = {
            "platform": "qemu",
            "smp": 2,
            "memory_mb": 256,
            "kernel": "qemu_kernel_smp_2",
            "initramfs": "qemu_initramfs_trace.cpio.gz",
            "disk": "qemu_disk_pressure.img",
        }
    manifest["qemu"]["qemu-crash-smp-2"] = {
        "platform": "qemu",
        "smp": 2,
        "memory_mb": 2048,
        "kernel": "qemu_kernel_smp_2",
        "initramfs": "qemu_initramfs_crash.cpio.gz",
        "disk": "qemu_disk_base.img",
    }
    if args.have_models and 2 in qemu_harts:
        manifest["qemu"]["qemu-models-smp-2"] = {
            "platform": "qemu",
            "smp": 2,
            "memory_mb": 2048,
            "kernel": "qemu_kernel_smp_2",
            "initramfs": "qemu_initramfs_normal.cpio.gz",
            "disk": "qemu_disk_models.img",
        }
    for harts in k3_harts:
        manifest["k3"][f"k3-diag-smp-{harts}"] = {
            "platform": "k3",
            "mode": "diag",
            "smp": harts,
            "kernel": f"k3_kernel_diag_smp_{harts}",
            "initramfs": "k3_initramfs_diag.cpio.gz",
            "image": f"k3_fit_diag_smp_{harts}.itb",
        }
        manifest["k3"][f"k3-shell-smp-{harts}"] = {
            "platform": "k3",
            "mode": "shell",
            "smp": harts,
            "kernel": f"k3_kernel_shell_smp_{harts}",
            "initramfs": "k3_initramfs_shell.cpio.gz",
            "image": f"k3_fit_shell_smp_{harts}.itb",
        }
        manifest["k3"][f"k3-shell-write-smp-{harts}"] = {
            "platform": "k3",
            "mode": "shell-write",
            "smp": harts,
            "kernel": f"k3_kernel_shell_write_smp_{harts}",
            "initramfs": "k3_initramfs_shell_write.cpio.gz",
            "image": f"k3_fit_shell_write_smp_{harts}.itb",
        }
        if args.k3_nvme:
            manifest["k3"][f"k3-shell-nvme-smp-{harts}"] = {
                "platform": "k3",
                "mode": "shell-nvme",
                "smp": harts,
                "kernel": f"k3_kernel_shell_smp_{harts}",
                "initramfs": "k3_initramfs_shell.cpio.gz",
                "image": f"k3_fit_shell_smp_{harts}.itb",
                "nvme": "k3_nvme.img",
            }
    args.output.write_text(json.dumps(manifest, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
