"""Offline native smoke: external runtime config, two requests, names/counts only.

Run after packaging, with HG_SIGNER_* environment configured as documented.
Never opens an HTTP connection or persists signature values.
"""
import json
from pathlib import Path
import sys

from probe_detail_catalog import run_bounded


def main():
    jar = Path(__file__).resolve().parents[1] / "sidecar/target/signer-sidecar-0.1.0.jar"
    requests = [
        {"id": "smoke-1", "url": "https://reading.snssdk.com/reading/test?x=%2f&x=2+3", "headers": {"User-Agent": "offline-smoke"}},
        {"id": "smoke-2", "url": "https://reading.snssdk.com/reading/test?x=second", "headers": {"User-Agent": "offline-smoke", "X-Test": "second"}},
    ]
    try:
        result = run_bounded(["java", "-jar", str(jar)], timeout=60,
            stdout_limit=512 * 1024, stderr_limit=16 * 1024,
            input=("\n".join(json.dumps(r) for r in requests) + "\n").encode())
        if result.returncode != 0:
            # Only fixed error kind is safe to report, never child message/bytes.
            lines = result.stdout.splitlines()
            kind = json.loads(lines[0]).get("error", {}).get("kind") if lines else None
            print("native smoke failed; kind=" + (kind if kind in ("init", "sign", "protocol") else "process"))
            return 1
        responses = [json.loads(line) for line in result.stdout.splitlines()]
        if len(responses) != 2 or result.stderr:
            raise ValueError()
        for request, response in zip(requests, responses):
            if response.get("id") != request["id"] or set(response) != {"id", "headers"}:
                raise ValueError()
            headers = response["headers"]
            if not headers or not all(isinstance(v, str) and v for v in headers.values()):
                raise ValueError()
            names = sorted(headers)
            if any(not name.startswith("X-") or not name.replace("-", "").isalnum() for name in names):
                raise ValueError()
            print(json.dumps({"id": response["id"], "header_count": len(headers), "header_names": names}))
        print("offline persistent native smoke passed; stderr_bytes=0")
        return 0
    except Exception:
        print("native smoke failed; sanitized protocol/process error")
        return 1


if __name__ == "__main__":
    sys.exit(main())
