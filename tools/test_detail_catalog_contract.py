import unittest
import json
import os
from pathlib import Path
import subprocess
import tempfile
from unittest.mock import patch
from urllib.parse import parse_qs, urlsplit

from tools import probe_detail_catalog as probe
from tools.probe_detail_catalog import ProbeError, validate_envelope


class ValidateEnvelopeTests(unittest.TestCase):
    def test_returns_data_for_zero_code_detail_and_catalog_envelopes(self):
        detail = {"code": 0, "data": {"book_name": "Example", "author": "Writer"}}
        catalog = {"code": 0, "data": {"items": [{"item_id": "chapter-1"}]}}

        self.assertEqual(validate_envelope(detail), detail["data"])
        self.assertEqual(validate_envelope(catalog), catalog["data"])

    def test_raises_business_error_with_numeric_code_for_nonzero_code(self):
        with self.assertRaises(ProbeError) as raised:
            validate_envelope({"code": 17, "data": {"sensitive": "not exposed"}})

        self.assertEqual(raised.exception.kind, "business")
        self.assertIn("17", str(raised.exception))
        self.assertNotIn("sensitive", str(raised.exception))

    def test_raises_shape_error_when_code_or_data_is_missing(self):
        for value in ({"data": {}}, {"code": 0}, {"code": False, "data": {}},
                      {"code": "0", "data": {}}, [], None):
            with self.subTest(value=value):
                with self.assertRaises(ProbeError) as raised:
                    validate_envelope(value)
                self.assertEqual(raised.exception.kind, "shape")


