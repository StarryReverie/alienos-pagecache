from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path
import json


@dataclass(frozen=True)
class BuiltTarget:
    name: str
    build_dir: Path
    info: dict

    def artifact(self, key: str) -> Path:
        return self.build_dir / self.info[key]


class BuildImages:
    def __init__(self, build_dir: Path, manifest: dict, targets: set[str]):
        self.build_dir = build_dir
        self.manifest = manifest
        self.targets = targets
        self._by_name: dict[str, dict] = {}
        for platform in manifest.values():
            if isinstance(platform, dict):
                for name, info in platform.items():
                    if isinstance(info, dict):
                        self._by_name[name] = info

    def target(self, name: str) -> BuiltTarget:
        if name not in self.targets:
            raise AssertionError(f"image target {name!r} was not selected for build")
        info = self._by_name.get(name)
        if info is None:
            raise AssertionError(f"image target {name!r} is missing from image-manifest.json")
        return BuiltTarget(name=name, build_dir=self.build_dir, info=info)

    def require_target(self, name: str) -> BuiltTarget | None:
        info = self._by_name.get(name)
        if info is None:
            return None
        return BuiltTarget(name=name, build_dir=self.build_dir, info=info)


def load_manifest(path: Path) -> dict:
    return json.loads(path.read_text(encoding="utf-8"))
