"""Benchmark harness correctness, not a performance result."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from experiments.bench import lsm_compare


class LsmCompareTests(unittest.TestCase):
    def test_sqlite_reopen_with_exact_rows(self):
        rows = [("a", b"\x00"), ("b", b""), ("a", b"\xff")]
        with tempfile.TemporaryDirectory() as tmp:
            result = lsm_compare.sqlite_one(Path(tmp) / "db", rows, 2)
        self.assertIs(result["verified"], True)
        self.assertEqual(result["sync"], "FULL")
        self.assertEqual(result["journal_mode"], "WAL")
        self.assertGreaterEqual(result["insert_ms"], 0)

    def test_rust_metadata_fail_closed(self):
        rows = [("a", b"v")]
        good = dict(engine="opdb-lsm", rows=1, distinct_keys=1, batch=1,
                    sync="every_batch", verified=True, insert_ms=1.0, close_ms=0.1)
        def run(result):
            with patch.object(lsm_compare, "command", return_value=json.dumps(result)):
                return lsm_compare.rust_one("binary", "input", "db", rows, 1)
        self.assertEqual(run(good), good)
        for field, value in [("rows", 0), ("distinct_keys", 2), ("batch", 2),
                             ("sync", "never"), ("verified", False),
                             ("insert_ms", float("nan")), ("close_ms", -1),
                             ("insert_ms", True), ("close_ms", None)]:
            with self.subTest(field=field, value=value):
                with self.assertRaises(RuntimeError):
                    run(dict(good, **{field: value}))


if __name__ == "__main__":
    unittest.main()
