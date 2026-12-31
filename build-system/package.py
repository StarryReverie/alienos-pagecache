#!/usr/bin/env python3
"""Atomic, deterministic packaging helpers for Meson image targets."""

from __future__ import annotations

import argparse
import gzip
import os
import shutil
import stat
import subprocess
import sys
import tempfile
from pathlib import Path


def parse_spec(spec: str, allow_mode: bool = False) -> tuple[str, str, int | None]:
    parts = spec.split("::")
    if len(parts) == 2:
        return parts[0], parts[1], None
    if allow_mode and len(parts) == 3:
        return parts[0], parts[1], int(parts[2], 8)
    raise ValueError(f"invalid spec {spec!r}")


def parse_text_spec(spec: str, allow_mode: bool = False) -> tuple[str, str, int | None]:
    parts = spec.split("::")
    if len(parts) == 2:
        return parts[0], parts[1], None
    if allow_mode and len(parts) == 3:
        return parts[0], parts[1], int(parts[2], 8)
    raise ValueError(f"invalid text spec {spec!r}")


def run(command: list[str], *, cwd: Path | None = None) -> None:
    result = subprocess.run(command, cwd=cwd, capture_output=True, text=True)
    if result.returncode != 0:
        sys.stderr.write(result.stdout)
        sys.stderr.write(result.stderr)
        raise RuntimeError(f"command failed ({result.returncode}): {' '.join(command)}")


def atomic_output(path: Path, write) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = path.with_name(f".{path.name}.tmp.{os.getpid()}")
    try:
        write(temporary)
        os.replace(temporary, path)
    finally:
        temporary.unlink(missing_ok=True)


def newc_entry(name: str, inode: int, mode: int, data: bytes) -> bytes:
    encoded = name.encode("utf-8") + b"\x00"
    header = (
        "070701"
        f"{inode:08x}"
        f"{mode:08x}"
        "00000000"
        "00000000"
        f"{2 if stat.S_ISDIR(mode) else 1:08x}"
        "00000000"
        f"{len(data):08x}"
        "00000000"
        "00000000"
        "00000000"
        "00000000"
        f"{len(encoded):08x}"
        "00000000"
    ).encode("ascii")
    assert len(header) == 110
    entry = header + encoded
    entry += b"\x00" * ((4 - len(entry) % 4) % 4)
    entry += data
    entry += b"\x00" * ((4 - len(data) % 4) % 4)
    return entry


def package_initramfs(args: argparse.Namespace) -> int:
    entries: list[tuple[str, int, bytes, int]] = []
    dirs: set[str] = {".", "bin"} if args.ensure_bin else {"."}
    for spec in args.file:
        source_s, destination, mode_override = parse_spec(spec, allow_mode=True)
        source = Path(source_s)
        if not source.is_file():
            raise RuntimeError(f"initramfs input is missing: {source}")
        destination = destination.lstrip("/")
        parent = Path(destination).parent.as_posix()
        if parent not in ("", "."):
            parts = parent.split("/")
            for index in range(1, len(parts) + 1):
                dirs.add("/".join(parts[:index]))
        data = source.read_bytes()
        mode = mode_override if mode_override is not None else stat.S_IMODE(source.stat().st_mode)
        entries.append((destination, stat.S_IFREG | mode, data, 0))
    for spec in args.text:
        destination, value, mode_override = parse_text_spec(spec, allow_mode=True)
        destination = destination.lstrip("/")
        parent = Path(destination).parent.as_posix()
        if parent not in ("", "."):
            parts = parent.split("/")
            for index in range(1, len(parts) + 1):
                dirs.add("/".join(parts[:index]))
        mode = mode_override if mode_override is not None else 0o644
        entries.append((destination, stat.S_IFREG | mode, value.encode("utf-8"), 0))
    for spec in args.symlink:
        destination, target, _ = parse_spec(spec)
        destination = destination.lstrip("/")
        parent = Path(destination).parent.as_posix()
        if parent not in ("", "."):
            parts = parent.split("/")
            for index in range(1, len(parts) + 1):
                dirs.add("/".join(parts[:index]))
        entries.append((destination, stat.S_IFLNK | 0o777, target.encode("utf-8"), 0))
    for entry in args.dir:
        destination = entry.lstrip("/")
        parts = destination.split("/")
        for index in range(1, len(parts) + 1):
            dirs.add("/".join(parts[:index]))

    archive_entries: list[tuple[str, int, bytes]] = []
    inode = 1
    for directory in sorted(dirs):
        archive_entries.append((directory, stat.S_IFDIR | 0o755, b""))
    for destination, mode, data, _ in sorted(entries, key=lambda item: item[0]):
        archive_entries.append((destination, mode, data))

    def write(output: Path) -> None:
        raw = bytearray()
        inode = 1
        for name, mode, data in archive_entries:
            raw.extend(newc_entry(name, inode, mode, data))
            inode += 1
        raw.extend(newc_entry("TRAILER!!!", 0, 0, b""))
        with output.open("wb") as stream:
            with gzip.GzipFile(
                filename="",
                mode="wb",
                fileobj=stream,
                mtime=0,
                compresslevel=9,
            ) as compressed:
                compressed.write(raw)

    atomic_output(args.output, write)
    return 0