class LiveProbeTests(unittest.TestCase):
    def test_builds_only_scoped_snake_case_get_queries(self):
        identity = {"device_id": "123", "install_id": "456"}
        for endpoint, path in (
            ("detail", "/reading/bookapi/detail/v/"),
            ("catalog", "/reading/bookapi/directory/all_items/v/"),
        ):
            url = probe.build_url(endpoint, "7520196476979399705", identity, 1000)
            parsed = urlsplit(url)
            query = parse_qs(parsed.query)
            self.assertEqual(parsed.scheme, "https")
            self.assertEqual(parsed.netloc, "reading.snssdk.com")
            self.assertEqual(parsed.path, path)
            self.assertEqual(query["book_id"], ["7520196476979399705"])
            self.assertEqual(query["book_type"], ["0"])
            self.assertEqual(query["need_version"], ["false"])
            self.assertNotIn("directory_source", query)
            self.assertEqual(query["device_id"], ["123"])
            self.assertEqual(query["iid"], ["456"])
        for endpoint, book_id in (("register", "123"), ("detail", "1&token=secret")):
            with self.assertRaises(ProbeError):
                probe.build_url(endpoint, book_id, identity, 1000)

    def test_retains_types_and_lengths_but_never_arbitrary_response_values(self):
        value = {"code": 0, "data": {"items": [
            {"item_id": "123", "title": "PRIVATE_TEXT", "token": "SECRET"},
            {"item_id": "456", "title": "PRIVATE_TEXT", "extra": True},
        ], "cookie": "SECRET"}, "message": "SECRET"}
        summary = probe.summarize_response(200, json.dumps(value).encode())
        text = json.dumps(summary)
        self.assertNotIn("SECRET", text)
        self.assertNotIn("PRIVATE_TEXT", text)
        self.assertEqual(summary["status"], "ok")
        self.assertEqual(summary["structure"]["$.data.items"], {"types": ["array"], "lengths": [2]})
        self.assertEqual(summary["structure"]["$.data.items[].extra"], {"types": ["boolean"]})
        self.assertNotIn("$.data.cookie", summary["structure"])

    def test_error_shapes_are_sanitized_and_distinguished(self):
        for http, body, status in (
            (200, b'{"code":17,"data":null,"message":"SECRET"}', "business"),
            (200, b'{"code":0,"message":"SECRET"}', "shape"),
            (200, b'SECRET', "json"),
            (403, b'SECRET', "http"),
        ):
            with self.subTest(status=status):
                result = probe.summarize_response(http, body)
                self.assertEqual(result["status"], status)
                self.assertNotIn("SECRET", json.dumps(result))

    def test_extracts_only_public_book_and_catalog_verification_metadata(self):
        value = {"code": 0, "data": {"book_info": {
            "book_name": "Example", "author": "Writer", "book_id": "123",
            "related_bookids": "456,789", "token": "SECRET"},
            "item_list": [], "item_data_list": [{"item_id": "11"}, {"item_id": "22"}]}}
        result = probe.summarize_response(200, json.dumps(value).encode())
        self.assertEqual(result["books"], [{"path": "$.data.book_info", "book_id": "123",
                                          "book_name": "Example", "author": "Writer"}])
        self.assertEqual(result["chapter_lists"], [{"path": "$.data.item_data_list", "count": 2,
                                                  "first_item_id": "11", "last_item_id": "22"}])
        self.assertEqual(result["related_book_ids"], ["456", "789"])
        self.assertNotIn("SECRET", json.dumps(result))

    def test_signer_and_curl_use_exact_get_and_restore_private_exchange_files(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            originals = {"request-url.txt": b"prior-url", "request-headers.json": b"{}",
                         "signed-headers.json": b'{"old":"old-signature"}'}
            for name, value in originals.items():
                (root / name).write_bytes(value)
            seen = []

            def run(command, **kwargs):
                seen.append(command[0])
                if command[0] == "java":
                    self.assertEqual(command, ["java", "-cp", ".:deps/*", "DesktopProbe"])
                    self.assertEqual(kwargs["env"]["HG_DEVICE_ID"], "123")
                    self.assertEqual(kwargs["umask"], 0o077)
                    self.assertEqual((root / "request-url.txt").read_text(), "https://reading.snssdk.com/reading/bookapi/detail/v/?book_id=123")
                    self.assertEqual(os.stat(root / "request-url.txt").st_mode & 0o777, 0o600)
                    self.assertFalse((root / "signed-headers.json").exists())
                    (root / "signed-headers.json").write_text('{"X-Sign":"SECRET"}')
                    return subprocess.CompletedProcess(command, 0, b"PRIVATE_SIGNER_LOG", b"")
                config = kwargs["input"].decode()
                self.assertIn('request = "GET"', config)
                self.assertIn('url = "https://reading.snssdk.com/reading/bookapi/detail/v/?book_id=123"', config)
                self.assertIn('header = "X-Sign: SECRET"', config)
                self.assertNotIn("insecure", config)
                self.assertNotIn("location", config)
                self.assertNotIn("data", config)
                self.assertEqual(command, ["curl", "--disable", "--config", "-"])
                return subprocess.CompletedProcess(command, 0, b'{"code":0,"data":{}}\n200', b"")

            with patch.object(probe.subprocess, "run", side_effect=run):
                result = probe.signed_get(root, {"device_id": "123", "install_id": "456"},
                                          "https://reading.snssdk.com/reading/bookapi/detail/v/?book_id=123", None)
            self.assertEqual(result[0], 200)
            self.assertEqual(seen, ["java", "curl"])
            for name, value in originals.items():
                self.assertEqual((root / name).read_bytes(), value)

    def test_signer_failure_never_sends_request_or_leaks_diagnostics(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            with patch.object(probe.subprocess, "run", return_value=subprocess.CompletedProcess(
                ["java"], 1, b"SECRET", b"SECRET"
            )) as run:
                with self.assertRaises(ProbeError) as raised:
                    probe.signed_get(root, {"device_id": "123", "install_id": "456"},
                                     "https://reading.snssdk.com/reading/bookapi/detail/v/?book_id=123", None)
            self.assertEqual(run.call_count, 1)
            self.assertEqual(raised.exception.kind, "signer")
            self.assertNotIn("SECRET", str(raised.exception))
            self.assertEqual(list(root.iterdir()), [])

    def test_transport_failure_suppresses_curl_body_and_restores_files(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "request-url.txt").write_bytes(b"original")

            def run(command, **kwargs):
                if command[0] == "java":
                    (root / "signed-headers.json").write_text('{"X-Sign":"SECRET"}')
                    return subprocess.CompletedProcess(command, 0, b"", b"")
                return subprocess.CompletedProcess(command, 35, b"PRIVATE_RESPONSE", b"SECRET_URL")

            with patch.object(probe.subprocess, "run", side_effect=run):
                with self.assertRaises(ProbeError) as raised:
                    probe.signed_get(root, {"device_id": "123", "install_id": "456"},
                                     "https://reading.snssdk.com/reading/bookapi/detail/v/?book_id=123", None)
            self.assertEqual(raised.exception.kind, "transport")
            self.assertIn("35", str(raised.exception))
            self.assertNotIn("SECRET", str(raised.exception))
            self.assertEqual((root / "request-url.txt").read_bytes(), b"original")
            self.assertEqual([p.name for p in root.iterdir()], ["request-url.txt"])


if __name__ == "__main__":
    unittest.main()
