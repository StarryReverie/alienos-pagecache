from __future__ import annotations

import hashlib
import re
import shutil
import subprocess
import time
from pathlib import Path

from tests.support.build import BuiltTarget
from tests.support.pty import QemuSession, SessionError, SessionTimeout


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def copy_disk(source: Path, destination: Path) -> None:
    result = subprocess.run(
        ["cp", "--reflink=auto", str(source), str(destination)],
        capture_output=True,
        text=True,
    )
    if result.returncode != 0:
        shutil.copyfile(source, destination)


class QemuHandle:
    def __init__(
        self,
        *,
        target: BuiltTarget,
        session: QemuSession,
        private_disk: Path,
        base_disk: Path,
        base_hash: str,
        log_path: Path,
    ):
        self.target = target
        self.session = session
        self.private_disk = private_disk
        self.base_disk = base_disk
        self.base_hash = base_hash
        self.log_path = log_path
        self.smp = int(target.info["smp"])
        self.closed = False

    @property
    def name(self) -> str:
        return self.target.name

    def text(self) -> str:
        return self.session.text()

    def save_log(self, result: str = "unknown") -> None:
        header = (
            f"target: {self.target.name}\n"
            f"smp: {self.smp}\n"
            f"result: {result}\n\n"
        )
        self.session.save_log(self.log_path, header)

    def fail(self, message: str) -> None:
        self.save_log("FAIL")
        raise AssertionError(
            f"{message}\nlog: {self.log_path}\nlast serial output:\n{self.session.tail(20)}"
        )

    def wait_for(self, pattern: str, timeout: float = 30.0) -> re.Match[str]:
        try:
            return self.session.wait_for(pattern, timeout)
        except SessionError as error:
            self.fail(str(error))

    def send(self, command: str) -> None:
        self.session.send(command)

    def wait_boot_hart(self, timeout: float = 180.0) -> int:
        match = self.wait_for(r"Boot hart (\d+)", timeout)
        return int(match.group(1))

    def wait_boot(self, timeout: float = 180.0) -> int:
        self.wait_for(r'exec args: \["sh', timeout)
        return self.wait_boot_hart(timeout)

    def wait_harts(self, timeout: float = 30.0) -> None:
        boot_hart = self.wait_boot_hart(timeout)
        expected = set(range(self.smp))
        expected.discard(boot_hart)
        try:
            self.session.wait_for_harts(expected, timeout)
        except SessionError as error:
            self.fail(str(error))

    def wait_shell(self, timeout: float = 30.0) -> None:
        marker = "__M1_READY__"
        deadline = time.monotonic() + timeout
        while True:
            self.send(f"echo {marker}")
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                self.fail("shell did not answer the readiness probe")
            try:
                self.session.wait_for(rf"(?m)^{marker}\s*$", min(2.0, remaining))
                return
            except SessionTimeout:
                if time.monotonic() >= deadline:
                    self.fail("shell did not answer the readiness probe")

    def command(self, command: str, pattern: str, timeout: float = 30.0) -> re.Match[str]:
        self.send(command)
        return self.wait_for(pattern, timeout)

    def assert_clean(self, allow_domain_panic: bool = False) -> None:
        text = self.text()
        if "Kernel panic" in text:
            self.fail("kernel panic observed in serial output")
        if not allow_domain_panic and "panicked at" in text:
            self.fail("domain panic observed in serial output")

    def stop(self) -> None:
        if self.closed:
            return
        self.closed = True
        self.session.close()
        self.save_log("STOPPED")

    def verify_base_disk(self) -> None:
        actual = sha256_file(self.base_disk)
        if actual != self.base_hash:
            self.fail(
                f"immutable base disk changed: expected {self.base_hash}, got {actual}"
            )


def prepare_shell(handle: QemuHandle, timeout: float = 180.0) -> None:
    handle.wait_harts(timeout)
    handle.wait_shell(timeout)
