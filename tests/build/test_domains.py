from __future__ import annotations

import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "build-system" / "domains.py"


def run_domains(root: Path, domain_list: Path, *extra: str) -> subprocess.CompletedProcess:
    return subprocess.run(
        ["python3", str(SCRIPT), "--root", str(root), str(domain_list), *extra],
        capture_output=True,
        text=True,
    )


def test_repository_domain_manifest_resolves():
    result = run_domains(ROOT, ROOT / "src" / "domains" / "domain-list.toml")
    assert result.returncode == 0, result.stderr
    lines = result.stdout.strip().splitlines()
    assert len(lines) == 36
    assert "init vfs common/vfs/gvfs/Cargo.toml" in lines
    assert "init syscall common/syscall/gsyscall/Cargo.toml" in lines
    assert "disk vfs2 common/vfs2/gvfs2/Cargo.toml" in lines


def _write_manifest(root: Path, tree: str, name: str) -> None:
    manifest = root / "src" / "domains" / tree / name / f"g{name}" / "Cargo.toml"
    manifest.parent.mkdir(parents=True)
    manifest.write_text("[package]\nname = \"g\"\n", encoding="utf-8")


def _write_list(root: Path, members: list[str]) -> Path:
    path = root / "src" / "domains" / "domain-list.toml"
    path.parent.mkdir(parents=True, exist_ok=True)
    listed = ", ".join(f'"{name}"' for name in members)
    path.write_text(
        "[domains]\n"
        f"members = [{listed}]\n"
        f"init_members = [{listed}]\n"
        "disk_members = []\n",
        encoding="utf-8",
    )
    return path


def test_missing_manifest_fails(tmp_path: Path):
    domain_list = _write_list(tmp_path, ["alpha"])
    result = run_domains(tmp_path, domain_list)
    assert result.returncode != 0
    assert "expected one manifest" in result.stderr


def test_duplicate_manifest_fails(tmp_path: Path):
    _write_manifest(tmp_path, "common", "alpha")
    _write_manifest(tmp_path, "fs", "alpha")
    domain_list = _write_list(tmp_path, ["alpha"])
    result = run_domains(tmp_path, domain_list)
    assert result.returncode != 0
    assert "found 2" in result.stderr


def test_init_and_disk_overlap_fails(tmp_path: Path):
    _write_manifest(tmp_path, "common", "alpha")
    domain_list = tmp_path / "src" / "domains" / "domain-list.toml"
    domain_list.write_text(
        "[domains]\n"
        'members = ["alpha"]\n'
        'init_members = ["alpha"]\n'
        'disk_members = ["alpha"]\n',
        encoding="utf-8",
    )
    result = run_domains(tmp_path, domain_list)
    assert result.returncode != 0
    assert "both init and disk" in result.stderr


def test_output_file_written(tmp_path: Path):
    _write_manifest(tmp_path, "drivers", "alpha")
    domain_list = _write_list(tmp_path, ["alpha"])
    output = tmp_path / "manifest.txt"
    result = run_domains(tmp_path, domain_list, str(output))
    assert result.returncode == 0, result.stderr
    assert output.read_text(encoding="utf-8") == (
        "init alpha drivers/alpha/galpha/Cargo.toml\n"
    )
