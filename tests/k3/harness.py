from __future__ import annotations

import fcntl
import os
import re
import subprocess
import sys
import tempfile
import time
from dataclasses import dataclass
from pathlib import Path

from tests.support.build import BuiltTarget

ROOT = Path(__file__).resolve().parents[2]
OSTOOL_BOOT = ROOT / "tests" / "support" / "ostool.py"
ANSI = re.compile(rb"\x1b\[[0-9;?]*[A-Za-z]")
SHELL = "Alien:/#"


class BoardLock:
    def __init__(self, board_identity: str, directory: Path | None = None):
        directory = directory or Path(
            os.environ.get("BOARD_LOCK_DIR", tempfile.gettempdir())
        )
        safe = re.sub(r"[^A-Za-z0-9_.-]+", "-", board_identity)
        self.board_identity = board_identity
        self.path = directory / f"alienos-k3-board-{safe}.lock"
        self._stream = None

    def _open(self):
        self.path.parent.mkdir(parents=True, exist_ok=True)
        return self.path.open("w")

    def acquire(self) -> None:
        if self._stream is not None:
            return
        stream = self._open()
        try:
            fcntl.flock(stream.fileno(), fcntl.LOCK_EX)
        except Exception:
            stream.close()
            raise
        self._stream = stream

    def try_acquire(self) -> bool:
        if self._stream is not None:
            return True
        stream = self._open()
        try:
            fcntl.flock(stream.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            stream.close()
            return False
        self._stream = stream
        return True

    def release(self) -> None:
        if self._stream is None:
            return
        try:
            fcntl.flock(self._stream.fileno(), fcntl.LOCK_UN)
        finally:
            self._stream.close()
            self._stream = None


@dataclass(frozen=True)
class K3Phase:
    name: str
    marker: str
    pre_commands: tuple[str, ...] = ()
    post_commands: tuple[str, ...] = ()
    required: tuple[str, ...] = ()
    forbidden: tuple[str, ...] = ()
    agree: tuple[str, ...] = ()
    counts: tuple[tuple[str, int], ...] = ()
    post_wait: float = 6.0
    boot_timeout: int = 150
    timeout: int = 700


def clean_text(raw: bytes) -> str:
    return ANSI.sub(b"", raw).replace(b"\r", b"").decode("utf-8", "replace")


class K3Handle:
    def __init__(
        self,
        *,
        target: BuiltTarget,
        board: str,
        attempts: int,
        log_dir: Path,
        nodeid: str,
        boot_script: Path = OSTOOL_BOOT,
        retry_delay: float = 10.0,
        sleep=time.sleep,
    ):
        self.target = target
        self.board = board
        self.attempts = attempts
        self.log_dir = log_dir
        self.nodeid = nodeid
        self.boot_script = boot_script
        self.retry_delay = retry_delay
        self.sleep = sleep
        self.stamp = time.strftime("%Y%m%d-%H%M%S")
        self.safe_node = re.sub(r"[^A-Za-z0-9_.-]+", "-", nodeid)
        self.log_dir.mkdir(parents=True, exist_ok=True)

    def command(self, phase: K3Phase, log_path: Path) -> list[str]:
        command = [
            sys.executable,
            str(self.boot_script),
            "--image",
            str(self.target.artifact("image")),
            "--marker",
            phase.marker,
            "--boot-timeout",
            str(phase.boot_timeout),
            "--timeout",
            str(phase.timeout),
            "--post-wait",
            str(phase.post_wait),
            "--board",
            self.board,
            "--log",
            str(log_path),
        ]
        for item in phase.pre_commands:
            command.extend(["--pre-command", item])
        for item in phase.post_commands:
            command.extend(["--post-command", item])
        return command

    def check_problems(self, phase: K3Phase, text: str) -> tuple[str, ...]:
        problems = tuple(
            f"missing {pattern}"
            for pattern in phase.required
            if not re.search(pattern, text, re.M)
        )
        problems += tuple(
            f"forbidden {pattern}"
            for pattern in phase.forbidden
            if re.search(pattern, text, re.M)
        )
        for pattern in phase.agree:
            values = re.findall(pattern, text, re.M)
            if len(values) < 2 or len(set(values)) != 1:
                problems += (f"disagreement {pattern}: {values}",)
        for pattern, minimum in phase.counts:
            found = len(re.findall(pattern, text, re.M))
            if found < minimum:
                problems += (f"count({pattern})={found} < {minimum}",)
        return problems

    def run_phase(self, phase: K3Phase) -> str:
        for attempt in range(1, self.attempts + 1):
            log_path = (
                self.log_dir
                / f"{self.stamp}-{self.safe_node}-{phase.name}-a{attempt}.log"
            )
            command = self.command(phase, log_path)
            result = subprocess.run(command, cwd=ROOT, capture_output=True, text=True)
            runner_log = log_path.with_suffix(".runner.log")
            runner_log.parent.mkdir(parents=True, exist_ok=True)
            runner_log.write_text(result.stdout + result.stderr, encoding="utf-8")
            try:
                text = clean_text(log_path.read_bytes()) + "\n" + result.stdout + "\n" + result.stderr
            except FileNotFoundError:
                text = result.stdout + "\n" + result.stderr
            problems = self.check_problems(phase, text)
            marker_seen = result.returncode == 0
            if marker_seen and not problems:
                return text
            if marker_seen and problems:
                raise AssertionError(
                    f"{self.nodeid}/{phase.name}: {', '.join(problems)}; log: {log_path}"
                )
            if attempt < self.attempts:
                self.sleep(self.retry_delay)
                continue
            raise AssertionError(
                f"{self.nodeid}/{phase.name}: boot failed after {self.attempts} "
                f"attempt(s); log: {log_path}"
            )
        raise AssertionError(f"{self.nodeid}/{phase.name}: no attempts configured")


def run_phases(
    handle: K3Handle,
    phases: tuple[K3Phase, ...] | list[K3Phase],
    cleanup_phases: tuple[K3Phase, ...] | list[K3Phase] = (),
) -> None:
    failure: Exception | None = None
    try:
        for phase in phases:
            handle.run_phase(phase)
    except Exception as error:  # noqa: BLE001
        failure = error
    finally:
        cleanup_failures: list[Exception] = []
        for phase in cleanup_phases:
            try:
                handle.run_phase(phase)
            except Exception as error:  # noqa: BLE001
                cleanup_failures.append(error)
        if failure is not None:
            if cleanup_failures:
                raise AssertionError(
                    f"{failure}\ncleanup failed: "
                    + "; ".join(str(error) for error in cleanup_failures)
                ) from failure
            raise failure
        if cleanup_failures:
            raise AssertionError(
                "cleanup failed: "
                + "; ".join(str(error) for error in cleanup_failures)
            )
