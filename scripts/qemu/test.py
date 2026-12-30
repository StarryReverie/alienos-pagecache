#!/usr/bin/env python3
"""Run the Alien isolation QEMU regression scenarios.

Scenarios:
    baseline   two harts, boot to shell
    page-cache two harts, VFS cache fills, hits, and file mutation
    fat-identity two harts, independent FAT opens and file identity
    smp-1      one hart
    smp-2      two harts
    smp-4      four harts
    smp-8      eight harts
    disk-load  two harts, load the vfs2 domain from the FAT disk with dvfs
    blk-crash  two harts, block domain built with fault injection
    block-swap two harts, replace the live block domain with sshadow_blk
    all        smp-1, smp-2, smp-4, smp-8, disk-load, blk-crash, block-swap

Each scenario waits for the user init to exec /bin/sh, checks every secondary
hart reported `hart N start...`, confirms the shell with a retried round trip,
sends a marker command, and requires the marker on its own line. Images are
built with LOG=WARN by default so that the per-syscall INFO traffic does not
bury console output.

Examples:
    ./scripts/qemu/test.py --build --list
    ./scripts/qemu/test.py --build all
    ./scripts/qemu/test.py --no-build smp-8
    ./scripts/qemu/test.py --build disk-load
"""

from __future__ import annotations

import argparse
import os
import re
import subprocess
import sys
import time
from dataclasses import dataclass
from datetime import datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
ALIEN = ROOT / "src"
BUILD = ROOT / "scripts" / "qemu" / "build.sh"
RUN = ROOT / "scripts" / "qemu" / "run.sh"
sys.path.insert(0, str(ROOT / "scripts" / "qemu"))

from qemu_pty import QemuSession, SessionTimeout  # noqa: E402


@dataclass(frozen=True)
class Scenario:
    name: str
    smp: int
    disk_load: bool = False
    crash: bool = False
    page_cache_trace: bool = False
    trace_check: str | None = None
    marker: str = "M1_OK"
    # Ordered (command, expected regex) pairs sent to the shell.
    commands: tuple[tuple[str, str], ...] = ()
    # Domain panics are expected when the block domain is built with fault
    # injection; only a kernel panic still fails the scenario.
    allow_domain_panic: bool = False
    # Scenarios that load the optional llama2.c assets from the models dir.
    requires_models: bool = False
    # Optional (name, contents) checked on the host FAT image after QEMU exits.
    disk_file: tuple[str, str] | None = None

    @property
    def title(self) -> str:
        if self.crash:
            kind = "blk-crash"
        elif self.disk_load:
            kind = "disk-load"
        elif self.disk_file is not None:
            kind = "fat-write"
        else:
            kind = "shell"
        return f"{self.name} (smp={self.smp}, {kind})"


