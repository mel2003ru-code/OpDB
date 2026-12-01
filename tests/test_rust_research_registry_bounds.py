import json
import pathlib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]


class RustResearchRegistryBoundsTests(unittest.TestCase):
    def test_registered_rust_hypotheses_fit_controller_limits(self):
        entries = json.loads((ROOT / "research/hypotheses.json").read_text(encoding="utf-8"))
        rust_entries = [entry for entry in entries if entry.get("engine") == "rust"]
        self.assertTrue(rust_entries)
        for entry in rust_entries:
            with self.subTest(hypothesis=entry["id"]):
                self.assertGreaterEqual(entry["ops"], 100)
                self.assertLessEqual(entry["ops"], 200000)
                self.assertGreaterEqual(entry["keys"], 1)
                self.assertLessEqual(entry["keys"], 64)


if __name__ == "__main__":
    unittest.main()
