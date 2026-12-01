import json
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]


class RustResearchRegistrationTests(unittest.TestCase):
    def test_btree_hypothesis_is_runnable_and_template_is_well_formed(self):
        registry = json.loads((ROOT / "research/hypotheses.json").read_text(encoding="utf-8"))
        matches = [item for item in registry if item["id"] == "R-RUST-04"]
        self.assertEqual(len(matches), 1)
        item = matches[0]
        self.assertEqual(item["engine"], "rust")
        self.assertEqual(item["test_name"], "research_r_rust_04")
        template_path = ROOT / item["template"]
        self.assertTrue(template_path.is_file())
        template = template_path.read_text(encoding="utf-8")
        for token in ("__SEED__", "__OPS__", "__KEYS__", "__SHA__"):
            self.assertEqual(template.count(token), 1)
        self.assertEqual(template.count("const INJECT_MODEL_FAULT: bool = false;"), 1)

    def test_every_original_track_has_an_explicit_rust_status(self):
        mapping = (ROOT / "research/RUST_RESEARCH_MAP.md").read_text(encoding="utf-8")
        for track in range(1, 11):
            self.assertIn(f"R{track:02d}", mapping)
        self.assertIn("NOT_IMPLEMENTED", mapping)


if __name__ == "__main__":
    unittest.main()
