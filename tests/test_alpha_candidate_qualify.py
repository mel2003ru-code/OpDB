"""Independent model and negative controls for bounded downloaded-CLI qualification."""
import unittest
from tools.alpha_candidate_qualify import (
    _hex_id, _hex_value, validate_acknowledged, qualify,
)


class QualificationModelTests(unittest.TestCase):
    def test_confirmed_keys_survive_in_independent_scan_model(self):
        actual = "".join(
            f"ENTRY {_hex_id(i)} {_hex_value(i)}\n" for i in range(5)
        ) + "END\n"
        self.assertEqual(validate_acknowledged(actual, range(3)), 5)

    def test_missing_acknowledged_write_fails_closed(self):
        actual = f"ENTRY {_hex_id(0)} {_hex_value(0)}\nEND\n"
        with self.assertRaises(ValueError):
            validate_acknowledged(actual, [0, 1])

    def test_stale_value_reordered_partial_and_duplicate_fail(self):
        a = _hex_id(0)
        b = _hex_value(0)
        for actual in [
            f"ENTRY {a} deadbeef\nEND\n",
            f"ENTRY {a} {b}\n",
            f"ENTRY {a} {b}\nENTRY {a} {b}\nEND\n",
            f"ENTRY {a} {b}\nENTRY wrong\nEND\n",
        ]:
            with self.subTest(actual=actual):
                with self.assertRaises(ValueError):
                    validate_acknowledged(actual, [0])

    def test_missing_binary_and_invalid_sha_refused(self):
        from pathlib import Path
        import tempfile
        with tempfile.TemporaryDirectory() as root:
            path = Path(root)
            with self.assertRaises(ValueError):
                qualify(path / "missing", path / "missing2", path / "scratch", "X" * 40)


if __name__ == "__main__":
    unittest.main()
