"""Build a portable Linux reader archive for the current host architecture."""

import platform
from pathlib import Path
import subprocess
import sys
import tarfile


def main():
    if sys.platform != "linux":
        raise SystemExit("Linux is required")
    root = Path(__file__).resolve().parent.parent
    subprocess.run(
        ["cargo", "build", "--locked", "--release", "--bin", "hongguo-reader-demo"],
        cwd=root,
        check=True,
    )
    bundle = root / "target/bundle"
    bundle.mkdir(parents=True, exist_ok=True)
    archive = bundle / f"qidu-linux-{platform.machine()}.tar.gz"
    with tarfile.open(archive, "w:gz") as output:
        output.add(root / "target/release/hongguo-reader-demo", arcname="qidu-linux/qidu")
    print(f"Linux reader archive: {archive}")


if __name__ == "__main__":
    main()