SCENARIOS = {
    "page-cache": Scenario(
        "page-cache",
        2,
        page_cache_trace=True,
        trace_check="main",
        commands=(
            ("/tests/page-cache", r"(?m)^PAGE_CACHE_OK\s*$"),
        ),
    ),
    "page-cache-concurrent": Scenario(
        "page-cache-concurrent",
        2,
        page_cache_trace=True,
        trace_check="concurrent",
        commands=(
            (
                "/tests/page-cache concurrent",
                r"(?m)^PAGE_CACHE_CONCURRENT_OK\s*$",
            ),
        ),
    ),
    "page-cache-pressure": Scenario(
        "page-cache-pressure",
        2,
        page_cache_trace=True,
        commands=(
            (
                "/tests/page-cache pressure",
                r"(?m)^PAGE_CACHE_PRESSURE_OK\s*$",
            ),
        ),
    ),
    "page-cache-fail-io": Scenario(
        "page-cache-fail-io",
        2,
        page_cache_trace=True,
        trace_check="fail-io",
        commands=(
            (
                "/tests/page-cache fail-io",
                r"(?m)^PAGE_CACHE_FAIL_IO_OK\s*$",
            ),
        ),
    ),
    "page-cache-fail-alloc": Scenario(
        "page-cache-fail-alloc",
        2,
        page_cache_trace=True,
        trace_check="fail-alloc",
        commands=(
            (
                "/tests/page-cache fail-alloc",
                r"(?m)^PAGE_CACHE_FAIL_ALLOC_OK\s*$",
            ),
        ),
    ),
    "page-cache-failure": Scenario(
        "page-cache-failure",
        2,
        page_cache_trace=True,
        trace_check="failure",
        commands=(
            (
                "/tests/page-cache failure",
                r"(?m)^PAGE_CACHE_FAILURE_OK\s*$",
            ),
        ),
    ),
    "page-cache-mutate": Scenario(
        "page-cache-mutate",
        2,
        page_cache_trace=True,
        trace_check="mutate",
        commands=(
            (
                "/tests/page-cache mutate",
                r"(?m)^PAGE_CACHE_MUTATE_RACE_OK\s*$",
            ),
        ),
    ),
    "page-cache-namespace": Scenario(
        "page-cache-namespace",
        2,
        page_cache_trace=True,
        commands=(
            (
                "/tests/page-cache namespace",
                r"(?m)^PAGE_CACHE_NAMESPACE_OK\s*$",
            ),
        ),
    ),
    "page-cache-identity": Scenario(
        "page-cache-identity",
        2,
        page_cache_trace=True,
        trace_check="identity",
        commands=(
            (
                "/tests/page-cache identity",
                r"(?m)^PAGE_CACHE_IDENTITY_OK\s*$",
            ),
        ),
    ),
    "fat-identity": Scenario(
        "fat-identity",
        2,
        commands=(
            ("/tests/fat-identity", r"(?m)^FAT_IDENTITY_OK\s*$"),
        ),
    ),
    "hello": Scenario(
        "hello",
        2,
        commands=(
            ("hello", r"(?m)^C_HELLO_DONE rc=0\s*$"),
        ),
    ),
    "llama2": Scenario(
        "llama2",
        2,
        requires_models=True,
        commands=(
            (
                "/tests/llama2 /tests/stories260K.bin -z /tests/tok512.bin "
                "-n 4 -i hi; echo LLAMA2_STATUS:$?",
                r"(?m)^LLAMA2_STATUS:0\s*$",
            ),
        ),
    ),
    "baseline": Scenario("baseline", 2),
    "smp-1": Scenario("smp-1", 1, marker="M1_SMP1_OK"),
    "smp-2": Scenario("smp-2", 2, marker="M1_SMP2_OK"),
    "smp-4": Scenario("smp-4", 4, marker="M1_SMP4_OK"),
    "smp-8": Scenario("smp-8", 8, marker="M1_SMP8_OK"),
    "disk-load": Scenario("disk-load", 2, disk_load=True, marker="M1_DISK_OK"),
    # Create a file through the FAT mount, close it (which flushes the block
    # cache), then read it back. The host checks the FAT image after QEMU exits.
    "fat-write": Scenario(
        "fat-write",
        2,
        marker="M7_FAT_OK",
        commands=(
            (
                "echo QEMU_FAT_OK > /tests/wtest.txt; "
                "read line < /tests/wtest.txt; echo GOT:$line",
                r"(?m)^GOT:QEMU_FAT_OK\s*$",
            ),
        ),
        disk_file=("wtest.txt", "QEMU_FAT_OK"),
    ),
    # The virtio block domain is built with `crash`: the first block read
    # panics, the TCB counts the panic, and shadow_blk catches DOMAINCRASH
    # and rereads. Reading hello.txt after boot proves the retry worked.
    "blk-crash": Scenario(
        "blk-crash",
        2,
        crash=True,
        marker="M6_CRASH_OK",
        commands=(
            (
                "mapfile -t lines < /tests/hello.txt; echo M6_FILE:${lines[0]}",
                r"(?m)^M6_FILE:alien isolation block read ok\s*$",
            ),
        ),
        allow_domain_panic=True,
    ),
    # dtest rejects an unsupported replacement, then replaces the live
    # shadow_blk domain with sshadow_blk and reads hello.txt through it.
    "block-swap": Scenario(
        "block-swap",
        2,
        marker="M6_SWAP_OK",
        commands=(
            ("dtest", r"SWAP_REJECT_OK[\s\S]*?SWAP_OK"),
        ),
    ),
}
ALIASES = {
    "all": [
        "smp-1",
        "smp-2",
        "smp-4",
        "smp-8",
        "disk-load",
        "fat-write",
        "fat-identity",
        "hello",
        "page-cache",
        "page-cache-concurrent",
        "page-cache-pressure",
        "page-cache-fail-io",
        "page-cache-fail-alloc",
        "page-cache-failure",
        "page-cache-mutate",
        "page-cache-namespace",
        "page-cache-identity",
        "blk-crash",
        "block-swap",
    ],
    "page-cache-suite": [
        "page-cache",
        "page-cache-concurrent",
        "page-cache-pressure",
        "page-cache-fail-io",
        "page-cache-fail-alloc",
        "page-cache-failure",
        "page-cache-mutate",
        "page-cache-namespace",
        "page-cache-identity",
    ],
    "compat": [
        "hello",
        "llama2",
    ],
}


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description=__doc__,
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument(
        "scenarios",
        nargs="*",
        default=["baseline"],
        help="scenario names (default: baseline)",
    )
    parser.add_argument("--list", action="store_true", help="list scenarios")
    parser.add_argument(
        "--build",
        action=argparse.BooleanOptionalAction,
        default=False,
        help="rebuild images before running (default: %(default)s)",
    )
    parser.add_argument("--log-level", default="WARN", help="domain log level")
    parser.add_argument("--timeout", type=float, default=180.0, help="boot timeout")
    parser.add_argument(
        "--command-timeout", type=float, default=30.0, help="console command timeout"
    )
    parser.add_argument(
        "--log-dir",
        type=Path,
        default=ROOT / ".logs" / "tests",
    )
    return parser.parse_args()


