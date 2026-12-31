#!/usr/bin/env python3
"""Generate the deterministic periodic pattern used by large-file guest tests."""

from __future__ import annotations

import argparse
from pathlib import Path


PERIOD = 251
PAGE_SIZE = 4096


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--pages", required=True, type=int)
    args = parser.parse_args()

    block = bytes((index * 29) % PERIOD for index in range(PERIOD))
    total = args.pages * PAGE_SIZE
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with args.output.open("wb") as stream:
        chunk = block * 4096
        remaining = total
        while remaining > 0:
            count = min(remaining, len(chunk))
            stream.write(chunk[:count])
            remaining -= count
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
