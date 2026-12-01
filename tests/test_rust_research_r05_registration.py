import json
import pathlib
import subprocess
import sys
import tempfile
import unittest


ROOT = pathlib.Path(__file__).resolve().parents[1]


class RustResearchR05RegistrationTests(unittest.TestCase):
    def test_synthetic_prediction_guard_is_registered_and_renders_exactly(self):
        entries = json.loads((ROOT / "research/hypotheses.json").read_text(encoding="utf-8"))
        item = next(entry for entry in entries if entry["id"] == "R-RUST-11")
        self.assertEqual(item["engine"], "rust")
        self.assertEqual((item["test_name"], item["ops"], item["keys"]),
                         ("research_r_rust_11", 800, 64))
        template_path = ROOT / item["template"]
        template = template_path.read_text(encoding="utf-8")
        for token in ("__SEED__", "__OPS__", "__KEYS__", "__SHA__"):
            self.assertEqual(template.count(token), 1)
        with tempfile.TemporaryDirectory() as temp_dir:
            rendered = pathlib.Path(temp_dir) / "rendered.rs"
            subprocess.run(
                [sys.executable, str(ROOT / "research/render_research.py"), str(template_path),
                 str(rendered), "733", "800", "64", "0" * 40],
                check=True, capture_output=True, text=True,
            )
            fixture = ROOT / "rust/opdb-core/tests/research_r_rust_11.rs"
            self.assertEqual(rendered.read_text(encoding="utf-8"), fixture.read_text(encoding="utf-8"))
        mapping = (ROOT / "research/RUST_RESEARCH_MAP.md").read_text(encoding="utf-8")
        self.assertRegex(mapping, r"\| R05 changing workloads and Reflex \| PARTIAL \|")
        self.assertIn("phase-change prediction guard", mapping)


if __name__ == "__main__":
    unittest.main()
