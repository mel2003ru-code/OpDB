import json
import pathlib
import re
import subprocess
import sys
import tempfile
import unittest


ROOT = pathlib.Path(__file__).resolve().parents[1]


class RustResearchLatencyRegistrationTests(unittest.TestCase):
    def test_registry_template_and_rendered_fixture_are_consistent(self):
        entries = json.loads((ROOT / "research/hypotheses.json").read_text(encoding="utf-8"))
        rust_entries = [entry for entry in entries if entry.get("engine") == "rust"]
        self.assertTrue(rust_entries)
        for entry in rust_entries:
            self.assertGreaterEqual(entry["ops"], 100)
            self.assertLessEqual(entry["ops"], 200000)
            self.assertGreaterEqual(entry["keys"], 1)
            self.assertLessEqual(entry["keys"], 64)
        item = next(entry for entry in rust_entries if entry["id"] == "R-RUST-05")
        self.assertEqual(item["engine"], "rust")
        template_path = ROOT / item["template"]
        template = template_path.read_text(encoding="utf-8")
        for token in ("__SEED__", "__OPS__", "__KEYS__", "__SHA__"):
            self.assertEqual(template.count(token), 1)

        with tempfile.TemporaryDirectory() as temp_dir:
            output = pathlib.Path(temp_dir) / "rendered.rs"
            subprocess.run(
                [sys.executable, str(ROOT / "research/render_research.py"),
                 str(template_path), str(output), "719", "120", "31", "0" * 40],
                check=True, capture_output=True, text=True,
            )
            fixture = ROOT / "rust/opdb-core/tests/research_r_rust_05.rs"
            self.assertEqual(output.read_text(encoding="utf-8"), fixture.read_text(encoding="utf-8"))

        mapping = (ROOT / "research/RUST_RESEARCH_MAP.md").read_text(encoding="utf-8")
        self.assertRegex(mapping, r"\| R08 tail latency \| PARTIAL \|")
        self.assertIn("R-RUST-05", mapping)


if __name__ == "__main__":
    unittest.main()
