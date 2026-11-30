"""Build a local macOS app bundle, without copying private runtime assets."""
import argparse
import os
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys
from make_icon import make_icon
from package_read_aloud import package_read_aloud


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--release", action="store_true", help="build the optimized binary")
    args = parser.parse_args()
    if sys.platform != "darwin":
        parser.error("macOS is required")
    root = Path(__file__).resolve().parent.parent
    command = ["cargo", "build", "--locked", "--bin", "hongguo-reader-demo"]
    if args.release:
        command.append("--release")
    subprocess.run(command, cwd=root, check=True)
    profile = "release" if args.release else "debug"
    app = root / "target/bundle/栖读.app"
    contents = app / "Contents"
    macos = contents / "MacOS"
    macos.mkdir(parents=True, exist_ok=True)
    resources = contents / "Resources"
    resources.mkdir(exist_ok=True)
    make_icon(resources)
    shutil.copy2(root / f"target/{profile}/hongguo-reader-demo", macos / "qidu")
    package_read_aloud(resources)
    legacy_helper = macos / "read-aloud"
    if legacy_helper.is_dir():
        shutil.rmtree(legacy_helper)
    launcher = macos / "launch"
    launcher.write_text(
        '#!/bin/sh\n'
        'export PATH="/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin:${PATH}"\n'
        'exec "$(dirname "$0")/qidu" "$@"\n',
        encoding="utf-8",
    )
    os.chmod(launcher, 0o755)
    with (contents / "Info.plist").open("wb") as stream:
        plistlib.dump({
            "CFBundleName": "栖读",
            "CFBundleDisplayName": "栖读",
            "CFBundleIdentifier": "local.qidu.reader",
            "CFBundleExecutable": "launch",
            "CFBundlePackageType": "APPL",
            "CFBundleShortVersionString": "0.3.0",
            "CFBundleVersion": "3",
            "CFBundleIconFile": "Qidu.icns",
            "NSHighResolutionCapable": True,
            "NSHumanReadableCopyright": "栖读 · 私人的阅读时光",
        }, stream)
    subprocess.run(["/usr/bin/codesign", "--force", "--sign", "-", str(app)], check=True)
    subprocess.run(["/usr/bin/codesign", "--verify", "--deep", "--strict", str(app)], check=True)
    print(f"Local app bundle: {app}")


if __name__ == "__main__":
    main()
