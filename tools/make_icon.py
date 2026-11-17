"""Draw the original Qidu open-book icon using only Python's standard library."""
from pathlib import Path
import struct
import subprocess
import zlib


def make_icon(resources: Path):
    iconset = resources / "Qidu.iconset"
    iconset.mkdir(exist_ok=True)
    for size in (16, 32, 64, 128, 256, 512, 1024):
        rows = bytearray()
        for y in range(size):
            rows.append(0)
            for x in range(size):
                u, v = (x + .5) / size, (y + .5) / size
                # Rounded forest-green tile, ivory open pages and a gold bookmark.
                dx, dy = max(.19-u, 0, u-.81), max(.19-v, 0, v-.81)
                inside = dx*dx + dy*dy < .18**2
                color = (43, 76, 62, 255) if inside else (0, 0, 0, 0)
                if .22 < u < .78 and .28 < v < .73 - .12*abs(u-.5):
                    color = (245, 239, 218, 255)
                if .49 < u < .51 and .28 < v < .74:
                    color = (43, 76, 62, 255)
                if .64 < u < .69 and .26 < v < .49 - abs(u-.665):
                    color = (201, 161, 85, 255)
                rows.extend(color)
        def chunk(name, data):
            return struct.pack(">I", len(data)) + name + data + struct.pack(">I", zlib.crc32(name + data))
        png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0))
        png += chunk(b"IDAT", zlib.compress(bytes(rows))) + chunk(b"IEND", b"")
        names = {16: ["16x16"], 32: ["16x16@2x", "32x32"], 64: ["32x32@2x"],
                 128: ["128x128"], 256: ["128x128@2x", "256x256"],
                 512: ["256x256@2x", "512x512"], 1024: ["512x512@2x"]}
        for name in names[size]:
            (iconset / f"icon_{name}.png").write_bytes(png)
    subprocess.run(["/usr/bin/iconutil", "-c", "icns", str(iconset), "-o", str(resources / "Qidu.icns")], check=True)
