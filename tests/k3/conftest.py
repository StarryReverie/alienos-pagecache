from __future__ import annotations

from pathlib import Path

import pytest

from tests.k3.harness import BoardLock, K3Handle


@pytest.fixture(scope="session")
def board_lock(pytestconfig):
    identity = pytestconfig.getoption("board_lock_id")
    if not identity:
        pytest.fail(
            "K3 board tests require --board-lock-id or BOARD_LOCK_ID "
            "with the physical board identity"
        )
    if not pytestconfig.getoption("board_reserved"):
        pytest.fail(
            "K3 board tests require --board-reserved or BOARD_RESERVED=1 "
            "confirming an exclusive board-service session or single-runner reservation"
        )
    lock = BoardLock(identity)
    lock.acquire()
    yield lock
    lock.release()


@pytest.fixture
def k3_board(request, image_build, pytestconfig, board_lock):
    marker = request.node.get_closest_marker("image")
    if marker is None:
        pytest.fail("k3 fixture requires an image marker")
    target_name = str(marker.args[0])
    if not target_name.startswith("k3-"):
        pytest.fail(f"k3 fixture received non-K3 target {target_name!r}")
    built = image_build.target(target_name)
    image = built.artifact("image")
    if not image.is_file():
        pytest.fail(f"missing K3 FIT image: {image}")
    attempts = pytestconfig.getoption("k3_attempts")
    if attempts < 1:
        pytest.fail("--k3-attempts must be at least 1")
    return K3Handle(
        target=built,
        board=pytestconfig.getoption("board"),
        attempts=attempts,
        log_dir=Path(pytestconfig.getoption("log_dir")),
        nodeid=request.node.nodeid,
    )
