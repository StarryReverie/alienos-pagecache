from __future__ import annotations

import os
import subprocess
import time
from pathlib import Path

import pytest

from tests.support.build import BuildImages, load_manifest

ROOT = Path(__file__).resolve().parents[1]


def pytest_addoption(parser):
    parser.addoption(
        "--build-dir",
        action="store",
        default="build",
        help="Meson build directory (default: %(default)s)",
    )
    parser.addoption(
        "--no-build",
        action="store_true",
        default=False,
        help="reuse existing build outputs and do not invoke Meson",
    )
    parser.addoption(
        "--log-dir",
        action="store",
        default=str(ROOT / ".logs" / "tests"),
        help="directory for integration and board logs",
    )
    parser.addoption(
        "--board",
        action="store",
        default=os.environ.get("BOARD_TYPE", "BananaPi"),
        help="ostool board type for K3 tests (default: %(default)s)",
    )
    parser.addoption(
        "--board-lock-id",
        action="store",
        default=os.environ.get("BOARD_LOCK_ID"),
        help="physical K3 board identity for exclusive lock (or BOARD_LOCK_ID)",
    )
    parser.addoption(
        "--board-reserved",
        action="store_true",
        default=os.environ.get("BOARD_RESERVED") == "1",
        help="confirm exclusive board-service session or single-runner board reservation",
    )
    parser.addoption(
        "--k3-attempts",
        action="store",
        type=int,
        default=3,
        help="attempts for transient K3 boot failures (default: %(default)s)",
    )
    parser.addoption(
        "--allow-sd-write",
        action="store_true",
        default=False,
        help="allow the K3 SD write test to modify the physical SD card",
    )


def pytest_configure(config):
    config.addinivalue_line(
        "markers", "image(target): named Meson image target required by this test"
    )
    config.addinivalue_line(
        "markers", "default_suite: legacy default integration coverage group"
    )
    config.addinivalue_line(
        "markers", "page_cache_suite: page-cache test directory coverage group"
    )
    config.addinivalue_line(
        "markers", "memory_suite: physical memory pressure and frame accounting coverage group"
    )
    config.addinivalue_line("markers", "compat: C runtime and model compatibility group")
    config.addinivalue_line(
        "markers", "requires_models: test needs optional model assets and skips when absent"
    )
    config.addinivalue_line(
        "markers", "requires_sd_write: K3 test requires explicit --allow-sd-write"
    )


@pytest.hookimpl(hookwrapper=True)
def pytest_runtest_makereport(item, call):
    outcome = yield
    report = outcome.get_result()
    setattr(item, f"_report_{report.when}", report)


def pytest_collection_modifyitems(config, items):
    allow_sd_write = config.getoption("allow_sd_write")
    allow_models = all(
        (ROOT / "src" / "user" / "capps" / "models" / name).is_file()
        for name in ("stories260K.bin", "tok512.bin")
    )
    for item in items:
        if item.get_closest_marker("requires_sd_write") and not allow_sd_write:
            item.add_marker(pytest.mark.skip(reason="requires --allow-sd-write"))
        if item.get_closest_marker("requires_models") and not allow_models:
            item.add_marker(pytest.mark.skip(reason="optional model assets are absent"))


@pytest.fixture(scope="session")
def image_build(request, pytestconfig):
    build_dir = Path(pytestconfig.getoption("build_dir"))
    if not build_dir.is_absolute():
        build_dir = (Path.cwd() / build_dir).resolve()
    model_dir = ROOT / "src" / "user" / "capps" / "models"
    have_models = all(
        (model_dir / name).is_file() for name in ("stories260K.bin", "tok512.bin")
    )
    targets: set[str] = set()
    for item in request.session.items:
        marker = item.get_closest_marker("image")
        if marker is not None:
            if len(marker.args) != 1:
                raise pytest.UsageError("image marker expects exactly one target name")
            if item.get_closest_marker("requires_models") is not None and not have_models:
                continue
            if (
                item.get_closest_marker("requires_sd_write") is not None
                and not pytestconfig.getoption("allow_sd_write")
            ):
                continue
            targets.add(str(marker.args[0]))
    manifest_path = build_dir / "image-manifest.json"
    log_dir = Path(pytestconfig.getoption("log_dir"))
    log_dir.mkdir(parents=True, exist_ok=True)

    if targets:
        if pytestconfig.getoption("no_build"):
            if not manifest_path.is_file():
                pytest.fail(
                    f"--no-build requires existing {manifest_path}; run meson setup/compile first"
                )
        else:
            if not build_dir.is_dir():
                pytest.fail(
                    f"Meson build directory {build_dir} does not exist; run meson setup {build_dir}"
                )
            command = ["meson", "compile", "-C", str(build_dir), *sorted(targets)]
            started = time.time()
            result = subprocess.run(command, capture_output=True, text=True)
            stamp = time.strftime("%Y%m%d-%H%M%S", time.localtime(started))
            log_path = log_dir / f"{stamp}-pytest-meson-build.log"
            log_path.write_text(result.stdout + result.stderr, encoding="utf-8")
            if result.returncode != 0:
                pytest.fail(
                    f"Meson build failed for targets {sorted(targets)}; log: {log_path}"
                )
    if not manifest_path.is_file():
        pytest.fail(f"image manifest is missing: {manifest_path}")
    manifest = load_manifest(manifest_path)
    images = BuildImages(build_dir, manifest, targets)
    for name in sorted(targets):
        info = images.require_target(name)
        if info is None:
            pytest.fail(f"target {name!r} is missing from {manifest_path}")
        if info.info.get("platform") == "qemu":
            for key in ("kernel", "initramfs", "disk"):
                if not info.artifact(key).is_file():
                    pytest.fail(
                        f"missing {key} output for {name!r}: {info.artifact(key)}"
                    )
        elif info.info.get("platform") == "k3":
            for key in ("kernel", "image", "initramfs", "nvme"):
                if key in info.info and not info.artifact(key).is_file():
                    pytest.fail(
                        f"missing {key} output for {name!r}: {info.artifact(key)}"
                    )
    return images
