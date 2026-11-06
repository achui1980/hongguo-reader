"""Offline equivalent-input M0/JSONL/Rust acceptance; emits names/counts only.

External M0 assets and request exchange files are read-only. Probe outputs and
the Rust acceptance fixture live in a private temporary directory and are removed.
No request/replay/registration helper is invoked; no URL is sent over HTTP.
"""
import argparse
import json
import os
from pathlib import Path
import tempfile

from probe_detail_catalog import run_bounded


def run(command, **kwargs):
    result = run_bounded(command, timeout=120, stdout_limit=1024 * 1024,
                         stderr_limit=256 * 1024, **kwargs)
    if result.returncode:
        raise ValueError("offline process failed")
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--m0-dir", required=True, type=Path)
    args = parser.parse_args()
    m0 = args.m0_dir.resolve()
    repo = Path(__file__).resolve().parents[1]
    try:
        identity = json.loads((m0 / "desktop-identity.json").read_bytes())
        env = dict(os.environ, HG_DEVICE_ID=identity["device_id"], HG_INSTALL_ID=identity["install_id"])
        # DesktopProbe's verified source has this fixed APK/config profile.
        env.update(HG_SIGNER_APK="/Users/portz/Downloads/hongguo-7-4-3-32.apk",
                   HG_SIGNER_LIBRARY=str(m0 / "libmetasec_ml.so"),
                   HG_SIGNER_S4_CONSTANT=str(m0 / "s4-constant.bin"),
                   HG_SIGNER_PREFIX_CONSTANT=str(m0 / "signing-prefix.bin"),
                   HG_SIGNER_LICENSE=str(m0.parent / "metasec-license.txt"))
        with tempfile.TemporaryDirectory(prefix="hongguo-equivalent-") as temporary:
            root = Path(temporary)
            work = root / "m0"
            work.mkdir()
            for name in ("libmetasec_ml.so", "s4-constant.bin", "signing-prefix.bin",
                         "request-url.txt", "request-headers.json"):
                (work / name).symlink_to(m0 / name)
            (root / "metasec-license.txt").symlink_to(m0.parent / "metasec-license.txt")
            # Compile the actual read-only reference, rather than trusting a stale class.
            run(["javac", "--release", "8", "-cp", str(m0 / "deps/*"),
                 "-d", str(work), str(m0 / "DesktopProbe.java")], env=env)
            run(["java", "-cp", str(work) + os.pathsep + str(m0 / "deps/*"),
                 "DesktopProbe"], cwd=work, env=env)
            baseline = json.loads((work / "signed-headers.json").read_bytes())
            names = sorted(baseline)
            # This acceptance fixture is specifically the existing supported M0
            # request, not a universal six-header requirement on arbitrary URLs.
            if set(names) != {"X-Argus", "X-Gorgon", "X-Helios", "X-Khronos", "X-Ladon", "X-Medusa"}:
                raise ValueError("M0 supported-input control failed")
            print(json.dumps({"stage": "m0", "header_count": len(names), "header_names": names}))
            request = {"url": (work / "request-url.txt").read_text().strip(),
                       "headers": json.loads((work / "request-headers.json").read_bytes())}
            env["HG_SIGNER_STATE_DIR"] = str(root / "jsonl-state")
            requests = [dict(request, id="equivalent-1"), dict(request, id="equivalent-2")]
            result = run(["java", "-jar", str(repo / "sidecar/target/signer-sidecar-0.1.0.jar")],
                         env=env, input=("\n".join(json.dumps(r) for r in requests) + "\n").encode())
            responses = [json.loads(line) for line in result.stdout.splitlines()]
            if len(responses) != 2 or result.stderr:
                raise ValueError("sidecar stream failed")
            for sent, received in zip(requests, responses):
                if set(received) != {"id", "headers"} or received["id"] != sent["id"]:
                    raise ValueError("correlation failed")
                if set(received["headers"]) != set(names) or not all(received["headers"].values()):
                    raise ValueError("header family mismatch")
                print(json.dumps({"stage": "jsonl", "id": received["id"], "correlated": True,
                                  "header_count": len(names), "header_names": names, "equivalent": True}))
            fixture = root / "rust-input.json"
            fixture.write_text(json.dumps(dict(request, header_names=names)))
            env["HG_SIGNER_EQUIVALENT_INPUT"] = str(fixture)
            env["HG_SIGNER_STATE_DIR"] = str(root / "rust-state")
            run(["cargo", "test", "--test", "signer_protocol",
                 "real_java_native_signer_matches_equivalent_m0_input", "--", "--ignored", "--exact"],
                cwd=repo, env=env)
            print(json.dumps({"stage": "rust", "requests": 2, "equivalent": True,
                              "header_count": len(names), "header_names": names}))
            print("offline equivalent-input acceptance passed; sidecar stderr empty")
        return 0
    except Exception:
        print("offline equivalent-input acceptance failed; sanitized outcome")
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
