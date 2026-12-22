"""Owner decision 2026-12-22: at most one alpha release per UTC day.

New file only (existing tests under tests/ are protected):
- next_tag itself must keep behaving as before (no regression of existing use);
- cadence_hold blocks a second alpha on the same UTC day, allows the first,
  allows the next UTC day, reads the limit from policy, and fails closed on a
  bad policy/list/stamps.
"""
from datetime import datetime, timezone
import unittest

from tools.alpha_release_publish import (
    DEFAULT_MAX_ALPHA_PER_UTC_DAY,
    cadence_hold,
    next_tag,
)


SHA_A = "a" * 40
SHA_B = "b" * 40


def release(tag, published_at, sha=SHA_A):
    return {"tag_name": tag, "draft": False, "prerelease": True,
            "target_commitish": sha, "published_at": published_at}


class AlphaDailyCadenceTests(unittest.TestCase):
    def test_first_alpha_of_the_day_is_not_blocked(self):
        now = datetime(2026, 12, 22, 9, 0, tzinfo=timezone.utc)
        self.assertIsNone(cadence_hold([], now, {"max_alpha_per_utc_day": 1}))
        releases = [release("v0.1.0-alpha.38", "2026-12-21T23:59:59Z")]
        self.assertIsNone(cadence_hold(releases, now, {"max_alpha_per_utc_day": 1}))

    def test_second_alpha_same_utc_day_is_blocked(self):
        now = datetime(2026, 12, 22, 18, 0, tzinfo=timezone.utc)
        releases = [release("v0.1.0-alpha.38", "2026-12-22T00:00:00Z")]
        reason = cadence_hold(releases, now, {"max_alpha_per_utc_day": 1})
        self.assertIsNotNone(reason)
        self.assertIn("cadence", reason)

    def test_next_utc_day_is_allowed_again(self):
        now = datetime(2026, 12, 23, 0, 1, tzinfo=timezone.utc)
        releases = [release("v0.1.0-alpha.38", "2026-12-22T23:59:59Z")]
        self.assertIsNone(cadence_hold(releases, now, {"max_alpha_per_utc_day": 1}))

    def test_missing_policy_key_defaults_to_one_per_day(self):
        now = datetime(2026, 12, 22, 12, 0, tzinfo=timezone.utc)
        releases = [release("v0.1.0-alpha.38", "2026-12-22T06:00:00Z")]
        self.assertEqual(DEFAULT_MAX_ALPHA_PER_UTC_DAY, 1)
        self.assertIsNone(cadence_hold([], now, {"max_alpha_per_utc_day": 1}))
        self.assertIsNotNone(cadence_hold(releases, now, {"max_alpha_per_utc_day": 1}))

    def test_policy_can_raise_the_limit_explicitly(self):
        now = datetime(2026, 12, 22, 12, 0, tzinfo=timezone.utc)
        releases = [release("v0.1.0-alpha.38", "2026-12-22T06:00:00Z")]
        self.assertIsNone(cadence_hold(releases, now, {"max_alpha_per_utc_day": 2}))

    def test_bad_policy_or_listing_fails_closed(self):
        now = datetime(2026, 12, 22, 12, 0, tzinfo=timezone.utc)
        for policy in (None, {"max_alpha_per_utc_day": 0},
                       {"max_alpha_per_utc_day": "1"},
                       {"max_alpha_per_utc_day": True}):
            with self.subTest(policy=policy):
                self.assertIsNotNone(cadence_hold([], now, policy))
        for releases in (None, {}, [None], [{"tag_name": "v0.1.0-alpha.38",
                                             "published_at": "yesterday"}]):
            with self.subTest(releases=releases):
                self.assertIsNotNone(cadence_hold(releases, now, {"max_alpha_per_utc_day": 1}))

    def test_next_tag_baseline_is_unchanged(self):
        now = datetime(2026, 12, 22, 12, 0, tzinfo=timezone.utc)
        releases = [release("v0.1.0-alpha.38", "2026-12-22T06:00:00Z")]
        tags = [{"name": "v0.1.0-alpha.38"}]
        self.assertEqual(next_tag(releases, tags, SHA_B, now),
                         ("NEW", "v0.1.0-alpha.39"))


if __name__ == "__main__":
    unittest.main()