def resolve(names: list[str]) -> list[Scenario]:
    resolved: list[Scenario] = []
    for name in names:
        if name in ALIASES:
            resolved.extend(SCENARIOS[item] for item in ALIASES[name])
        elif name in SCENARIOS:
            resolved.append(SCENARIOS[name])
        else:
            raise SystemExit(f"unknown scenario: {name}")
    return resolved


def image_dir(smp: int, crash: bool = False, page_cache_trace: bool = False) -> Path:
    prefix = "cache-" if page_cache_trace else "crash-" if crash else ""
    name = f"{prefix}smp-{smp}"
    return ALIEN / "build" / name


def image_ok(smp: int, log_level: str, crash: bool, page_cache_trace: bool) -> bool:
    out = image_dir(smp, crash, page_cache_trace)
    if not all(
        (out / name).is_file()
        for name in ("kernel", "initramfs.cpio.gz", "sdcard.img")
    ):
        return False
    info = out / "build-info"
    if not info.is_file():
        return False
    values = dict(
        line.split("=", 1)
        for line in info.read_text().splitlines()
        if "=" in line
    )
    return (
        values.get("SMP") == str(smp)
        and values.get("LOG") == log_level
        and values.get("CRASH", "0") == ("1" if crash else "0")
        and values.get("PAGE_CACHE_TRACE", "0") == str(int(page_cache_trace))
    )


def wait_for_shell(session: QemuSession, timeout: float) -> None:
    """Confirm the shell reads input and writes output.

    The user init prints `Init process is running` through the VFS path.
    Under eight harts that line can be lost even though the shell is ready.
    A retried round trip through the console is a stronger readiness check.
    """
    marker = "__M1_READY__"
    deadline = time.monotonic() + timeout
    while True:
        session.send(f"echo {marker}")
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise SessionTimeout("shell did not answer the readiness probe")
        try:
            session.wait_for(rf"(?m)^{marker}\s*$", min(2.0, remaining))
            return
        except SessionTimeout:
            time.sleep(0.5)


