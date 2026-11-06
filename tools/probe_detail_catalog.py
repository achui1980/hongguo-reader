"""Bounded GET-only detail/catalog investigation using the existing M0 signer.

No registration, replay helper, response-body persistence, or automatic retries.
Only sanitized structural observations leave the process. M0 exchange files are
private and restored after each call; do not run other M0 consumers concurrently.
"""

import argparse
import fcntl
import json
import os
from pathlib import Path
import re
import subprocess
import time
from urllib.parse import urlencode, urlsplit


PATHS = {
    "detail": "/reading/bookapi/detail/v/",
    "catalog": "/reading/bookapi/directory/all_items/v/",
}
PRIVATE_KEY = re.compile(r"token|cookie|secret|signature|authorization|device|install|encrypt|content|password|session|key", re.I)


def build_url(endpoint, book_id, identity, timestamp_ms):
    """Use DEX-grounded defaults, omitting nullable request fields."""
    if endpoint not in PATHS or not re.fullmatch(r"[0-9]{1,20}", book_id):
        raise ProbeError("config", "invalid endpoint or book identifier")
    for key in ("device_id", "install_id"):
        if not re.fullmatch(r"[0-9]{1,20}", str(identity.get(key, ""))) or int(identity[key]) <= 0:
            raise ProbeError("config", "existing nonzero identity required")
    query = dict(device_platform="android", os="android", ssmix="a",
                 _rticket=str(timestamp_ms), channel="huawei_8662_64", aid="8662",
                 app_name="novelread", version_code="74332", version_name="7.4.3.32",
                 device_type="sdk_gphone64_arm64", os_api="34", os_version="14",
                 host_abi="arm64-v8a", device_id=str(identity["device_id"]),
                 iid=str(identity["install_id"]), book_id=book_id,
                 book_type="0", need_version="false")
    return "https://reading.snssdk.com" + PATHS[endpoint] + "?" + urlencode(query)


