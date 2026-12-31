from __future__ import annotations

from pathlib import Path

import pytest

from tests.k3.harness import BoardLock, K3Handle, K3Phase, run_phases
from tests.support.build import BuiltTarget

ROOT = Path(__file__).resolve().parents[2]

FAKE_BOOT = """#!/usr/bin/env python3
import argparse
import os
import sys
from pathlib import Path

parser = argparse.ArgumentParser()
parser.add_argument("--image")
parser.add_argument("--marker")
parser.add_argument("--boot-timeout")
parser.add_argument("--timeout")
parser.add_argument("--post-wait")
parser.add_argument("--board")
parser.add_argument("--log")
parser.add_argument("--pre-command", action="append", default=[])
parser.add_argument("--post-command", action="append", default=[])
args = parser.parse_args()
counter = Path(os.environ["FAKE_K3_COUNT"])
counter.write_text(str(int(counter.read_text() or "0") + 1))
mode = os.environ.get("FAKE_K3_MODE", "success")
log = Path(args.log)
log.parent.mkdir(parents=True, exist_ok=True)
if mode == "success":
    log.write_text("line\\n" + args.marker + "\\n")
    sys.exit(0)
if mode == "assert-fail":
    log.write_text(args.marker + "\\nother\\n")
    sys.exit(0)
if mode == "cleanup-fail" and args.marker == "CLEAN":
    log.write_text("wrong output\\n")
    sys.exit(0)
log.write_text("boot timeout\\n")
sys.exit(1)
"""


def _handle(tmp_path: Path, monkeypatch, mode: str = "success") -> K3Handle:
    artifact = tmp_path / "image.itb"
    artifact.write_bytes(b"fit")
    script = tmp_path / "fake-boot.py"
    script.write_text(FAKE_BOOT, encoding="utf-8")
    script.chmod(0o755)
    counter = tmp_path / "count.txt"
    counter.write_text("0", encoding="utf-8")
    monkeypatch.setenv("FAKE_K3_COUNT", str(counter))
    monkeypatch.setenv("FAKE_K3_MODE", mode)
    target = BuiltTarget("k3-test", tmp_path, {"image": artifact.name})
    sleeps: list[float] = []
    handle = K3Handle(
        target=target,
        board="TestBoard",
        attempts=3,
        log_dir=tmp_path / "logs",
        nodeid="tests/k3/fake.py::test_fake",
        boot_script=script,
        retry_delay=0.0,
        sleep=lambda seconds: sleeps.append(seconds),
    )
    handle._sleeps = sleeps  # type: ignore[attr-defined]
    return handle


def test_success_and_cleanup_run(tmp_path: Path, monkeypatch):
    handle = _handle(tmp_path, monkeypatch)
    run_phases(
        handle,
        [K3Phase("boot", "OK", required=(r"OK",))],
        cleanup_phases=[K3Phase("cleanup", "CLEAN", required=(r"CLEAN",))],
    )
    assert (tmp_path / "count.txt").read_text() == "2"


def test_boot_failure_retries_up_to_limit(tmp_path: Path, monkeypatch):
    handle = _handle(tmp_path, monkeypatch, mode="boot-fail")
    with pytest.raises(AssertionError, match="boot failed after 3 attempt"):
        handle.run_phase(K3Phase("boot", "OK"))
    assert (tmp_path / "count.txt").read_text() == "3"
    assert len(handle._sleeps) == 2  # type: ignore[attr-defined]


def test_marker_with_assertion_failure_does_not_retry(tmp_path: Path, monkeypatch):
    handle = _handle(tmp_path, monkeypatch, mode="assert-fail")
    with pytest.raises(AssertionError, match="missing REQUIRED"):
        handle.run_phase(K3Phase("boot", "OK", required=(r"REQUIRED",)))
    assert (tmp_path / "count.txt").read_text() == "1"


def test_cleanup_runs_after_failure_and_reports_both(tmp_path: Path, monkeypatch):
    handle = _handle(tmp_path, monkeypatch, mode="cleanup-fail")
    with pytest.raises(AssertionError) as error:
        run_phases(
            handle,
            [],
            cleanup_phases=[K3Phase("cleanup", "CLEAN", required=(r"CLEAN",))],
        )
    assert "cleanup failed" in str(error.value)


def test_board_lock_is_exclusive_and_releases(tmp_path: Path):
    first = BoardLock("board-1", tmp_path)
    second = BoardLock("board-1", tmp_path)
    first.acquire()
    try:
        assert not second.try_acquire()
    finally:
        first.release()
    assert second.try_acquire()
    second.release()