def package_fat(args: argparse.Namespace) -> int:
    def write(output: Path) -> None:
        with output.open("wb") as stream:
            stream.truncate(args.size_mb * 1024 * 1024)
        run(
            [
                "mkfs.fat",
                "-F",
                "32",
                "--invariant",
                "-i",
                "12345678",
                "-n",
                "ALIENOS",
                str(output),
            ]
        )
        created_dirs: set[str] = set()
        with tempfile.TemporaryDirectory(dir=output.parent) as staging:
            staging_path = Path(staging)

            def ensure_dirs(fat_path: str) -> None:
                parts = [part for part in fat_path.strip("/").split("/") if part]
                for index in range(1, len(parts)):
                    directory = "/".join(parts[:index])
                    if directory not in created_dirs:
                        run(["mmd", "-i", str(output), f"::/{directory}"])
                        created_dirs.add(directory)

            for directory in sorted(args.dir):
                trimmed = directory.strip("/")
                if trimmed:
                    ensure_dirs(trimmed + "/placeholder")

            file_entries: list[tuple[Path, str]] = []
            for index, spec in enumerate(args.file):
                source_s, destination, _ = parse_spec(spec)
                source = Path(source_s)
                if not source.is_file():
                    raise RuntimeError(f"FAT input is missing: {source}")
                staged = staging_path / f"file-{index}"
                staged.write_bytes(source.read_bytes())
                os.utime(staged, (315532800, 315532800))
                file_entries.append((staged, destination.lstrip("/")))
            for index, spec in enumerate(args.text):
                destination, value, _ = parse_text_spec(spec)
                staged = staging_path / f"text-{index}"
                staged.write_bytes(value.encode("utf-8"))
                os.utime(staged, (315532800, 315532800))
                file_entries.append((staged, destination.lstrip("/")))
            for staged, destination in sorted(file_entries, key=lambda item: item[1]):
                ensure_dirs(destination)
                run(["mcopy", "-m", "-i", str(output), str(staged), f"::/{destination}"])

    atomic_output(args.output, write)
    return 0


