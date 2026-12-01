import json
import pathlib
import subprocess
import sys
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]


class RustResearchR04RegistrationTests(unittest.TestCase):
    def test_r04_registry_template_fixture_and_mapping(self):
        entries = json.loads((ROOT / "research/hypotheses.json").read_text(encoding="utf-8"))
        item = next(entry for entry in entries if entry["id"] == "R-RUST-10")
        self.assertEqual(item["engine"], "rust")
        self.assertEqual((item["ops"], item["keys"]), (1500, 2048))
        template_path = ROOT / item["template"]
        template = template_path.read_text(encoding="utf-8")
        for token in ("__SEED__", "__OPS__", "__KEYS__", "__SHA__"):
            self.assertEqual(template.count(token), 1)
        with tempfile.TemporaryDirectory() as temp_dir:
            output = pathlib.Path(temp_dir) / "rendered.rs"
            subprocess.run(
                [sys.executable, str(ROOT / "research/render_research.py"), str(template_path),
                 str(output), "733", "1500", "2048", "0" * 40],
                check=True, capture_output=True, text=True,
            )
            fixture = ROOT / "rust/opdb-core/tests/research_r_rust_10.rs"
            self.assertEqual(output.read_text(encoding="utf-8"), fixture.read_text(encoding="utf-8"))
        mapping = (ROOT / "research/RUST_RESEARCH_MAP.md").read_text(encoding="utf-8")
        self.assertRegex(mapping, r"\| R04 RAM, cache and eviction \| PARTIAL \|")
        self.assertIn("test-only FIFO/LRU", mapping)


if __name__ == "__main__":
    unittest.main()