def verify_disk_file(out: Path, spec: tuple[str, str]) -> None:
    """Check a file that the guest wrote to the FAT image on the host."""
    name, expected = spec
    image = out / "sdcard.img"
    result = subprocess.run(
        ["mtype", "-i", str(image), f"::/{name}"],
        capture_output=True,
        text=True,
        check=False,
    )
    if result.returncode != 0:
        raise RuntimeError(f"mtype failed for {name}: {result.stderr.strip()}")
    actual = result.stdout.strip()
    if actual != expected:
        raise RuntimeError(f"{name}: expected {expected!r}, got {actual!r}")


def build_image(smp: int, log_level: str, crash: bool, page_cache_trace: bool) -> None:
    command = [
        str(BUILD),
        "--smp",
        str(smp),
        "--log",
        log_level,
        "--out",
        str(image_dir(smp, crash, page_cache_trace)),
    ]
    if crash:
        command.append("--crash")
    print(f"build: smp={smp} log={log_level} crash={int(crash)}")
    result = subprocess.run(
        command, cwd=ROOT,
        env={**os.environ, "QEMU_PAGE_CACHE_TRACE": str(int(page_cache_trace))},
    )
    if result.returncode != 0:
        raise SystemExit(f"build failed for smp={smp}")


def run_scenario(
    scenario: Scenario, args: argparse.Namespace, log_path: Path
) -> None:
    if scenario.requires_models:
        model_dir = ROOT / "src" / "user" / "capps" / "models"
        missing = [
            name
            for name in ("stories260K.bin", "tok512.bin")
            if not (model_dir / name).is_file()
        ]
        if missing:
            raise RuntimeError(
                f"{scenario.name} requires optional model files in {model_dir}: "
                + ", ".join(missing)
            )
    out = image_dir(scenario.smp, scenario.crash, scenario.page_cache_trace)
    env = os.environ.copy()
    env.update(
        {
            "QEMU_TIMEOUT": "0",
            "QEMU_HOST_FORWARD": "0",
            "QEMU_SMP": str(scenario.smp),
            "OUT_DIR": str(out),
        }
    )
    header = (
        f"scenario: {scenario.name}\n"
        f"smp: {scenario.smp}\n"
        f"disk-load: {scenario.disk_load}\n"
        f"crash: {scenario.crash}\n"
        f"log-level: {args.log_level}\n"
    )
    with QemuSession(
        [str(RUN), "--smp", str(scenario.smp), "--out", str(out), "--timeout", "0"],
        cwd=ROOT,
        env=env,
    ) as session:
        try:
            session.wait_for(r'exec args: \["sh', args.timeout)
            boot = session.wait_for(r"Boot hart (\d+)", args.timeout)
            boot_hart = int(boot.group(1))
            expected = set(range(scenario.smp))
            expected.discard(boot_hart)
            session.wait_for_harts(expected, args.timeout)
            wait_for_shell(session, args.command_timeout)
            if scenario.disk_load:
                session.send("dvfs")
                session.wait_for(
                    r"Test register and update vfs domain success",
                    args.command_timeout,
                )
            if scenario.crash:
                # The block domain panicked while the task domain read
                # /tests/init; shadow_blk caught DOMAINCRASH and reread.
                # Require the panic itself so a silently disabled injection
                # cannot pass the scenario.
                session.wait_for(r"blk crash trick", args.command_timeout)
                session.wait_for(r"catch unwind error", args.command_timeout)
                session.wait_for(
                    r"domain crash, try restart domain", args.command_timeout
                )
                session.wait_for(r"try reread block", args.command_timeout)
            for command, expected in scenario.commands:
                session.send(command)
                session.wait_for(expected, args.command_timeout)
            session.send(f"echo {scenario.marker}")
            session.wait_for(
                rf"(?m)^{re.escape(scenario.marker)}\s*$", args.command_timeout
            )
            text = session.text()
            if scenario.trace_check is not None:
                TRACE_VERIFIERS[scenario.trace_check](text)
            fatal = ["Kernel panic"]
            if not scenario.allow_domain_panic:
                fatal.append("panicked at")
            for failure in fatal:
                if failure in text:
                    raise RuntimeError(f"found {failure!r} in serial output")
            session.save_log(log_path, header + "result: PASS\n\n")
        except Exception:
            session.save_log(log_path, header + "result: FAIL\n\n")
            raise
    if scenario.disk_file is not None:
        verify_disk_file(out, scenario.disk_file)


