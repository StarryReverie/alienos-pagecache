#!/usr/bin/env python3
"""Run Cargo through a locked, verifiable, timestamp-preserving export adapter."""

from __future__ import annotations

import argparse
import fcntl
import json
import os
import stat
import subprocess
import sys
import time
from pathlib import Path


def parse_pairs(items: list[str], option: str) -> dict[str, str]:
    result: dict[str, str] = {}
    for item in items:
        if "=" not in item:
            raise ValueError(f"{option} expects NAME=VALUE, got {item!r}")
        key, value = item.split("=", 1)
        if not key:
            raise ValueError(f"{option} has an empty name: {item!r}")
        result[key] = value
    return result


def append_trace(path: Path | None, record: dict) -> None:
    if path is None:
        return
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("a", encoding="utf-8") as stream:
        fcntl.flock(stream.fileno(), fcntl.LOCK_EX)
        try:
            stream.write(json.dumps(record, sort_keys=True) + "\n")
            stream.flush()
        finally:
            fcntl.flock(stream.fileno(), fcntl.LOCK_UN)


def run_cargo(
    cargo: str,
    workdir: Path,
    env: dict[str, str],
    cargo_args: list[str],
) -> tuple[int, list[dict], str, str]:
    command = [cargo, *cargo_args, "--message-format=json-render-diagnostics"]
    process = subprocess.run(
        command,
        cwd=workdir,
        env=env,
        capture_output=True,
        text=True,
    )
    messages = []
    for line in process.stdout.splitlines():
        line = line.strip()
        if not line:
            continue
        try:
            message = json.loads(line)
        except json.JSONDecodeError:
            messages.append({"reason": "non-json", "text": line})
            continue
        if isinstance(message, dict):
            messages.append(message)
    return process.returncode, messages, process.stdout, process.stderr


def collect_executables(messages: list[dict]) -> tuple[dict[str, str], int, int]:
    executables: dict[str, str] = {}
    fresh = 0
    rebuilt = 0
    for message in messages:
        if message.get("reason") != "compiler-artifact":
            continue
        executable = message.get("executable")
        if not executable:
            continue
        if message.get("fresh"):
            fresh += 1
        else:
            rebuilt += 1
        executables[Path(executable).name] = executable
    return executables, fresh, rebuilt


def export_artifacts(executables: dict[str, str], exports: dict[str, str]) -> list[dict]:
    resolved: list[tuple[str, Path, Path]] = []
    for name, destination in exports.items():
        if name not in executables:
            raise RuntimeError(
                f"requested executable {name!r} was not reported by Cargo; "
                f"available: {', '.join(sorted(executables)) or '<none>'}"
            )
        source = Path(executables[name])
        if not source.is_file() or source.stat().st_size == 0:
            raise RuntimeError(f"artifact for {name!r} is missing or empty: {source}")
        resolved.append((name, source, Path(destination)))

    results: list[dict] = []
    prepared: list[tuple[str, Path, Path]] = []
    for name, source, destination in resolved:
        destination.parent.mkdir(parents=True, exist_ok=True)
        source_bytes = source.read_bytes()
        unchanged = destination.is_file() and destination.read_bytes() == source_bytes
        if unchanged:
            results.append(
                {
                    "name": name,
                    "destination": str(destination),
                    "changed": False,
                    "mtime_preserved": True,
                }
            )
            continue
        temporary = destination.with_name(f".{destination.name}.tmp.{os.getpid()}")
        temporary.write_bytes(source_bytes)
        os.chmod(temporary, stat.S_IMODE(source.stat().st_mode))
        prepared.append((name, temporary, destination))

    for index, (name, temporary, destination) in enumerate(prepared):
        try:
            os.replace(temporary, destination)
        except OSError:
            for _, leftover, _ in prepared[index:]:
                leftover.unlink(missing_ok=True)
            raise
        results.append(
            {
                "name": name,
                "destination": str(destination),
                "changed": True,
                "mtime_preserved": False,
            }
        )
    return results


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cargo", default=os.environ.get("CARGO", "cargo"))
    parser.add_argument("--workdir", required=True, type=Path)
    parser.add_argument("--target-dir", required=True, type=Path)
    parser.add_argument("--trace-log", type=Path)
    parser.add_argument("--lock-file", type=Path)
    parser.add_argument("--export", action="append", default=[], metavar="NAME=DEST")
    parser.add_argument("--env", action="append", default=[], metavar="KEY=VALUE")
    parser.add_argument("--cargo-arg", action="append", default=[])
    args = parser.parse_args()

    try:
        exports = parse_pairs(args.export, "--export")
        env_overrides = parse_pairs(args.env, "--env")
    except ValueError as error:
        print(f"error: {error}", file=sys.stderr)
        return 2

    workdir = args.workdir.resolve()
    target_dir = args.target_dir.resolve()
    target_dir.mkdir(parents=True, exist_ok=True)
    env = os.environ.copy()
    env.update(env_overrides)
    env["CARGO_TARGET_DIR"] = str(target_dir)
    if "CARGO_BUILD_JOBS" not in env:
        env["CARGO_BUILD_JOBS"] = "1"

    cargo_args = list(args.cargo_arg)
    if "--target-dir" not in cargo_args:
        cargo_args.extend(["--target-dir", str(target_dir)])

    started = time.monotonic()
    lock_stream = None
    record: dict = {
        "command": [args.cargo, *cargo_args],
        "workdir": str(workdir),
        "target_dir": str(target_dir),
    }
    try:
        if args.lock_file is not None:
            args.lock_file.parent.mkdir(parents=True, exist_ok=True)
            lock_stream = args.lock_file.open("w")
            fcntl.flock(lock_stream.fileno(), fcntl.LOCK_EX)
        returncode, messages, stdout, stderr = run_cargo(
            args.cargo, workdir, env, cargo_args
        )
        record["returncode"] = returncode
        record["elapsed_ms"] = int((time.monotonic() - started) * 1000)
        if returncode != 0:
            record["status"] = "cargo-failed"
            append_trace(args.trace_log, record)
            sys.stderr.write(stderr)
            if stdout:
                sys.stderr.write(stdout)
            return returncode or 1
        executables, fresh, rebuilt = collect_executables(messages)
        record["fresh_artifacts"] = fresh
        record["rebuilt_artifacts"] = rebuilt
        try:
            exported = export_artifacts(executables, exports)
        except Exception as error:  # noqa: BLE001
            record["status"] = "export-failed"
            record["error"] = str(error)
            append_trace(args.trace_log, record)
            print(f"cargo adapter export failed: {error}", file=sys.stderr)
            return 1
        record["status"] = "success"
        record["exports"] = exported
        append_trace(args.trace_log, record)
        changed = sum(1 for item in exported if item["changed"])
        print(
            f"cargo adapter: fresh={fresh} rebuilt={rebuilt} "
            f"exports={len(exported)} changed={changed}"
        )
        if stderr:
            sys.stderr.write(stderr)
        return 0
    finally:
        if lock_stream is not None:
            try:
                fcntl.flock(lock_stream.fileno(), fcntl.LOCK_UN)
            finally:
                lock_stream.close()


if __name__ == "__main__":
    raise SystemExit(main())
