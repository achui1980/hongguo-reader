"""Build the default macOS Tauri app bundle with the egui rollback helper."""

import argparse
from pathlib import Path
import subprocess
import sys

from package_tauri import build_tauri


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--release", action="store_true", help="build the optimized app")
    parser.add_argument("--bundles", choices=("app", "app,dmg"), default="app,dmg", help="bundle formats (app skips disk-image creation)")
    parser.add_argument("--java-runtime", choices=("bundled", "system"), default="bundled", help="bundle Java or use installed system Java")
    args = parser.parse_args()
    if sys.platform != "darwin":
        parser.error("macOS is required")
    root = Path(__file__).resolve().parent.parent
    bundle = build_tauri(root, args.bundles, args.release, include_java_runtime=args.java_runtime == "bundled")
    app = bundle / "macos/栖读.app"
    if not app.is_dir():
        raise SystemExit(f"Tauri did not produce the expected app bundle: {app}")
    subprocess.run(["/usr/bin/codesign", "--force", "--deep", "--sign", "-", str(app)], check=True)
    subprocess.run(["/usr/bin/codesign", "--verify", "--deep", "--strict", str(app)], check=True)
    print(f"macOS app bundle: {app}")


if __name__ == "__main__":
    main()