PAGE_CACHE_FILLS = r"VFS_PAGE_CACHE_FILL (\d+)"
PAGE_CACHE_HITS = r"VFS_PAGE_CACHE_HIT (\d+)"
PAGE_CACHE_REJECTS = r"VFS_PAGE_CACHE_REJECT (\d+)"


def page_cache_section(console: str, begin: str, end: str) -> str:
    if begin not in console:
        raise RuntimeError(f"missing page cache marker {begin!r}")
    rest = console.split(begin, 1)[1]
    if end not in rest:
        raise RuntimeError(f"missing page cache marker {end!r}")
    return rest.split(end, 1)[0]


def verify_page_cache(console: str) -> None:
    cold = console.split("PAGE_CACHE_COLD", 1)[1].split("PAGE_CACHE_WARM", 1)[0]
    warm = console.split("PAGE_CACHE_WARM", 1)[1].split("PAGE_CACHE_MUTATE", 1)[0]
    modified = page_cache_section(
        console, "PAGE_CACHE_MUTATE", "PAGE_CACHE_LARGE_READ"
    )
    large = page_cache_section(console, "PAGE_CACHE_LARGE_READ", "PAGE_CACHE_OK")
    if re.findall(PAGE_CACHE_FILLS, cold) != ["0", "1"]:
        raise RuntimeError(
            f"unexpected cold fills: {re.findall(PAGE_CACHE_FILLS, cold)!r}"
        )
    if re.findall(PAGE_CACHE_FILLS, warm) or re.findall(PAGE_CACHE_HITS, warm) != [
        "0",
        "1",
    ]:
        raise RuntimeError("warm read did not reuse both VFS pages")
    if re.findall(PAGE_CACHE_FILLS, modified) != ["1", "1"]:
        raise RuntimeError("write and truncate did not each refill just the affected page")
    large_fills = re.findall(PAGE_CACHE_FILLS, large)
    expected_large = [str(index) for index in range(256 + 8)]
    if large_fills[: len(expected_large)] != expected_large:
        raise RuntimeError(f"unexpected large read fills: {large_fills!r}")
    if any(
        index != str(256 + 8) for index in large_fills[len(expected_large) :]
    ):
        raise RuntimeError(f"unexpected trailing large read fills: {large_fills!r}")
    if re.findall(PAGE_CACHE_HITS, large):
        raise RuntimeError(f"unexpected large read hits: {re.findall(PAGE_CACHE_HITS, large)!r}")


def verify_page_cache_concurrent(console: str) -> None:
    section = page_cache_section(
        console, "PAGE_CACHE_CONCURRENT_BEGIN", "PAGE_CACHE_CONCURRENT_OK"
    )
    if re.findall(PAGE_CACHE_FILLS, section) != ["0"]:
        raise RuntimeError(
            f"concurrent cold page fills: {re.findall(PAGE_CACHE_FILLS, section)!r}"
        )
    if re.findall(PAGE_CACHE_HITS, section) != ["0"]:
        raise RuntimeError(
            f"concurrent cold page hits: {re.findall(PAGE_CACHE_HITS, section)!r}"
        )


def verify_page_cache_failure(console: str) -> None:
    section = page_cache_section(
        console, "PAGE_CACHE_FAILURE_BEGIN", "PAGE_CACHE_FAILURE_OK"
    )
    if re.findall(PAGE_CACHE_FILLS, section) != ["0"]:
        raise RuntimeError(
            f"failure retry fills: {re.findall(PAGE_CACHE_FILLS, section)!r}"
        )
    if re.findall(PAGE_CACHE_HITS, section):
        raise RuntimeError(
            f"unexpected failure retry hits: {re.findall(PAGE_CACHE_HITS, section)!r}"
        )


def verify_page_cache_fail_io(console: str) -> None:
    section = page_cache_section(
        console, "PAGE_CACHE_FAIL_IO_BEGIN", "PAGE_CACHE_FAIL_IO_OK"
    )
    if not re.findall(PAGE_CACHE_FILLS, section):
        raise RuntimeError("fail-io scenario did not reach the cache fill path")


