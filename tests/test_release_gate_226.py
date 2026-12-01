"""Issue #226: Stage-A gate is read-only and always refuses publication."""
import copy
import hashlib
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from tools.release_gate import REQUIRED_CHECKS, REQUIRED_TESTS, evaluate, inspect

SHA = "a" * 40
RUN = "https://github.com/mel2003ru-code/OpDB/actions/runs/123/job/456"


class ReleaseGateTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.report = {
            "schema": 1,
            "candidate_sha": SHA,
            "repository": "mel2003ru-code/OpDB",
            "version": "v0.1.0-alpha.1",
            "ci_checks": [
                {"name": name, "sha": SHA, "conclusion": "success", "run_url": RUN}
                for name in sorted(REQUIRED_CHECKS)
            ],
            "test_artifacts": [],
        }
        for name in sorted(REQUIRED_TESTS):
            path = self.root / (name + ".log")
            data = ("test: " + name + "\n").encode()
            path.write_bytes(data)
            self.report["test_artifacts"].append({
                "name": name, "sha": SHA, "status": "passed",
                "path": path.name, "sha256": hashlib.sha256(data).hexdigest(),
            })

    def verify(self, report=None, checkout_sha=SHA):
        return inspect(SHA, checkout_sha, self.report if report is None else report, self.root)

    def test_complete_shape_is_not_permission_to_release(self):
        self.assertEqual(self.verify(), [])
        outcome = evaluate(SHA, SHA, self.report, self.root)
        self.assertEqual(outcome["preflight"], "PASS")
        self.assertEqual(outcome["decision"], "HOLD")
        self.assertFalse(outcome["publish_authorized"])

    def test_missing_red_or_stale_ci_blocks(self):
        for mutation in ("missing", "failure", "oldsha", "badurl"):
            with self.subTest(mutation=mutation):
                report = copy.deepcopy(self.report)
                entry = report["ci_checks"][0]
                if mutation == "missing":
                    report["ci_checks"].pop(0)
                elif mutation == "failure":
                    entry["conclusion"] = "failure"
                elif mutation == "oldsha":
                    entry["sha"] = "b" * 40
                else:
                    entry["run_url"] = "https://example.com/fake"
                self.assertTrue(self.verify(report))

    def test_missing_failing_or_stale_test_blocks(self):
        for mutation in ("missing", "failed", "oldsha"):
            with self.subTest(mutation=mutation):
                report = copy.deepcopy(self.report)
                entry = report["test_artifacts"][0]
                if mutation == "missing":
                    report["test_artifacts"].pop(0)
                elif mutation == "failed":
                    entry["status"] = "failed"
                else:
                    entry["sha"] = "b" * 40
                self.assertTrue(self.verify(report))

    def test_corrupted_artifact_and_path_escape_block(self):
        report = copy.deepcopy(self.report)
        artifact = self.root / report["test_artifacts"][0]["path"]
        artifact.write_bytes(b"tampered test log")
        self.assertTrue(any("BAD_DIGEST" in reason for reason in self.verify(report)))
        artifact.write_bytes(("test: " + report["test_artifacts"][0]["name"] + "\n").encode())
        report["test_artifacts"][0]["path"] = "../outside.txt"
        self.assertTrue(self.verify(report))
        report["test_artifacts"][0]["path"] = "link.log"
        (self.root / "link.log").symlink_to(artifact)
        self.assertTrue(self.verify(report))

    def test_invalid_version_checkout_and_duplicate_checks_block(self):
        report = copy.deepcopy(self.report)
        report["version"] = "v0.1.0"
        self.assertIn("INVALID_ALPHA_VERSION", self.verify(report))
        self.assertIn("CHECKOUT_SHA_MISMATCH", self.verify(checkout_sha="b" * 40))
        report = copy.deepcopy(self.report)
        report["ci_checks"].append(copy.deepcopy(report["ci_checks"][0]))
        self.assertTrue(any("DUPLICATE" in reason for reason in self.verify(report)))

    def test_empty_and_malformed_evidence_are_hold(self):
        for report in (None, {}, {"schema": 1}, [], {"schema": 999}):
            with self.subTest(report=report):
                result = evaluate(SHA, SHA, report, self.root)
                self.assertEqual(result["decision"], "HOLD")
                self.assertFalse(result["publish_authorized"])
                self.assertEqual(result["preflight"], "FAIL")

    def test_cli_is_always_nonzero_even_for_plausible_evidence(self):
        # Even if the caller points to a real candidate, local JSON cannot
        # attest to trusted GitHub results or grant owner release permission.
        data = self.root / "candidate.json"
        data.write_text(json.dumps(self.report), encoding="utf-8")
        cmd = [sys.executable, "-m", "tools.release_gate",
               "--candidate-sha", SHA, "--evidence", str(data)]
        run = subprocess.run(cmd, capture_output=True, text=True, check=False)
        self.assertEqual(run.returncode, 2)
        result = json.loads(run.stdout)
        self.assertEqual(result["decision"], "HOLD")
        self.assertFalse(result["publish_authorized"])


if __name__ == "__main__":
    unittest.main()
