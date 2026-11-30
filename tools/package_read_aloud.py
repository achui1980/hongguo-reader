"""Build and install the self-contained read-aloud helper next to the reader."""

from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


def package_read_aloud(executable_dir: Path):
    uv = shutil.which("uv")
    if not uv:
        raise SystemExit("uv is required on the machine building the desktop package.")
    entry = Path(__file__).with_name("edge_tts_entry.py").resolve()
    name = "qidu-edge-tts"
    executable = name + (".exe" if sys.platform == "win32" else "")
    with tempfile.TemporaryDirectory(prefix="qidu-tts-") as temp:
        work = Path(temp)
        subprocess.run([
            uv, "run", "--no-project", "--python", "3.12",
            "--with", "edge-tts==7.3.1", "--with", "truststore==0.10.5",
            "--with", "pyinstaller==6.22.3", "pyinstaller", "--noconfirm",
            "--onedir", "--console", "--name", name,
            "--distpath", str(work / "dist"), "--workpath", str(work / "build"),
            "--specpath", str(work), str(entry),
        ], cwd=work, check=True)
        helper = work / "dist" / name
        subprocess.run([str(helper / executable), "--help"], capture_output=True, check=True)
        destination = executable_dir / "read-aloud"
        if destination.exists():
            shutil.rmtree(destination)
        shutil.copytree(helper, destination, symlinks=True)
