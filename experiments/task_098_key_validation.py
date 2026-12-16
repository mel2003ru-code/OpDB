"""TASK-098 benchmark: repeated-key batch validation cost.

Measures real _validate_ops calls on identical seeded inputs for distinct and
repeated keys. The unchanged baseline checkout is mandatory for comparison:
its Git HEAD is verified against the expected 40-character commit SHA, loaded
module paths are checked, and baseline and candidate run in separate processes
so import caching cannot leak between revisions. Records raw samples, medians
and variability. Standard library only; never fetches code.
"""
from __future__ import annotations

import argparse
import hashlib
import importlib.util
import json
import os
import random
import statistics
import subprocess
import sys
import time
from pathlib import Path

BATCHES = 30
OPS_PER_BATCH = 1000
DISTINCT_KEYS = 1000
REPEATED_KEYS = 10
VALUE = b"x" * 16

BASELINE_COMMIT_SHA = "e39bcdd40953ec7a04f031ecf3b883cdc3058e0a"
REPO_ROOT = Path(__file__).resolve().parents[1]
DEFAULT_CANDIDATE = REPO_ROOT / "opdb" / "core.py"


def _sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 16), b""):
            digest.update(chunk)
    return digest.hexdigest()


def _git_head(checkout: Path) -> str:
    completed = subprocess.run(
        ["git", "-C", str(checkout), "rev-parse", "HEAD"],
        capture_output=True, text=True, check=False,
    )
    if completed.returncode != 0:
        raise SystemExit(
            f"cannot read Git HEAD for baseline checkout {checkout}: "
            f"{completed.stderr.strip()}"
        )
    head = completed.stdout.strip()
    if len(head) != 40 or any(c not in "0123456789abcdef" for c in head):
        raise SystemExit(
            f"unexpected Git HEAD for baseline checkout {checkout}: {head!r}"
        )
    return head


def _verify_baseline_checkout(checkout: Path, expected_commit: str) -> Path:
    resolved = checkout.resolve()
    if not resolved.is_dir():
        raise SystemExit(
            f"explicit --baseline local checkout is required and missing: {resolved}"
        )
    head = _git_head(resolved)
    if head != expected_commit:
        raise SystemExit(
            f"baseline Git HEAD mismatch for {resolved}: expected "
            f"{expected_commit}, got {head}"
        )
    module_path = resolved / "opdb" / "core.py"
    if not module_path.is_file():
        raise SystemExit(f"baseline module not found: {module_path}")
    return module_path


def _load_module(path: Path, name: str):
    resolved = path.resolve()
    spec = importlib.util.spec_from_file_location(name, str(resolved))
    if spec is None or spec.loader is None:
        raise RuntimeError(f"cannot load module from {resolved}")
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    loaded = getattr(module, "__file__", None)
    if loaded is None or Path(loaded).resolve() != resolved:
        raise RuntimeError(
            f"loaded module path mismatch: expected {resolved}, got {loaded}"
        )
    return module


def _make_batches(seed: int, key_count: int) -> list[list[tuple]]:
    rng = random.Random(seed)
    keys = [f"grp{i % 7}/key-{i:05d}-{rng.randrange(1 << 30):08x}"
            for i in range(key_count)]
    batches = []
    for _ in range(BATCHES):
        ops = []
        for j in range(OPS_PER_BATCH):
            key = keys[rng.randrange(key_count)]
            if j % 5 == 4:
                ops.append(("delete", key))
            else:
                ops.append(("put", key, VALUE))
        batches.append(ops)
    return batches


def _measure(validate, batches: list[list[tuple]]) -> list[int]:
    samples = []
    for ops in batches:
        started = time.perf_counter_ns()
        checked = validate(ops)
        elapsed = time.perf_counter_ns() - started
        if len(checked) != len(ops):
            raise AssertionError("validation dropped operations")
        samples.append(elapsed)
    return samples


