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
    args = parser.parse_args()

    qemu_harts = [int(item) for item in args.qemu_harts.split(",") if item]
    manifest: dict[str, dict] = {"qemu": {}, "k3": {}}
    for harts in qemu_harts:
        manifest["qemu"][f"qemu-smp-{harts}"] = {
            "platform": "qemu",
            "smp": harts,
            "kernel": f"qemu_kernel_smp_{harts}",
            "initramfs": "qemu_initramfs_normal.cpio.gz",
            "disk": "qemu_disk_base.img",
        }
    manifest["qemu"]["qemu-trace-smp-2"] = {
        "platform": "qemu",
        "smp": 2,
        "kernel": "qemu_kernel_smp_2",
        "initramfs": "qemu_initramfs_trace.cpio.gz",
        "disk": "qemu_disk_base.img",
    }
    manifest["qemu"]["qemu-crash-smp-2"] = {
        "platform": "qemu",
        "smp": 2,
        "kernel": "qemu_kernel_smp_2",
        "initramfs": "qemu_initramfs_crash.cpio.gz",
        "disk": "qemu_disk_base.img",
    }
    if args.have_models and 2 in qemu_harts:
        manifest["qemu"]["qemu-models-smp-2"] = {
            "platform": "qemu",
            "smp": 2,
            "kernel": "qemu_kernel_smp_2",
            "initramfs": "qemu_initramfs_normal.cpio.gz",
            "disk": "qemu_disk_models.img",
        }
    args.output.write_text(json.dumps(manifest, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
