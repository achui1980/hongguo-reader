"""Build a Linux Tauri deb package archive for the current host architecture."""

import argparse
import platform
from pathlib import Path
import subprocess
import sys
import tarfile

from package_tauri import build_tauri


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--java-runtime", choices=("bundled", "system"), default="bundled", help="bundle Java or use installed system Java")
    args = parser.parse_args()
    if sys.platform != "linux":
        raise SystemExit("Linux is required")
    root = Path(__file__).resolve().parent.parent
    bundle = build_tauri(root, "deb", True, include_read_aloud=False, include_java_runtime=args.java_runtime == "bundled")
    packages = sorted((bundle / "deb").glob("*.deb"))
    if len(packages) != 1:
        raise SystemExit(f"expected one Tauri deb package, found {len(packages)}")
    output = root / "target/bundle"
    output.mkdir(parents=True, exist_ok=True)
    archive = output / f"qidu-linux-{platform.machine()}-{args.java_runtime}.tar.gz"
    with tarfile.open(archive, "w:gz") as result:
        result.add(packages[0], arcname="qidu-linux/qidu.deb")
    print(f"Linux Tauri package archive: {archive}")


if __name__ == "__main__":
    main()
