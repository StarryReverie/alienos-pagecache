from __future__ import annotations

from pathlib import Path

import pytest

from tests.qemu.harness import prepare_shell

ROOT = Path(__file__).resolve().parents[3]
MODELS_PRESENT = all(
    (ROOT / "src" / "user" / "capps" / "models" / name).is_file()
    for name in ("stories260K.bin", "tok512.bin")
)


@pytest.mark.image("qemu-models-smp-2")
@pytest.mark.compat
@pytest.mark.requires_models
@pytest.mark.skipif(not MODELS_PRESENT, reason="optional model assets are absent")
def test_llama2_model_load(qemu):
    prepare_shell(qemu)
    qemu.command(
        "/tests/llama2 /tests/stories260K.bin -z /tests/tok512.bin -n 4 -i hi; "
        "echo LLAMA2_STATUS:$?",
        r"(?m)^LLAMA2_STATUS:0\s*$",
        timeout=120.0,
    )
    qemu.assert_clean()
