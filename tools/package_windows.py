"""Build a portable Windows reader folder with its read-aloud helper."""

import argparse
from pathlib import Path
import shutil
import subprocess
import sys

from package_read_aloud import package_read_aloud


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--release", action="store_true", help="build the optimized binary")
    args = parser.parse_args()
    if sys.platform != "win32":
        parser.error("Windows is required")
    root = Path(__file__).resolve().parent.parent
    profile = "release" if args.release else "debug"
    command = ["cargo", "build", "--locked", "--bin", "hongguo-reader-demo"]
    if args.release:
        command.append("--release")
    subprocess.run(command, cwd=root, check=True)
    bundle = root / "target/bundle/qidu-windows"
    bundle.mkdir(parents=True, exist_ok=True)
    package_read_aloud(bundle)
    shutil.copy2(root / f"target/{profile}/hongguo-reader-demo.exe", bundle / "qidu.exe")
    print(f"Windows reader folder: {bundle}")


if __name__ == "__main__":
    main()
