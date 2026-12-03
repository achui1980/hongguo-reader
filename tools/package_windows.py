"""Build a Windows Tauri installer with the egui rollback helper."""

import argparse
from pathlib import Path
import shutil
import sys

from package_tauri import build_tauri


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--release", action="store_true", help="build the optimized installer")
    args = parser.parse_args()
    if sys.platform != "win32":
        parser.error("Windows is required")
    root = Path(__file__).resolve().parent.parent
    bundle = build_tauri(root, "nsis", args.release)
    installers = sorted((bundle / "nsis").glob("*-setup.exe"))
    if len(installers) != 1:
        raise SystemExit(f"expected one Tauri NSIS installer, found {len(installers)}")
    destination = root / "target/bundle/qidu-windows"
    destination.mkdir(parents=True, exist_ok=True)
    shutil.copy2(installers[0], destination / installers[0].name)
    print(f"Windows Tauri installer: {destination / installers[0].name}")


if __name__ == "__main__":
    main()
