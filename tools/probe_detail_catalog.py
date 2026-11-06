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
import selectors
import signal
import subprocess
import time
from urllib.parse import urlencode, urlsplit


PATHS = {
    "detail": "/reading/bookapi/detail/v/",
    "catalog": "/reading/bookapi/directory/all_items/v/",
}
# Path-scoped schema names: response-controlled dictionary keys never become
# output paths unless explicitly recognized here. Unknown subtrees are omitted.
BOOK_KEYS = frozenset("""book_id book_name author author_id book_type abstract
thumb_url thumb_uri word_number serial_count creation_status update_status
first_chapter_item_id second_chapter_item_id last_chapter_item_id
first_chapter_title last_chapter_title last_chapter_update_time related_bookids
related_audio_bookids related_audio_book_id score category category_v2 tags
hide_listen_ball ai_character_cards directory_tags title_page_tags
read_count_show_strategy author_info original_author_ids audio_enable_random_play
ai_video_aspect_ratio para_match_infos real_chapter_order sub_abstract use_square_pic isbn""".split())
SCHEMA_KEYS = {
    "$": frozenset(("code", "message", "data", "ban_recover")),
    "$.data": BOOK_KEYS | frozenset(("item_list", "item_data_list", "book_info",
                                     "additional_item_data_list", "catalog_data", "origin_chapter_ad_status")),
    "$.data.book_info": BOOK_KEYS,
    "$.data.item_data_list[]": frozenset("item_id version title volume_name chapter_type first_pass_time chapter_word_number is_review".split()),
    "$.data.catalog_data[]": frozenset(("catalog_id", "catalog_title", "item_id")),
    "$.data.author_info": frozenset("can_follow is_author is_cp gender profile_gender relation_type author_role description encode_user_id user_avatar user_id user_name has_medal is_cancelled is_official_cert is_vip ugc_read_book_count user_type fans_schema follow_schema".split()),
}


def run_bounded(command, *, timeout, stdout_limit, stderr_limit, input=b"", **kwargs):
    """Drain both pipes with hard byte limits; kill/reap on overflow or timeout.

    Nonblocking stdin shares the selector so a child cannot deadlock capture by
    writing before reading. No captured diagnostic bytes enter exception text.
    """
    buffers = {"stdout": bytearray(), "stderr": bytearray()}
    limits = {"stdout": stdout_limit, "stderr": stderr_limit}
    process = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                               stderr=subprocess.PIPE, start_new_session=True, **kwargs)
    selector = selectors.DefaultSelector()
    deadline = time.monotonic() + timeout
    pending = memoryview(input)
    try:
        for name in buffers:
            stream = getattr(process, name)
            os.set_blocking(stream.fileno(), False)
            selector.register(stream, selectors.EVENT_READ, name)
        if pending:
            os.set_blocking(process.stdin.fileno(), False)
            selector.register(process.stdin, selectors.EVENT_WRITE, "stdin")
        else:
            process.stdin.close()
        while selector.get_map():
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise ProbeError("timeout", "bounded subprocess deadline exceeded")
            for key, _ in selector.select(remaining):
                if key.data == "stdin":
                    try:
                        pending = pending[os.write(key.fd, pending[:65536]):]
                    except BrokenPipeError:
                        pending = memoryview(b"")
                    if not pending:
                        selector.unregister(key.fileobj)
                        key.fileobj.close()
                    continue
                name = key.data
                # Read only one byte beyond the remaining allowance, not a
                # possibly unbounded communicate()/read() allocation.
                chunk = os.read(key.fd, min(65536, limits[name] - len(buffers[name]) + 1))
                if not chunk:
                    selector.unregister(key.fileobj)
                    key.fileobj.close()
                elif len(buffers[name]) + len(chunk) > limits[name]:
                    raise ProbeError("overflow", "subprocess output byte limit exceeded")
                else:
                    buffers[name].extend(chunk)
        try:
            code = process.wait(timeout=max(0, deadline - time.monotonic()))
        except subprocess.TimeoutExpired:
            raise ProbeError("timeout", "bounded subprocess deadline exceeded") from None
        return subprocess.CompletedProcess(command, code, bytes(buffers["stdout"]), bytes(buffers["stderr"]))
    finally:
        try:
            # Also release descendants that inherited pipes. The owned process
            # group cannot outlive a failed capture, even if SIGTERM is ignored.
            try:
                os.killpg(process.pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
            try:
                process.wait(timeout=0.2)
            except subprocess.TimeoutExpired:
                pass
            try:
                os.killpg(process.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            process.wait()
        finally:
            selector.close()
            for stream in (process.stdin, process.stdout, process.stderr):
                stream.close()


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
        signed = run_bounded(["java", "-cp", ".:deps/*", "DesktopProbe"],
                                cwd=root, env=env, timeout=120,
                                stdout_limit=1048576, stderr_limit=262144,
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
        response = run_bounded(["curl", "--disable", "--config", "-"],
                                  input=("\n".join(config) + "\n").encode(),
                                  stdout_limit=8388608 + 4, stderr_limit=65536, timeout=50)
        if response.returncode:
            raise ProbeError("transport", f"curl failed with exit code {response.returncode}")
        body, status = response.stdout.rsplit(b"\n", 1)
        return int(status), body
    except subprocess.TimeoutExpired:
        raise ProbeError("timeout", "bounded subprocess deadline exceeded") from None
    except (OSError, ValueError, KeyError, TypeError):
        raise ProbeError("local", "local signer or transport setup failed; diagnostics suppressed") from None
    finally:
        cleanup_errors = 0
        try:
            for name, original in saved.items():
                try:
                    path = root / name
                    path.unlink(missing_ok=True)
                    if original is not None:
                        with os.fdopen(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "wb") as stream:
                            stream.write(original[0])
                        path.chmod(original[1])
                except OSError:
                    cleanup_errors += 1
        finally:
            try:
                os.close(fd)
            except OSError:
                cleanup_errors += 1
        if cleanup_errors:
            raise ProbeError("cleanup", f"signer cleanup failed for {cleanup_errors} operations; diagnostics suppressed") from None


def summarize_response(http_status, body, *, endpoint):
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
                if key not in SCHEMA_KEYS.get(path, ()):
                    result["unknown_fields_omitted"] = True
                    continue
                child = path + "." + key
                walk(item, child, depth + 1)

    walk(value, "$")
    result.update(structure=structure, pagination=pagination, books=books,
                  chapter_lists=chapter_lists, related_book_ids=related)
    if isinstance(value, dict) and type(value.get("code")) is int:
        result["business_code"] = value["code"]
    try:
        data = validate_envelope(value)
        if not isinstance(data, dict) or endpoint not in PATHS:
            raise ProbeError("shape", "endpoint data must be an object")
        book = data if endpoint == "detail" else data.get("book_info")
        if (not isinstance(book, dict) or not public_id(book.get("book_id"))
                or not all(isinstance(book.get(key), str) and book[key].strip()
                           for key in ("book_name", "author"))):
            raise ProbeError("shape", "endpoint requires nonempty book metadata")
        if endpoint == "catalog":
            rows = data.get("item_data_list")
            if (not isinstance(rows, list) or not rows
                    or not all(isinstance(row, dict) and public_id(row.get("item_id"))
                               and isinstance(row.get("title"), str) and row["title"].strip()
                               for row in rows)):
                raise ProbeError("shape", "catalog requires nonempty chapter rows")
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
                    record.update(summarize_response(status, body, endpoint=endpoint))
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
