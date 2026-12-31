from __future__ import annotations

import json
import os
import subprocess
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
ADAPTER = ROOT / "build-system" / "cargo_adapter.py"

FAKE_CARGO = """#!/usr/bin/env python3
import json
import os
import sys
import time
from pathlib import Path

if os.environ.get("FAKE_CARGO_SLEEP"):
    time.sleep(float(os.environ["FAKE_CARGO_SLEEP"]))
counter = Path(os.environ["FAKE_CARGO_COUNT"])
counter.write_text(str(int(counter.read_text() or "0") + 1))
if os.environ.get("FAKE_CARGO_FAIL") == "1":
    print("fake cargo failure", file=sys.stderr)
    sys.exit(3)
artifacts = os.environ["FAKE_CARGO_ARTIFACTS"].split(os.pathsep)
content = os.environ.get("FAKE_CARGO_CONTENT", "v1").encode()
for artifact in artifacts:
    if not artifact:
        continue
    path = Path(artifact)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(content)
    path.chmod(0o755)
    print(json.dumps({"reason": "compiler-artifact", "executable": str(path), "fresh": False}))
"""


def _setup(tmp_path: Path, artifacts: list[str]) -> dict[str, str]:
    counter = tmp_path / "cargo-count.txt"
    counter.write_text("0", encoding="utf-8")
    cargo = tmp_path / "fake-cargo"
    cargo.write_text(FAKE_CARGO, encoding="utf-8")
    cargo.chmod(0o755)
    env = os.environ.copy()
    env.update(
        {
            "FAKE_CARGO_COUNT": str(counter),
            "FAKE_CARGO_ARTIFACTS": os.pathsep.join(artifacts),
            "FAKE_CARGO_CONTENT": "v1",
        }
    )
    return env


def _run(
    tmp_path: Path,
    env: dict[str, str],
    exports: dict[str, Path],
    target_dir: Path | None = None,
    sleep: str | None = None,
) -> subprocess.CompletedProcess:
    command = [
        "python3",
        str(ADAPTER),
        "--cargo",
        str(tmp_path / "fake-cargo"),
        "--workdir",
        str(tmp_path),
        "--target-dir",
        str(target_dir or tmp_path / "cargo-target"),
        "--trace-log",
        str(tmp_path / "trace.jsonl"),
    ]
    for name, destination in exports.items():
        command.extend(["--export", f"{name}={destination}"])
    command.extend(
        [
            "--env",
            f"FAKE_CARGO_COUNT={env['FAKE_CARGO_COUNT']}",
            "--env",
            f"FAKE_CARGO_ARTIFACTS={env['FAKE_CARGO_ARTIFACTS']}",
            "--env",
            f"FAKE_CARGO_CONTENT={env['FAKE_CARGO_CONTENT']}",
            "--env",
            f"FAKE_CARGO_FAIL={env.get('FAKE_CARGO_FAIL', '0')}",
            "--cargo-arg=build",
            "--cargo-arg=--locked",
        ]
    )
    if sleep is not None:
        command.extend(["--env", f"FAKE_CARGO_SLEEP={sleep}"])
    return subprocess.run(command, capture_output=True, text=True)


def test_export_is_executable_and_unchanged_export_preserves_mtime(tmp_path: Path):
    artifact = tmp_path / "artifacts" / "app"
    destination = tmp_path / "out" / "app"
    env = _setup(tmp_path, [str(artifact)])
    first = _run(tmp_path, env, {"app": destination})
    assert first.returncode == 0, first.stderr
    assert destination.read_bytes() == b"v1"
    assert destination.stat().st_mode & 0o111
    old_mtime = 1_000_000
    os.utime(destination, (old_mtime, old_mtime))

    second = _run(tmp_path, env, {"app": destination})
    assert second.returncode == 0, second.stderr
    assert destination.stat().st_mtime == old_mtime
    records = [json.loads(line) for line in (tmp_path / "trace.jsonl").read_text().splitlines()]
    assert [record["status"] for record in records] == ["success", "success"]
    assert records[0]["exports"][0]["changed"] is True
    assert records[1]["exports"][0]["changed"] is False
    assert (tmp_path / "cargo-count.txt").read_text() == "2"

    env["FAKE_CARGO_CONTENT"] = "v2"
    third = _run(tmp_path, env, {"app": destination})
    assert third.returncode == 0, third.stderr
    assert destination.read_bytes() == b"v2"
    assert destination.stat().st_mtime != old_mtime