def package_fit(args: argparse.Namespace) -> int:
    base = int(args.base, 0)
    high = base >> 32
    low = base & 0xFFFFFFFF
    with tempfile.TemporaryDirectory(dir=args.output.parent) as temp_name:
        temp = Path(temp_name)
        raw = temp / "kernel-k3.bin"
        run(["llvm-objcopy", "--strip-all", "-O", "binary", str(args.kernel), str(raw)])
        compressed = temp / "kernel-k3.bin.gz"
        compressed.write_bytes(gzip.compress(raw.read_bytes(), compresslevel=9, mtime=0))
        its = temp / "k3.its"
        its.write_text(
            "/dts-v1/;\n\n"
            "/ {\n"
            f"    description = \"Alien isolation {args.mode} image for SpacemiT K3\";\n"
            "    #address-cells = <2>;\n\n"
            "    images {\n"
            "        kernel {\n"
            "            description = \"Alien isolation kernel for SpacemiT K3\";\n"
            "            data = /incbin/(\"kernel-k3.bin.gz\");\n"
            "            type = \"kernel\";\n"
            "            arch = \"riscv\";\n"
            "            os = \"linux\";\n"
            "            compression = \"gzip\";\n"
            f"            load = <0x{high:x} 0x{low:x}>;\n"
            f"            entry = <0x{high:x} 0x{low:x}>;\n"
            "        };\n"
            "    };\n\n"
            "    configurations {\n"
            "        default = \"conf\";\n"
            "        conf {\n"
            "            description = \"Boot Alien isolation on SpacemiT K3\";\n"
            "            kernel = \"kernel\";\n"
            "        };\n"
            "    };\n"
            "};\n",
            encoding="utf-8",
        )
        fit = temp / "fit.itb"
        run(["mkimage", "-f", str(its), str(fit)], cwd=temp)
        readelf = subprocess.run(
            ["readelf", "-h", str(args.kernel)],
            capture_output=True,
            text=True,
            check=True,
        )
        entry = None
        for line in readelf.stdout.splitlines():
            if "Entry point address:" in line:
                entry = int(line.split("Entry point address:", 1)[1].strip(), 16)
                break
        if entry != base:
            raise RuntimeError(
                f"unexpected K3 entry point {entry!r}, expected 0x{base:x}"
            )

        def write(output: Path) -> None:
            output.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(fit, output)

        atomic_output(args.output, write)
    return 0


def compile_c(args: argparse.Namespace) -> int:
    def write(output: Path) -> None:
        command = [args.compiler, *args.flag, str(args.source), "-o", str(output), *args.lib]
        run(command)
        os.chmod(output, stat.S_IMODE(os.stat(output).st_mode) | 0o111)

    atomic_output(args.output, write)
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)

    initramfs = sub.add_parser("initramfs")
    initramfs.add_argument("--output", required=True, type=Path)
    initramfs.add_argument("--file", action="append", default=[])
    initramfs.add_argument("--text", action="append", default=[])
    initramfs.add_argument("--symlink", action="append", default=[])
    initramfs.add_argument("--dir", action="append", default=[])
    initramfs.add_argument("--ensure-bin", action="store_true")

    fat = sub.add_parser("fat")
    fat.add_argument("--output", required=True, type=Path)
    fat.add_argument("--size-mb", type=int, default=72)
    fat.add_argument("--file", action="append", default=[])
    fat.add_argument("--text", action="append", default=[])
    fat.add_argument("--dir", action="append", default=[])

    fit = sub.add_parser("fit")
    fit.add_argument("--kernel", required=True, type=Path)
    fit.add_argument("--output", required=True, type=Path)
    fit.add_argument("--base", required=True)
    fit.add_argument("--mode", choices=["diag", "shell"], required=True)

    cc = sub.add_parser("cc")
    cc.add_argument("--compiler", required=True)
    cc.add_argument("--source", required=True, type=Path)
    cc.add_argument("--output", required=True, type=Path)
    cc.add_argument("--flag", action="append", default=[])
    cc.add_argument("--lib", action="append", default=[])

    args = parser.parse_args()
    try:
        if args.command == "initramfs":
            return package_initramfs(args)
        if args.command == "fat":
            return package_fat(args)
        if args.command == "fit":
            return package_fit(args)
        if args.command == "cc":
            return compile_c(args)
        raise AssertionError(args.command)
    except Exception as error:  # noqa: BLE001
        print(f"package error: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
