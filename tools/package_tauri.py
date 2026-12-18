"""Build the default Tauri app and stage the legacy egui rollback helper."""

import json
from pathlib import Path
import shutil
import stat
import subprocess
import sys

from package_read_aloud import package_read_aloud
from package_java import package_java


def build_tauri(root: Path, bundles: str, release: bool, include_read_aloud: bool = True, include_java_runtime: bool = True) -> Path:
    desktop = root / "desktop"
    tauri = desktop / "src-tauri"
    profile = "release" if release else "debug"
    resources = tauri / "target/qidu-package-resources"

    if resources.exists():
        raise FileExistsError(f"refusing to overwrite staged package resources: {resources}")
    if not (desktop / "node_modules/@tauri-apps/cli").exists():
        subprocess.run(["npm", "ci"], cwd=desktop, check=True)
    legacy_command = ["cargo", "build", "--locked", "--bin", "hongguo-reader-demo"]
    if release:
        legacy_command.append("--release")
    subprocess.run(legacy_command, cwd=root, check=True)

    resources.mkdir(parents=True)
    try:
        package_java(root, resources, include_runtime=include_java_runtime)
        suffix = ".exe" if sys.platform == "win32" else ""
        shutil.copy2(
            root / f"target/{profile}/hongguo-reader-demo{suffix}",
            resources / f"qidu-legacy{suffix}",
        )
        if include_read_aloud:
            package_read_aloud(resources)
            shutil.copytree(resources / "read-aloud", resources / "legacy-read-aloud")
        mappings = {}
        for source in sorted(resources.rglob("*")):
            if not (source.is_file() or source.is_symlink()):
                continue
            relative = source.relative_to(resources)
            if relative.parts[0] == "qidu-legacy" or relative.parts[0].startswith("qidu-legacy."):
                destination = Path("bin") / relative
            elif relative.parts[0] == "legacy-read-aloud":
                destination = Path("bin/read-aloud") / Path(*relative.parts[1:])
            else:
                destination = relative
            source_path = Path("target/qidu-package-resources") / relative
            mappings[source_path.as_posix()] = destination.as_posix()
            previous = tauri / "target" / profile / destination
            if previous.is_symlink():
                raise RuntimeError(f"refusing to overwrite symlinked package resource: {previous}")
            if previous.is_file():
                previous.chmod(previous.stat().st_mode | stat.S_IWRITE)
        command = ["npm", "run", "tauri", "--", "build", "--bundles", bundles]
        if not release:
            command.append("--debug")
        command.extend(["--config", json.dumps({"bundle": {"resources": mappings}})])
        subprocess.run(command, cwd=desktop, check=True)
    finally:
        shutil.rmtree(resources)
    return tauri / "target" / profile / "bundle"