def _summary(samples: list[int]) -> dict:
    ordered = sorted(samples)
    median = statistics.median(ordered)
    q1 = ordered[len(ordered) // 4]
    q3 = ordered[(3 * len(ordered)) // 4]
    return {
        "count": len(ordered),
        "min_ns": ordered[0],
        "q1_ns": q1,
        "median_ns": median,
        "q3_ns": q3,
        "max_ns": ordered[-1],
        "iqr_ns": q3 - q1,
        "stdev_ns": statistics.stdev(ordered) if len(ordered) > 1 else 0.0,
        "raw_ns": samples,
    }


def _run(validate, seed: int) -> dict:
    distinct = _make_batches(seed, DISTINCT_KEYS)
    repeated = _make_batches(seed, REPEATED_KEYS)
    return {
        "distinct": _summary(_measure(validate, distinct)),
        "repeated": _summary(_measure(validate, repeated)),
    }


def _worker(module_path: Path, module_name: str, seed: int,
            expected_sha: str | None) -> dict:
    resolved = module_path.resolve()
    if expected_sha is not None:
        actual_sha = _sha256(resolved)
        if actual_sha != expected_sha:
            raise SystemExit(
                f"baseline SHA mismatch for {resolved}: expected {expected_sha}, "
                f"got {actual_sha}"
            )
    module = _load_module(resolved, module_name)
    return {
        "module_path": str(Path(module.__file__).resolve()),
        "sha256": _sha256(resolved),
        "seed": seed,
        "batches": BATCHES,
        "ops_per_batch": OPS_PER_BATCH,
        "result": _run(module._validate_ops, seed),
    }


def _spawn(module_path: Path, module_name: str, seed: int,
           expected_sha: str | None) -> dict:
    command = [
        sys.executable,
        str(Path(__file__).resolve()),
        "--worker",
        "--module", str(module_path.resolve()),
        "--module-name", module_name,
        "--seed", str(seed),
    ]
    if expected_sha is not None:
        command += ["--expected-sha", expected_sha]
    env = dict(os.environ)
    env["PYTHONDONTWRITEBYTECODE"] = "1"
    completed = subprocess.run(
        command, capture_output=True, text=True, check=False, env=env
    )
    if completed.returncode != 0:
        raise SystemExit(
            f"worker failed for {module_path}:\n{completed.stderr.strip()}"
        )
    return json.loads(completed.stdout)


def _print_summary(label: str, payload: dict) -> None:
    for kind in ("distinct", "repeated"):
        s = payload["result"][kind]
        print(f"{label:9s} {kind:8s} median={s['median_ns'] / 1e6:8.3f}ms "
              f"iqr={s['iqr_ns'] / 1e6:7.3f}ms stdev={s['stdev_ns'] / 1e6:7.3f}ms "
              f"min={s['min_ns'] / 1e6:8.3f}ms max={s['max_ns'] / 1e6:8.3f}ms")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path, required=True,
                        help="local path to the unchanged base checkout "
                             "(mandatory; never fetched)")
    parser.add_argument("--baseline-commit", default=BASELINE_COMMIT_SHA,
                        help="expected 40-character Git commit SHA of the "
                             "baseline checkout HEAD")
    parser.add_argument("--candidate", type=Path, default=DEFAULT_CANDIDATE)
    parser.add_argument("--seed", type=int, default=98)
    parser.add_argument("--json", action="store_true")
    parser.add_argument("--worker", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("--module", type=Path, default=None, help=argparse.SUPPRESS)
    parser.add_argument("--module-name", default=None, help=argparse.SUPPRESS)
    parser.add_argument("--expected-sha", default=None, help=argparse.SUPPRESS)
    args = parser.parse_args(argv)

    if args.worker:
        if args.module is None or args.module_name is None:
            parser.error("--worker requires --module and --module-name")
        payload = _worker(args.module, args.module_name, args.seed,
                          args.expected_sha)
        print(json.dumps(payload, sort_keys=True))
        return 0

    expected_commit = args.baseline_commit.strip().lower()
    if len(expected_commit) != 40 or any(
        c not in "0123456789abcdef" for c in expected_commit
    ):
        raise SystemExit(
            f"expected baseline commit must be 40 hexadecimal characters: "
            f"{args.baseline_commit!r}"
        )

    baseline_path = _verify_baseline_checkout(args.baseline, expected_commit)
    candidate_path = args.candidate.resolve()
    if not candidate_path.is_file():
        raise SystemExit(f"candidate module not found: {candidate_path}")
    if baseline_path == candidate_path:
        raise SystemExit(
            "baseline and candidate resolve to the same file; comparison is "
            "meaningless without an unchanged baseline checkout"
        )

    baseline_sha = _sha256(baseline_path)

    baseline = _spawn(baseline_path, "task098_baseline_core", args.seed,
                      baseline_sha)
    candidate = _spawn(candidate_path, "task098_candidate_core", args.seed, None)

    if baseline["module_path"] != str(baseline_path):
        raise SystemExit(
            f"baseline module path mismatch: {baseline['module_path']}"
        )
    if candidate["module_path"] != str(candidate_path):
        raise SystemExit(
            f"candidate module path mismatch: {candidate['module_path']}"
        )

    result = {
        "seed": args.seed,
        "batches": BATCHES,
        "ops_per_batch": OPS_PER_BATCH,
        "baseline_commit": expected_commit,
        "baseline_sha256": baseline["sha256"],
        "candidate_sha256": candidate["sha256"],
        "baseline": baseline["result"],
        "candidate": candidate["result"],
    }

    if args.json:
        print(json.dumps(result, indent=2, sort_keys=True))
    else:
        _print_summary("baseline", baseline)
        _print_summary("candidate", candidate)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