def verify_page_cache_fail_alloc(console: str) -> None:
    section = page_cache_section(
        console, "PAGE_CACHE_FAIL_ALLOC_BEGIN", "PAGE_CACHE_FAIL_ALLOC_OK"
    )
    if not re.findall(PAGE_CACHE_FILLS, section):
        raise RuntimeError("fail-alloc scenario did not reach the cache fill path")


def verify_page_cache_mutate(console: str) -> None:
    section = page_cache_section(
        console, "PAGE_CACHE_MUTATE_RACE_BEGIN", "PAGE_CACHE_MUTATE_RACE_OK"
    )
    rejects = re.findall(PAGE_CACHE_REJECTS, section)
    if rejects != ["1"]:
        raise RuntimeError(f"mutation race rejects: {rejects!r}")
    if re.findall(PAGE_CACHE_FILLS, section) != ["1"]:
        raise RuntimeError(
            f"mutation race fills: {re.findall(PAGE_CACHE_FILLS, section)!r}"
        )


def verify_page_cache_identity(console: str) -> None:
    section = page_cache_section(
        console, "PAGE_CACHE_IDENTITY_BEGIN", "PAGE_CACHE_IDENTITY_OK"
    )
    events = re.findall(r"VFS_PAGE_CACHE_(?:FILL|HIT|REJECT)", section)
    if events:
        raise RuntimeError(
            f"uncertain-identity read used cache events: {events!r}"
        )


TRACE_VERIFIERS = {
    "main": verify_page_cache,
    "concurrent": verify_page_cache_concurrent,
    "fail-io": verify_page_cache_fail_io,
    "fail-alloc": verify_page_cache_fail_alloc,
    "failure": verify_page_cache_failure,
    "mutate": verify_page_cache_mutate,
    "identity": verify_page_cache_identity,
}


def main() -> int:
    args = parse_args()
    scenarios = resolve(args.scenarios)
    if args.list:
        for name, scenario in SCENARIOS.items():
            print(f"{name:10s} {scenario.title}")
        print(f"{'all':10s} {', '.join(ALIASES['all'])}")
        return 0
    if args.scenarios == ["all"]:
        scenarios = resolve(ALIASES["all"])

    if args.log_level == "ERROR":
        print(
            "log level ERROR hides the shell-ready marker; use WARN or lower",
            file=sys.stderr,
        )
        return 2

    args.log_dir.mkdir(parents=True, exist_ok=True)
    stamp = datetime.now().strftime("%Y%m%d-%H%M%S")
    built: set[tuple[int, bool, bool]] = set()
    failures: list[str] = []

    for scenario in scenarios:
        print(f"\n[{scenario.name}] {scenario.title}")
        try:
            key = (scenario.smp, scenario.crash, scenario.page_cache_trace)
            if args.build and key not in built:
                build_image(scenario.smp, args.log_level, scenario.crash, scenario.page_cache_trace)
                built.add(key)
            elif not image_ok(scenario.smp, args.log_level, scenario.crash, scenario.page_cache_trace):
                if not args.build:
                    raise RuntimeError(
                        f"image {image_dir(scenario.smp, scenario.crash, scenario.page_cache_trace)} is "
                        f"missing or was built with different SMP/log/crash "
                        f"settings; rerun with --build"
                    )
            log_path = args.log_dir / f"{stamp}-alien-isolation-{scenario.name}.log"
            run_scenario(scenario, args, log_path)
            print(f"PASS {scenario.name}")
            print(f"log: {log_path}")
        except Exception as error:  # noqa: BLE001
            failures.append(scenario.name)
            print(f"FAIL {scenario.name}: {error}", file=sys.stderr)

    if failures:
        print(f"\nfailed: {', '.join(failures)}", file=sys.stderr)
        return 1
    print(f"\nPASS alien-isolation qemu: {len(scenarios)} scenarios")
    return 0


if __name__ == "__main__":
    sys.exit(main())
