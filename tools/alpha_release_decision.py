#!/usr/bin/env python3
"""Stage C1: read-only alpha release readiness, authenticated GH run, never publishes."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tarfile
import urllib.request

from tools.alpha_candidate import verify as verify_archive

REPO = "mel2003ru-code/OpDB"
SHA = re.compile(r"[0-9a-f]{40}\Z")
SCENARIOS = frozenset({"process_kill", "corrupt_crc", "torn_tail", "write_permission"})
JOBS = {
    "dry-run": frozenset({
        "Pin Rust, test Python and Rust, build benchmark-only binary",
        "Build and verify internal candidate archive with SHA256",
        "Prove Stage A gate blocks release",
        "Keep candidate in Actions artifacts only, never Releases",
    }),
    "verify-downloaded-candidate": frozenset({
        "Verify downloaded bytes and exercise CLI with reopen",
        "Save independent failure-probe evidence in Actions only",
    }),
}
POLICY_FIELDS = {
    "schema": 1, "repository": REPO, "channel": "v0.1.0-alpha",
    "engine": "experimental-rust-lsm", "platform": "linux-x86_64",
    "prerelease_only": True, "production_deploy": False,
    "power_loss_qualified": False,
}


def judge(sha, main, run, jobs, policy, approval, blockers, qualification):
    """Pure *negative-first* decision; callers must fetch GitHub data independently."""
    reasons = []
    if not isinstance(sha, str) or not SHA.fullmatch(sha):
        reasons.append("INVALID_SHA")
    if main.get("commit", {}).get("sha") != sha:
        reasons.append("STALE_MAIN_SHA")
    if (run.get("head_sha") != sha or run.get("event") != "push" or
            run.get("head_branch") != "main" or
            run.get("path") != ".github/workflows/alpha-candidate-dry-run.yml" or
            run.get("status") != "completed" or run.get("conclusion") != "success" or
            run.get("repository", {}).get("full_name") != REPO or
            run.get("head_repository", {}).get("full_name") != REPO):
        reasons.append("UNTRUSTED_OR_FAILED_RUN")
    if not isinstance(jobs, list) or len(jobs) >= 100:
        reasons.append("CI_JOBS_UNAVAILABLE")
        jobs = []
    for name, required in JOBS.items():
        matches = [j for j in jobs if j.get("name") == name]
        if len(matches) != 1 or matches[0].get("status") != "completed" or matches[0].get("conclusion") != "success":
            reasons.append("CI_JOB_MISSING_OR_FAILED:" + name)
            continue
        steps = matches[0].get("steps") or []
        if any(len([s for s in steps if s.get("name") == step and
                    s.get("status") == "completed" and s.get("conclusion") == "success"]) != 1
               for step in required):
            reasons.append("CI_STEPS_NOT_ATTESTED:" + name)
    if not isinstance(policy, dict):
        reasons.append("NO_OWNER_POLICY")
        policy = {}
    for key, expected in POLICY_FIELDS.items():
        if type(policy.get(key)) is not type(expected) or policy.get(key) != expected:
            reasons.append("BAD_RELEASE_POLICY:" + key)
    if policy.get("enabled") is not True or policy.get("owner_approved") is not True:
        reasons.append("OWNER_RELEASE_POLICY_HOLD")
    if (not isinstance(policy.get("approval_pr"), int) or
            isinstance(policy.get("approval_pr"), bool) or policy.get("approval_pr") <= 0):
        reasons.append("MISSING_APPROVAL_PR")
    elif (approval.get("number") != policy["approval_pr"] or
          approval.get("merged") is not True or
          not any(label.get("name") == "owner-approved" for label in approval.get("labels", []))):
        reasons.append("APPROVAL_PR_NOT_MERGED_OR_LABELED")
    if not isinstance(blockers, list) or blockers:
        reasons.append("OPEN_OR_UNKNOWN_RELEASE_BLOCKERS")
    if not isinstance(qualification, dict) or qualification.get("schema") != 1:
        reasons.append("NO_VALID_QUALIFICATION")
    else:
        if qualification.get("candidate_sha") != sha:
            reasons.append("QUALIFICATION_SHA_MISMATCH")
        if qualification.get("decision") != "HOLD" or qualification.get("publish_authorized") is not False:
            reasons.append("SPOOFED_QUALIFICATION_AUTHORIZATION")
        scenarios = qualification.get("scenarios")
        if (not isinstance(scenarios, dict) or set(scenarios) != SCENARIOS or
                any(not isinstance(scenarios[name], dict) or scenarios[name].get("passed") is not True
                    for name in SCENARIOS if name in scenarios)):
            reasons.append("FAILED_OR_MISSING_FAILURE_SCENARIOS")
        elif (scenarios["process_kill"].get("signal") != "SIGKILL" or
              scenarios["process_kill"].get("ack_count", 0) < 12 or
              scenarios["process_kill"].get("rows_after_kill", 0) < 12 or
              scenarios["corrupt_crc"].get("wal_crc_bitflip") != "FAIL_CLOSED" or
              scenarios["torn_tail"].get("torn_tail_write") != "REFUSED" or
              scenarios["write_permission"].get("write_permission_denied") is not True):
            reasons.append("WEAK_FAILURE_PROBE_EVIDENCE")
    return reasons


def check_binaries(archive, qualification):
    with tarfile.open(archive, "r:gz") as tar:
        for name, expected in [
            ("bin/alpha_cli", qualification.get("binary_sha256")),
            ("bin/alpha_kill_worker", qualification.get("worker_sha256")),
        ]:
            if not isinstance(expected, str) or not re.fullmatch(r"[0-9a-f]{64}", expected):
                raise ValueError("missing independently qualified binary hash")
            entry = tar.extractfile(name)
            if entry is None or hashlib.sha256(entry.read()).hexdigest() != expected:
                raise ValueError("downloaded binary does not match qualification report")


class Github:
    def __init__(self, token):
        if not token:
            raise ValueError("GitHub read-only API token missing")
        self.token = token

    def get(self, endpoint):
        url = "https://api.github.com" + endpoint
        req = urllib.request.Request(url, headers={
            "Accept": "application/vnd.github+json",
            "Authorization": "Bearer " + self.token,
            "X-GitHub-Api-Version": "2022-11-28",
        })
        with urllib.request.urlopen(req, timeout=20) as response:
            data = response.read(2 * 1024 * 1024 + 1)
        if len(data) > 2 * 1024 * 1024:
            raise ValueError("GitHub API response too large")
        return json.loads(data)


def assess(sha, run_id, directory, policy_path, api):
    if not isinstance(sha, str) or not SHA.fullmatch(sha):
        raise ValueError("bad candidate SHA")
    actual = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()
    if actual != sha:
        raise ValueError("checkout not pinned to candidate SHA")
    directory = directory.resolve(strict=True)
    policy = json.loads(policy_path.read_text(encoding="utf-8"))
    qualification = json.loads((directory / "qualification.json").read_text(encoding="utf-8"))
    manifest = directory / "manifest.json"
    archived = verify_archive(manifest, sha)
    if archived.get("artifact_verified") is not True:
        raise ValueError("candidate archive verification did not pass")
    record = json.loads(manifest.read_text(encoding="utf-8"))
    check_binaries(directory / record["artifact"], qualification)

    run = api.get(f"/repos/{REPO}/actions/runs/{run_id}")
    main = api.get(f"/repos/{REPO}/branches/main")
    jobs = api.get(f"/repos/{REPO}/actions/runs/{run_id}/jobs?per_page=100").get("jobs")
    blockers = api.get(f"/repos/{REPO}/issues?state=open&labels=release-blocker&per_page=100")
    approval = (api.get(f"/repos/{REPO}/pulls/{policy['approval_pr']}")
                if type(policy.get("approval_pr")) is int and policy["approval_pr"] > 0 else {})
    reasons = judge(sha, main, run, jobs, policy, approval, blockers, qualification)
    return {
        "stage": "C1", "candidate_sha": sha, "run_id": run_id,
        "decision": "READY_FOR_PRERELEASE" if not reasons else "HOLD",
        "publish_authorized": False, "reasons": reasons,
        "archive_sha256": record["sha256"],
    }


def main():
    parser = argparse.ArgumentParser(description="Live GitHub alpha gate, never publishes")
    parser.add_argument("--sha", required=True)
    parser.add_argument("--run-id", type=int, required=True)
    parser.add_argument("--downloaded", required=True, type=Path)
    parser.add_argument("--policy", default="docs/release/ALPHA_POLICY.json", type=Path)
    args = parser.parse_args()
    try:
        result = assess(args.sha, args.run_id, args.downloaded, args.policy,
                        Github(os.getenv("GITHUB_TOKEN")))
    except (OSError, ValueError, KeyError, subprocess.SubprocessError, json.JSONDecodeError) as err:
        result = {"stage": "C1", "decision": "HOLD", "publish_authorized": False,
                  "reasons": ["FAILED_TO_CHECK_GITHUB_OR_ARTIFACT:" + str(err)]}
    print(json.dumps(result, sort_keys=True))
    return 0 if result["decision"] == "READY_FOR_PRERELEASE" else 2


if __name__ == "__main__":
    raise SystemExit(main())