def test_multiple_exports(tmp_path: Path):
    apps = [tmp_path / "artifacts" / "first", tmp_path / "artifacts" / "second"]
    env = _setup(tmp_path, [str(path) for path in apps])
    destinations = {
        "first": tmp_path / "out" / "first",
        "second": tmp_path / "out" / "second",
    }
    result = _run(tmp_path, env, destinations)
    assert result.returncode == 0, result.stderr
    for destination in destinations.values():
        assert destination.read_bytes() == b"v1"


def test_cargo_failure_leaves_existing_output(tmp_path: Path):
    artifact = tmp_path / "artifacts" / "app"
    destination = tmp_path / "out" / "app"
    destination.parent.mkdir(parents=True)
    destination.write_bytes(b"old")
    env = _setup(tmp_path, [str(artifact)])
    env["FAKE_CARGO_FAIL"] = "1"
    result = _run(tmp_path, env, {"app": destination})
    assert result.returncode == 3
    assert destination.read_bytes() == b"old"
    record = json.loads((tmp_path / "trace.jsonl").read_text().splitlines()[-1])
    assert record["status"] == "cargo-failed"


def test_external_input_change_resets_target_dir(tmp_path: Path):
    artifact = tmp_path / "artifacts" / "app"
    destination = tmp_path / "out" / "app"
    external = tmp_path / "linker.ld"
    external.write_text("v1", encoding="utf-8")
    env = _setup(tmp_path, [str(artifact)])
    command = [
        "python3",
        str(ADAPTER),
        "--cargo",
        str(tmp_path / "fake-cargo"),
        "--workdir",
        str(tmp_path),
        "--target-dir",
        str(tmp_path / "cargo-target"),
        "--trace-log",
        str(tmp_path / "trace.jsonl"),
        "--export",
        f"app={destination}",
        "--env",
        f"FAKE_CARGO_COUNT={env['FAKE_CARGO_COUNT']}",
        "--env",
        f"FAKE_CARGO_ARTIFACTS={env['FAKE_CARGO_ARTIFACTS']}",
        "--env",
        f"FAKE_CARGO_CONTENT={env['FAKE_CARGO_CONTENT']}",
        "--env",
        f"FAKE_CARGO_FAIL={env.get('FAKE_CARGO_FAIL', '0')}",
        "--input-file",
        str(external),
        "--cargo-arg=build",
        "--cargo-arg=--locked",
    ]
    first = subprocess.run(command, capture_output=True, text=True)
    assert first.returncode == 0, first.stderr
    marker = tmp_path / "cargo-target" / "marker"
    marker.write_text("old", encoding="utf-8")
    second = subprocess.run(command, capture_output=True, text=True)
    assert second.returncode == 0, second.stderr
    assert marker.exists()
    external.write_text("v2", encoding="utf-8")
    third = subprocess.run(command, capture_output=True, text=True)
    assert third.returncode == 0, third.stderr
    assert not marker.exists()
    assert (tmp_path / "cargo-target.lock").is_file()
    records = [json.loads(line) for line in (tmp_path / "trace.jsonl").read_text().splitlines()]
    assert records[0]["external_input_reset"] is False
    assert records[1]["external_input_reset"] is False
    assert records[2]["external_input_reset"] is True


def test_distinct_target_dirs_run_in_parallel(tmp_path: Path):
    env = _setup(tmp_path, [str(tmp_path / "artifacts" / "app")])
    command = [
        "python3",
        str(ADAPTER),
        "--cargo",
        str(tmp_path / "fake-cargo"),
        "--workdir",
        str(tmp_path),
        "--trace-log",
        str(tmp_path / "trace.jsonl"),
        "--export",
        f"app={tmp_path / 'out' / 'app'}",
        "--env",
        f"FAKE_CARGO_COUNT={env['FAKE_CARGO_COUNT']}",
        "--env",
        f"FAKE_CARGO_ARTIFACTS={env['FAKE_CARGO_ARTIFACTS']}",
        "--env",
        f"FAKE_CARGO_CONTENT={env['FAKE_CARGO_CONTENT']}",
        "--env",
        "FAKE_CARGO_SLEEP=0.7",
        "--cargo-arg=build",
        "--cargo-arg=--locked",
    ]
    started = time.monotonic()
    processes = []
    for index in range(2):
        target = tmp_path / f"target-{index}"
        processes.append(
            subprocess.Popen(
                command + ["--target-dir", str(target)],
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
            )
        )
    elapsed = None
    for process in processes:
        process.wait()
        elapsed = time.monotonic() - started
        assert process.returncode == 0, process.stderr.read()
    assert elapsed < 1.25
    for index in range(2):
        assert (tmp_path / f"target-{index}.lock").is_file()


