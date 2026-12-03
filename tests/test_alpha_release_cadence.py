"""Release cadence must not block an otherwise eligible new alpha."""
from datetime import datetime, timezone
import unittest

from tools.alpha_release_publish import next_tag


class AlphaCadenceTests(unittest.TestCase):
    def test_new_commit_can_get_another_alpha_within_a_day(self):
        now = datetime(2026, 12, 3, 10, tzinfo=timezone.utc)
        release = {
            "tag_name": "v0.1.0-alpha.2",
            "draft": False,
            "prerelease": True,
            "target_commitish": "a" * 40,
            "published_at": "2026-12-03T09:59:59Z",
        }
        tags = [{"name": release["tag_name"]}]
        self.assertEqual(next_tag([release], tags, "b" * 40, now),
                         ("NEW", "v0.1.0-alpha.3"))

    def test_future_release_timestamp_still_blocks(self):
        now = datetime(2026, 12, 3, 10, tzinfo=timezone.utc)
        release = {
            "tag_name": "v0.1.0-alpha.2",
            "draft": False,
            "prerelease": True,
            "target_commitish": "a" * 40,
            "published_at": "2026-12-03T10:00:01Z",
        }
        tags = [{"name": release["tag_name"]}]
        with self.assertRaises(ValueError):
            next_tag([release], tags, "b" * 40, now)
