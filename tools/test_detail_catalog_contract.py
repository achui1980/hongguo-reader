import unittest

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
        for value in ({"data": {}}, {"code": 0}):
            with self.subTest(value=value):
                with self.assertRaises(ProbeError) as raised:
                    validate_envelope(value)
                self.assertEqual(raised.exception.kind, "shape")


if __name__ == "__main__":
    unittest.main()