def test_shared_target_dir_serializes(tmp_path: Path):
    env = _setup(tmp_path, [str(tmp_path / "artifacts" / "app")])
    command = [
        "python3",
        str(ADAPTER),
        "--cargo",
        str(tmp_path / "fake-cargo"),
        "--workdir",
        str(tmp_path),
        "--target-dir",
        str(tmp_path / "shared-target"),
        "--trace-log",
        str(tmp_path / "trace.jsonl"),
        "--export",
        f"app={tmp_path / 'out' / 'app'}",
        "--env",
        f"FAKE_CARGO_COUNT={env['FAKE_CARGO_COUNT']}",
        "--env",
        f"FAKE_CARGO_ARTIFACTS={env['FAKE_CARGO_ARTIFACTS']}",
        "--env",
        f"FAKE_CARGO_CONTENT={env['FAKE_CARGO_CONTENT']}",
        "--env",
        "FAKE_CARGO_SLEEP=0.3",
        "--cargo-arg=build",
        "--cargo-arg=--locked",
    ]
    started = time.monotonic()
    processes = [subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True) for _ in range(2)]
    for process in processes:
        process.wait()
        assert process.returncode == 0, process.stderr.read()
    assert time.monotonic() - started >= 0.55


def test_missing_artifact_is_rejected_without_replacing_output(tmp_path: Path):
    artifact = tmp_path / "artifacts" / "other"
    destination = tmp_path / "out" / "app"
    destination.parent.mkdir(parents=True)
    destination.write_bytes(b"old")
    env = _setup(tmp_path, [str(artifact)])
    result = _run(tmp_path, env, {"app": destination})
    assert result.returncode == 1
    assert "requested executable 'app'" in result.stderr
    assert destination.read_bytes() == b"old"


def test_export_preparation_failure_cleans_temporary_files(tmp_path: Path):
    artifact = tmp_path / "artifacts" / "app"
    destination = tmp_path / "out" / "app"
    destination.parent.mkdir(parents=True)
    destination.write_bytes(b"old")
    env = _setup(
        tmp_path,
        [str(artifact), str(tmp_path / "artifacts" / "app2")],
    )
    # A later export destination whose parent is a file fails during preparation.
    blocker = tmp_path / "blocked-parent"
    blocker.write_text("not a directory", encoding="utf-8")
    bad_destination = blocker / "nested" / "second"
    result = subprocess.run(
        [
            "python3",
            str(ADAPTER),
            "--cargo",
            str(tmp_path / "fake-cargo"),
            "--workdir",
            str(tmp_path),
            "--target-dir",
            str(tmp_path / "cargo-target"),
            "--trace-log",
            str(tmp_path / "trace.jsonl"),
            "--export",
            f"app={destination}",
            "--export",
            f"app2={bad_destination}",
            "--env",
            f"FAKE_CARGO_COUNT={env['FAKE_CARGO_COUNT']}",
            "--env",
            f"FAKE_CARGO_ARTIFACTS={env['FAKE_CARGO_ARTIFACTS']}",
            "--env",
            f"FAKE_CARGO_CONTENT={env['FAKE_CARGO_CONTENT']}",
            "--env",
            f"FAKE_CARGO_FAIL={env.get('FAKE_CARGO_FAIL', '0')}",
            "--cargo-arg=build",
            "--cargo-arg=--locked",
        ],
        capture_output=True,
        text=True,
    )
    assert result.returncode == 1
    assert destination.read_bytes() == b"old"
    assert not list((tmp_path / "out").glob(".*.tmp.*"))
