"""Exercise the real publisher up to its first remote write."""
import hashlib
import os
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import Mock, patch

from tools import alpha_release_publish as release


class PublicationSkip(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.policy = self.root / "policy.json"
        self.policy.write_text('{"max_alpha_per_utc_day":1}')
        (self.root / "manifest.json").write_text('{"artifact":"sample.tar.gz","rustc":"1.100.0"}')
        (self.root / "sample.tar.gz").write_bytes(b"fixture")
        (self.root / "qualification.json").write_text("{}")
        self.digest = hashlib.sha256(b"fixture").hexdigest()
        self.sha = "b" * 40
        self.api = Mock()
        self.old = {"tag_name": "v0.1.0-alpha.9", "prerelease": True, "draft": False,
                    "published_at": "2021-01-01T10:00:00Z", "target_commitish": "a" * 40,
                    "assets": [{"name": "opdb-alpha-linux-x86_64-aaaaaaaaaaaa.tar.gz",
                                "digest": "sha256:" + self.digest}]}
        self.api.get.side_effect = lambda path: ([self.old] if "/releases?" in path
                                                 else [{"name": self.old["tag_name"]}])
        self.api.ref_absent.return_value = True
        check = patch.object(release, "assess", return_value={
            "decision": "READY_FOR_PRERELEASE", "archive_sha256": self.digest})
        self.assess = check.start()
        self.addCleanup(check.stop)

    def publish(self):
        return release.publish(self.sha, 123, self.root, self.policy, self.api)

    def test_digest_match_creates_no_tag_or_draft(self):
        result = self.publish()
        self.assertEqual(result["action"], "SKIP_UNCHANGED")
        self.assertFalse(result["published"])
        self.assertNotIn("tag", result)
        self.api.send.assert_not_called()

    def test_different_digest_reaches_draft(self):
        self.old["assets"][0]["digest"] = "sha256:" + "0" * 64
        self.api.send.side_effect = RuntimeError("would create draft")
        with self.assertRaisesRegex(RuntimeError, "would create draft"):
            self.publish()
        self.assertTrue(self.api.send.call_args.args[2]["draft"])

    def test_bad_evidence_does_not_turn_into_a_skip(self):
        for assets in ([], self.old["assets"] * 2, [dict(self.old["assets"][0], digest=None)]):
            self.old["assets"] = assets
            with self.assertRaises(ValueError):
                self.publish()
        self.api.send.assert_not_called()

    def test_reached_limit_skips_only_after_validating_candidate(self):
        self.old["published_at"] = release.datetime.now(release.timezone.utc).isoformat()
        self.assertEqual(self.publish()["action"], "SKIP_DAILY_LIMIT")
        (self.root / "sample.tar.gz").write_bytes(b"modified")
        with self.assertRaisesRegex(ValueError, "archive changed"):
            self.publish()
        self.api.send.assert_not_called()

    def test_no_tag_output_on_skip(self):
        output = self.root / "output"
        with patch.object(release, "ReleaseAPI", return_value=self.api), \
                patch.dict(os.environ, {"GITHUB_OUTPUT": str(output)}), \
                patch("sys.argv", ["publish", "--sha", self.sha, "--run-id", "123",
                                   "--downloaded", str(self.root), "--policy", str(self.policy)]):
            self.assertEqual(release.main(), 0)
            self.assertFalse(output.exists())
            self.assess.return_value = {"decision": "HOLD", "reasons": ["CI failed"]}
            self.assertEqual(release.main(), 2)
        self.api.send.assert_not_called()
