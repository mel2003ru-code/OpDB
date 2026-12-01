"""Independent negative authorization tests: forged reports never authorize alpha."""
import copy
import unittest
from tools.alpha_release_decision import judge, JOBS, REPO, POLICY_FIELDS

SHA = "a" * 40


def valid():
    run = {"head_sha": SHA, "event": "push", "head_branch": "main",
           "path": ".github/workflows/alpha-candidate-dry-run.yml",
           "status": "completed", "conclusion": "success",
           "repository": {"full_name": REPO}, "head_repository": {"full_name": REPO}}
    jobs = [{"name": name, "status": "completed", "conclusion": "success",
             "steps": [{"name": step, "status": "completed", "conclusion": "success"}
                       for step in required]} for name, required in JOBS.items()]
    policy = dict(POLICY_FIELDS, enabled=True, owner_approved=True, approval_pr=233)
    approval = {"number": 233, "merged": True, "labels": [{"name": "owner-approved"}]}
    qualification = {"schema": 1, "candidate_sha": SHA,
                     "decision": "HOLD", "publish_authorized": False,
                     "scenarios": {
                         "process_kill": {"passed": True, "signal": "SIGKILL",
                                          "ack_count": 12, "rows_after_kill": 12},
                         "corrupt_crc": {"passed": True, "wal_crc_bitflip": "FAIL_CLOSED"},
                         "torn_tail": {"passed": True, "torn_tail_write": "REFUSED"},
                         "write_permission": {"passed": True, "write_permission_denied": True},
                     }}
    return [SHA, {"commit": {"sha": SHA}}, run, jobs, policy, approval, [], qualification]


class AlphaReleasePolicyTests(unittest.TestCase):
    def test_exact_live_evidence_is_only_ready_not_publication(self):
        self.assertEqual(judge(*valid()), [])

    def test_stale_main_and_pr_origin_not_allowed(self):
        for index, key, value in [(1, "commit", {"sha": "b" * 40}),
                                  (2, "event", "pull_request"),
                                  (2, "head_branch", "feature"),
                                  (2, "conclusion", "failure"),
                                  (2, "head_sha", "b" * 40)]:
            parts = valid()
            parts[index][key] = value
            with self.subTest(key=key, value=value):
                self.assertTrue(judge(*parts))

    def test_missing_red_and_skipped_ci_steps_hold(self):
        for mutation in ["remove_job", "red_job", "skipped_step"]:
            parts = valid()
            if mutation == "remove_job":
                parts[3].pop()
            elif mutation == "red_job":
                parts[3][0]["conclusion"] = "failure"
            else:
                parts[3][1]["steps"][0]["conclusion"] = "skipped"
            with self.subTest(mutation=mutation):
                self.assertTrue(judge(*parts))

    def test_forged_approval_or_policy_changes_hold(self):
        for mutation in ["unapproved", "disabled", "missing_label",
                         "draft_approval", "unsafe_deploy", "unsigned_pr"]:
            parts = valid()
            if mutation == "unapproved":
                parts[4]["owner_approved"] = False
            elif mutation == "disabled":
                parts[4]["enabled"] = False
            elif mutation == "missing_label":
                parts[5]["labels"] = []
            elif mutation == "draft_approval":
                parts[5]["merged"] = False
            elif mutation == "unsafe_deploy":
                parts[4]["production_deploy"] = True
            else:
                parts[4]["approval_pr"] = 0
            with self.subTest(mutation=mutation):
                self.assertTrue(judge(*parts))

    def test_corruption_and_missing_failure_proofs_hold(self):
        for mutation in ["missing", "no_ack", "wrong_hash", "spoof_publish"]:
            parts = valid()
            report = parts[7]
            if mutation == "missing":
                del report["scenarios"]["corrupt_crc"]
            elif mutation == "no_ack":
                report["scenarios"]["process_kill"]["ack_count"] = 0
            elif mutation == "wrong_hash":
                report["candidate_sha"] = "b" * 40
            else:
                report["publish_authorized"] = True
            with self.subTest(mutation=mutation):
                self.assertTrue(judge(*parts))

    def test_blocking_issue_or_missing_list_hold(self):
        for blockers in [[{"number": 900, "title": "data loss"}], None]:
            parts = valid()
            parts[6] = blockers
            self.assertTrue(judge(*parts))


if __name__ == "__main__":
    unittest.main()
