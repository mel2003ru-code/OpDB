import json
import pathlib
import subprocess
import sys
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]


class RustResearchR03RegistrationTests(unittest.TestCase):
    def test_r03_registry_template_and_fixture(self):
        entries = json.loads((ROOT / "research/hypotheses.json").read_text(encoding="utf-8"))
        item = next(entry for entry in entries if entry["id"] == "R-RUST-08")
        self.assertEqual(item["engine"], "rust")
        self.assertEqual((item["ops"], item["keys"]), (512, 31))
        template_path = ROOT / item["template"]
        template = template_path.read_text(encoding="utf-8")
        for token in ("__SEED__", "__OPS__", "__KEYS__", "__SHA__"):
            self.assertEqual(template.count(token), 1)
        with tempfile.TemporaryDirectory() as temp_dir:
            output = pathlib.Path(temp_dir) / "rendered.rs"
            subprocess.run(
                [sys.executable, str(ROOT / "research/render_research.py"), str(template_path),
                 str(output), "733", "512", "31", "0" * 40],
                check=True, capture_output=True, text=True,
            )
            fixture = ROOT / "rust/opdb-core/tests/research_r_rust_08.rs"
            self.assertEqual(output.read_text(encoding="utf-8"), fixture.read_text(encoding="utf-8"))
        mapping = (ROOT / "research/RUST_RESEARCH_MAP.md").read_text(encoding="utf-8")
        self.assertRegex(mapping, r"\| R03 adaptive indexes and Lens \| PARTIAL \|")
        self.assertIn("update observations", mapping)


if __name__ == "__main__":
    unittest.main()