def signed_get(root, identity, url, cacert):
    """Sign and GET exactly once; keep credentials out of argv and diagnostics."""
    parsed = urlsplit(url)
    if (parsed.scheme != "https" or parsed.netloc != "reading.snssdk.com"
            or parsed.path not in PATHS.values() or parsed.fragment):
        raise ProbeError("config", "URL is outside the scoped endpoints")
    root = Path(root)
    headers = {"User-Agent": "com.phoenix.read/74332 (Linux; Android 14)",
               "Accept-Encoding": "identity"}
    names = ("request-url.txt", "request-headers.json", "signed-headers.json")
    # Lock the directory itself, without leaving an extra lock artifact behind.
    fd = os.open(root, os.O_RDONLY)
    saved = {}
    try:
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        for name in names:
            path = root / name
            if path.is_symlink():
                raise ProbeError("config", "signer exchange symlinks are unsupported")
            saved[name] = (path.read_bytes(), path.stat().st_mode & 0o777) if path.exists() else None
        for name in names:
            (root / name).unlink(missing_ok=True)
        for name, value in ((names[0], url), (names[1], json.dumps(headers))):
            with os.fdopen(os.open(root / name, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w") as stream:
                stream.write(value)
        env = dict(os.environ, HG_DEVICE_ID=str(identity["device_id"]),
                   HG_INSTALL_ID=str(identity["install_id"]))
        signed = subprocess.run(["java", "-cp", ".:deps/*", "DesktopProbe"],
                                cwd=root, env=env, capture_output=True, timeout=120,
                                umask=0o077)
        if signed.returncode:
            raise ProbeError("signer", "signer failed; diagnostics suppressed")
        signed_path = root / names[2]
        signed_path.chmod(0o600)
        signed_headers = json.loads(signed_path.read_bytes())
        if not isinstance(signed_headers, dict) or not signed_headers:
            raise ProbeError("signer", "signer returned no headers")
        headers.update(signed_headers)
        # curl reads URL and headers through stdin, not process-list-visible argv.
        def quote(value):
            if not isinstance(value, str) or any(c in value for c in "\r\n\x00"):
                raise ProbeError("config", "invalid curl configuration value")
            return '"' + value.replace("\\", "\\\\").replace('"', '\\"') + '"'
        config = ['silent', 'show-error', 'request = "GET"', 'proto = "=https"',
                  'connect-timeout = 15', 'max-time = 40', 'max-filesize = 8388608',
                  'write-out = "\\n%{http_code}"', "url = " + quote(url)]
        if cacert:
            config.append("cacert = " + quote(str(cacert)))
        for key, value in headers.items():
            config.append("header = " + quote(key + ": " + value))
        response = subprocess.run(["curl", "--disable", "--config", "-"],
                                  input=("\n".join(config) + "\n").encode(),
                                  capture_output=True, timeout=50)
        if response.returncode:
            raise ProbeError("transport", f"curl failed with exit code {response.returncode}")
        body, status = response.stdout.rsplit(b"\n", 1)
        return int(status), body
    except subprocess.TimeoutExpired:
        raise ProbeError("timeout", "bounded subprocess deadline exceeded") from None
    except (OSError, ValueError, KeyError, TypeError):
        raise ProbeError("local", "local signer or transport setup failed; diagnostics suppressed") from None
    finally:
        for name, original in saved.items():
            path = root / name
            path.unlink(missing_ok=True)
            if original is not None:
                with os.fdopen(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "wb") as stream:
                    stream.write(original[0])
                path.chmod(original[1])
        os.close(fd)


def summarize_response(http_status, body):
    """Retain structure and allowlisted public metadata, never raw messages."""
    result = {"http_status": http_status, "response_bytes": len(body)}
    try:
        value = json.loads(body)
    except (ValueError, UnicodeError):
        return dict(result, status="http" if http_status != 200 else "json")
    structure = {}
    pagination = []
    books = []
    chapter_lists = []
    related = []

    def public_id(value):
        return str(value) if type(value) in (str, int) and re.fullmatch(r"[0-9]{1,20}", str(value)) else None

    def walk(node, path, depth=0):
        if depth > 16 or len(structure) >= 2000:
            result["structure_truncated"] = True
            return
        kind = ("null" if node is None else "boolean" if isinstance(node, bool)
                else "object" if isinstance(node, dict) else "array" if isinstance(node, list)
                else "string" if isinstance(node, str) else "integer" if isinstance(node, int)
                else "number")
        row = structure.setdefault(path, {"types": []})
        if kind not in row["types"]:
            row["types"].append(kind)
            row["types"].sort()
        if isinstance(node, list):
            row.setdefault("lengths", [])
            if len(node) not in row["lengths"]:
                row["lengths"].append(len(node))
            if path in ("$.data.item_data_list", "$.data.item_list") and node:
                chapter_lists.append({"path": path, "count": len(node),
                                      "first_item_id": public_id(node[0].get("item_id")) if isinstance(node[0], dict) else None,
                                      "last_item_id": public_id(node[-1].get("item_id")) if isinstance(node[-1], dict) else None})
            for item in node:
                walk(item, path + "[]", depth + 1)
        elif isinstance(node, dict):
            if path in ("$.data", "$.data.book_info") and "book_name" in node:
                book = {"path": path}
                for key in ("book_id", "book_name", "author"):
                    item = node.get(key)
                    if key == "book_id":
                        book[key] = public_id(item)
                    elif isinstance(item, str) and len(item) <= 200 and not any(ord(c) < 32 for c in item):
                        book[key] = item
                books.append(book)
                for key in ("related_bookids", "related_audio_bookids", "related_audio_book_id"):
                    item = node.get(key)
                    if isinstance(item, str) and re.fullmatch(r"[0-9,\s\[\]\"]{1,1000}", item):
                        for candidate in re.findall(r"[0-9]{1,20}", item):
                            if int(candidate) > 0 and candidate not in related:
                                related.append(candidate)
            for key, item in node.items():
                if not re.fullmatch(r"[A-Za-z_][A-Za-z_0-9]{0,79}", key):
                    continue
                child = path + "." + key
                if re.search(r"cursor|has_more|next_page|page_token", key, re.I):
                    pagination.append({"path": child, "nonempty": bool(item)})
                if not PRIVATE_KEY.search(key):
                    walk(item, child, depth + 1)

    walk(value, "$")
    result.update(structure=structure, pagination=pagination, books=books,
                  chapter_lists=chapter_lists, related_book_ids=related)
    if isinstance(value, dict) and type(value.get("code")) is int:
        result["business_code"] = value["code"]
    try:
        validate_envelope(value)
        result["status"] = "ok"
    except ProbeError as error:
        result["status"] = error.kind
    if http_status != 200:
        result["status"] = "http"
    return result


class ProbeError(Exception):
    """A sanitized envelope error with a stable machine-readable kind."""

    def __init__(self, kind: str, message: str):
        super().__init__(message)
        self.kind = kind


def validate_envelope(value):
    """Return ``data`` from a valid success envelope without exposing bodies."""
    if not isinstance(value, dict):
        raise ProbeError("shape", "response envelope must be a JSON object")
    if type(value.get("code")) is not int or "data" not in value:
        raise ProbeError("shape", "response envelope requires integer code and data")
    if value["code"] != 0:
        raise ProbeError("business", f"response business code {value['code']}")
    return value["data"]


def main() -> int:
    parser = argparse.ArgumentParser(description="GET-only signed detail/catalog structural probe")
    parser.add_argument("--book-id", required=True, action="append", help="existing book ID (at most two)")
    parser.add_argument("--m0-dir", type=Path, default=os.environ.get("HG_M0_DIR"))
    parser.add_argument("--identity", type=Path, default=os.environ.get("HG_IDENTITY_FILE"))
    parser.add_argument("--cacert", type=Path, default=os.environ.get("HG_CA_CERT"))
    args = parser.parse_args()
    try:
        if not args.m0_dir or not 1 <= len(args.book_id) <= 2:
            raise ProbeError("config", "existing M0 directory and one or two book IDs required")
        root = Path(args.m0_dir).resolve()
        identity_path = Path(args.identity) if args.identity else root / "desktop-identity.json"
        identity = json.loads(identity_path.read_bytes())
        if not isinstance(identity, dict):
            raise ProbeError("config", "existing identity must be a JSON object")
        # Validate all inputs before the first network call.
        for book_id in args.book_id:
            build_url("detail", book_id, identity, 0)
        results = []
        for book_id in args.book_id:
            for endpoint in PATHS:
                record = {"book_id": book_id, "endpoint": endpoint, "method": "GET", "path": PATHS[endpoint]}
                try:
                    url = build_url(endpoint, book_id, identity, int(time.time() * 1000))
                    status, body = signed_get(root, identity, url, args.cacert)
                    record.update(summarize_response(status, body))
                except ProbeError as error:
                    record.update(status=error.kind, error=str(error))
                results.append(record)
        print(json.dumps({"observed_at_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
                          "results": results}, ensure_ascii=False, indent=2))
        return 0 if all(row["status"] == "ok" for row in results) else 1
    except (OSError, ValueError, TypeError):
        print(json.dumps({"status": "config", "error": "cannot load existing local identity"}))
        return 1
    except ProbeError as error:
        print(json.dumps({"status": error.kind, "error": str(error)}))
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
