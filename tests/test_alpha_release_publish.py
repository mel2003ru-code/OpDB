"""Independent negative rules for immutable prerelease-only publisher."""
from datetime import datetime, timezone
import unittest
from tools.alpha_release_publish import next_tag

SHA = "a" * 40
NOW = datetime(2026, 12, 1, tzinfo=timezone.utc)


class AlphaVersionTests(unittest.TestCase):
    def test_first_tag_and_non_overwrite_increment(self):
        self.assertEqual(next_tag([], [], SHA, NOW), ("NEW", "v0.1.0-alpha.1"))
        item = {"tag_name": "v0.1.0-alpha.1", "draft": False, "prerelease": True,
                "target_commitish": "b" * 40, "published_at": "2026-11-29T00:00:00Z"}
        self.assertEqual(next_tag([item], [{"name": "v0.1.0-alpha.1"}], SHA, NOW),
                         ("NEW", "v0.1.0-alpha.2"))

    def test_existing_commit_idempotently_does_not_create_new_tag(self):
        item = {"tag_name": "v0.1.0-alpha.3", "draft": False, "prerelease": True,
                "target_commitish": SHA, "published_at": "2026-12-01T00:00:00Z"}
        self.assertEqual(next_tag([item], [{"name": "v0.1.0-alpha.3"}], SHA, NOW),
                         ("ALREADY_RELEASED", "v0.1.0-alpha.3"))

    def test_draft_stable_or_orphan_tag_blocks(self):
        for releases, tags in [
            ([{"tag_name": "v0.1.0-alpha.1", "draft": True, "prerelease": True}], []),
            ([{"tag_name": "v0.1.0-alpha.1", "draft": False, "prerelease": False}], []),
            ([], [{"name": "v0.1.0-alpha.1"}]),
        ]:
            with self.subTest(releases=releases, tags=tags), self.assertRaises(ValueError):
                next_tag(releases, tags, SHA, NOW)

    def test_rate_limit_and_pagination_fail_closed(self):
        release = {"tag_name": "v0.1.0-alpha.1", "draft": False, "prerelease": True,
                   "target_commitish": "b" * 40, "published_at": "2026-11-30T23:59:59Z"}
        with self.assertRaises(ValueError):
            next_tag([release], [{"name": "v0.1.0-alpha.1"}], SHA, NOW)
        with self.assertRaises(ValueError):
            next_tag([], [{"name": "any"}] * 100, SHA, NOW)

    def test_unknown_release_listing_not_accepted(self):
        for value in (None, {}, "none"):
            with self.assertRaises(ValueError):
                next_tag(value, [], SHA, NOW)


if __name__ == "__main__":
    unittest.main()
