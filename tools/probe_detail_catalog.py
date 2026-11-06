"""Offline response-envelope validation for the detail/catalog investigation.

Live service probing is intentionally not implemented here. Keep this module
limited to synthetic or otherwise authorized local response data.
"""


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
    import argparse
    import json

    parser = argparse.ArgumentParser(description="Offline detail/catalog contract probe")
    parser.add_argument("--book-id", required=True, help="book identifier for the planned probe")
    parser.parse_args()
    print(json.dumps({
        "status": "not_run",
        "reason": "live service probing is not implemented",
        "detail": "unknown",
        "catalog": "unknown",
    }, separators=(",", ":")))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
