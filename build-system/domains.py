#!/usr/bin/env python3
"""Resolve domain manifests from src/domains/domain-list.toml."""

from __future__ import annotations

import argparse
import sys
import tomllib
from pathlib import Path


DOMAIN_TREES = ("common", "fs", "drivers")


def load_domains(root: Path, domain_list: Path) -> list[tuple[str, str, str]]:
    config = tomllib.loads(domain_list.read_text(encoding="utf-8"))
    domains = config.get("domains", {})
    members = list(domains.get("members", []))
    init_members = set(domains.get("init_members", []))
    disk_members = set(domains.get("disk_members", []))
    domains_root = root / "src" / "domains"
    entries: list[tuple[str, str, str]] = []
    for name in members:
        manifests = []
        for tree in DOMAIN_TREES:
            manifest = domains_root / tree / name / f"g{name}" / "Cargo.toml"
            if manifest.is_file():
                manifests.append(manifest)
        if len(manifests) != 1:
            raise ValueError(
                f"domain {name!r}: expected one manifest in {', '.join(DOMAIN_TREES)}, "
                f"found {len(manifests)}"
            )
        if name in init_members and name in disk_members:
            raise ValueError(f"domain {name!r} is both init and disk member")
        if name in init_members:
            group = "init"
        elif name in disk_members:
            group = "disk"
        else:
            raise ValueError(f"domain {name!r} is not in init_members or disk_members")
        manifest = manifests[0].relative_to(domains_root).as_posix()
        entries.append((group, name, manifest))
    return entries


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", required=True, type=Path)
    parser.add_argument("input", type=Path)
    parser.add_argument("output", nargs="?")
    args = parser.parse_args()
    try:
        entries = load_domains(args.root.resolve(), args.input.resolve())
    except (OSError, ValueError, tomllib.TOMLDecodeError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    lines = "".join(f"{group} {name} {manifest}\n" for group, name, manifest in entries)
    if args.output:
        Path(args.output).write_text(lines, encoding="utf-8")
    else:
        sys.stdout.write(lines)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
