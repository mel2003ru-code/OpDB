#!/usr/bin/env python3
"""Stage-A OpDB alpha release preflight. Read-only; NEVER authorizes publishing.

Evidence JSON is caller supplied, hence NOT an authenticated CI attestation.
A green preflight only validates structure, exact SHA links and local digests.
"""
import argparse
import hashlib
import json
import re
import subprocess
from pathlib import Path

REQUIRED_CHECKS = frozenset({
    "protected-files", "validate-handoff-metadata", "verify-exact-head",
})
REQUIRED_TESTS = frozenset({
    "python-regression", "rust-offline", "independent-oracle",
    "corruption", "crash-kill",
})
SHA = re.compile(r"[0-9a-f]{40}\Z")
DIGEST = re.compile(r"[0-9a-f]{64}\Z")
VERSION = re.compile(r"v0\.1\.0-alpha\.[1-9][0-9]*\Z")
RUN_URL = re.compile(
    r"https://github\.com/mel2003ru-code/OpDB/actions/runs/[1-9][0-9]*"
    r"(?:/job/[1-9][0-9]*)?\Z"
)
MAX_EVIDENCE_BYTES = 16 * 1024 * 1024


def _is_sha(value):
    return isinstance(value, str) and SHA.fullmatch(value) is not None


def _artifact_ok(root, item):
    """Use only canonical ordinary files contained in the evidence directory."""
    if not isinstance(item, dict):
        return False
    name = item.get("path")
    expected = item.get("sha256")
    if not isinstance(name, str) or not name or Path(name).is_absolute():
        return False
    if not isinstance(expected, str) or not DIGEST.fullmatch(expected):
        return False
    if any(part in ("..", "") for part in Path(name).parts):
        return False
    try:
        # Refuse symlink traversal, including symlinks in intermediate directories.
        current = root
        for part in Path(name).parts:
            current = current / part
            if current.is_symlink():
                return False
        path = current.resolve(strict=True)
        if not path.is_relative_to(root) or not path.is_file():
            return False
        if path.stat().st_size > MAX_EVIDENCE_BYTES:
            return False
        digest = hashlib.sha256()
        with path.open("rb") as stream:
            for chunk in iter(lambda: stream.read(1024 * 1024), b""):
                digest.update(chunk)
        return digest.hexdigest() == expected
    except (OSError, RuntimeError, ValueError):
        return False


def inspect(candidate_sha, checkout_sha, evidence, evidence_dir):
    """Return deficiencies only; NO return value can authorize a release."""
    failures = []
    if not _is_sha(candidate_sha):
        failures.append("BAD_CANDIDATE_SHA")
    if not _is_sha(checkout_sha) or checkout_sha != candidate_sha:
        failures.append("CHECKOUT_SHA_MISMATCH")
    if not isinstance(evidence, dict) or evidence.get("schema") != 1:
        return failures + ["EVIDENCE_SCHEMA_MISSING"]

    if evidence.get("candidate_sha") != candidate_sha:
        failures.append("EVIDENCE_SHA_MISMATCH")
    if not isinstance(evidence.get("version"), str) or not VERSION.fullmatch(evidence["version"]):
        failures.append("INVALID_ALPHA_VERSION")
    if evidence.get("repository") != "mel2003ru-code/OpDB":
        failures.append("REPOSITORY_MISMATCH")

    checks = evidence.get("ci_checks")
    by_name = {}
    if isinstance(checks, list):
        for check in checks:
            if not isinstance(check, dict) or not isinstance(check.get("name"), str):
                failures.append("INVALID_CI_CHECK")
                continue
            name = check["name"]
            if name in by_name:
                failures.append("DUPLICATE_CI_CHECK:" + name)
            by_name[name] = check
    else:
        failures.append("CI_CHECKS_MISSING")
    for name in sorted(REQUIRED_CHECKS):
        entry = by_name.get(name)
        if entry is None:
            failures.append("CI_CHECK_MISSING:" + name)
        elif (entry.get("sha") != candidate_sha
              or entry.get("conclusion") != "success"
              or not isinstance(entry.get("run_url"), str)
              or not RUN_URL.fullmatch(entry["run_url"])):
            failures.append("CI_CHECK_NOT_PINNED_OR_GREEN:" + name)

    tests = evidence.get("test_artifacts")
    by_test = {}
    if isinstance(tests, list):
        for test in tests:
            if not isinstance(test, dict) or not isinstance(test.get("name"), str):
                failures.append("INVALID_TEST")
                continue
            name = test["name"]
            if name in by_test:
                failures.append("DUPLICATE_TEST:" + name)
            by_test[name] = test
    else:
        failures.append("TEST_ARTIFACTS_MISSING")
    for name in sorted(REQUIRED_TESTS):
        test = by_test.get(name)
        if test is None:
            failures.append("TEST_MISSING:" + name)
        elif test.get("sha") != candidate_sha or test.get("status") != "passed":
            failures.append("TEST_NOT_PINNED_OR_PASSED:" + name)
        elif not _artifact_ok(evidence_dir, test):
            failures.append("TEST_ARTIFACT_BAD_DIGEST:" + name)

    return failures


def evaluate(candidate_sha, checkout_sha, evidence, evidence_dir):
    failures = inspect(candidate_sha, checkout_sha, evidence, evidence_dir.resolve())
    return {
        "stage": "A",
        "preflight": "PASS" if not failures else "FAIL",
        "decision": "HOLD",
        "publish_authorized": False,
        "reasons": failures + ["STAGE_A_HAS_NO_TRUSTED_ATTESTATION_OR_OWNER_RELEASE_POLICY"],
    }


def main(argv=None):
    parser = argparse.ArgumentParser(description="Read-only OpDB prerelease HOLD gate")
    parser.add_argument("--candidate-sha", required=True, help="40-hex exact candidate commit")
    parser.add_argument("--evidence", required=True, type=Path, help="JSON evidence report")
    args = parser.parse_args(argv)
    try:
        checkout_sha = subprocess.check_output(
            ["git", "rev-parse", "--verify", "HEAD"], text=True, stderr=subprocess.DEVNULL
        ).strip()
    except (OSError, subprocess.CalledProcessError):
        checkout_sha = None
    try:
        if args.evidence.stat().st_size > MAX_EVIDENCE_BYTES:
            raise ValueError("evidence too large")
        evidence = json.loads(args.evidence.read_text(encoding="utf-8"))
    except (OSError, ValueError, UnicodeError):
        evidence = None
    result = evaluate(args.candidate_sha, checkout_sha, evidence, args.evidence.parent)
    print(json.dumps(result, sort_keys=True))
    # No successful exit is possible in Stage A, even with synthetic green evidence.
    return 2


if __name__ == "__main__":
    raise SystemExit(main())
