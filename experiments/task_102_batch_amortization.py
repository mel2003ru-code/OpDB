"""TASK-102 experiment: M2 batch commit amortization.

Measures how transaction size (chunk size 100/500/1000) affects the cost of
applying the same 1000 seeded operations to TruthStore with the group Lens
enabled and disabled.

Design notes:
- The unchanged baseline checkout is mandatory for comparison. Its SHA is
  verified and the loaded module paths are checked in each child process.
- Baseline and candidate run in separate processes to avoid import caching.
- Both revisions receive identical seeded workloads.
- Raw timings are recorded; medians and variability are derived from them.
- Hypotheses are explicitly labelled and never presented as measurements.
- Standard library only. No test classes or test methods are defined here.
"""
from __future__ import annotations

import hashlib
import json
import os
import platform
import random
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

BASELINE_SHA = "d19a6043655e946cfe99ddbcc6c8afb47499bd8a"
CANDIDATE_SHA = "d19a6043655e946cfe99ddbcc6c8afb47499bd8a"

CHUNK_SIZES = (100, 500, 1000)
LENS_MODES = (False, True)
ROUNDS = 30
OPS_PER_ROUND = 1000
SEED = 102
VALUE_SIZE = 64

REPO_ROOT = Path(__file__).resolve().parent.parent


def _git(args: list[str], cwd: Path) -> str:
    result = subprocess.run(
        ["git", *args],
        cwd=str(cwd),
        capture_output=True,
        text=True,
        check=True,
    )
    return result.stdout.strip()


def _verify_checkout(path: Path, expected_sha: str) -> str:
    if not path.is_dir():
        raise RuntimeError(f"checkout does not exist: {path}")
    actual = _git(["rev-parse", "HEAD"], path)
    if actual != expected_sha:
        raise RuntimeError(
            f"checkout SHA mismatch at {path}: expected {expected_sha}, got {actual}"
        )
    status = _git(["status", "--porcelain"], path)
    if status:
        raise RuntimeError(
            f"checkout at {path} is not clean; refusing to measure:\n{status}"
        )
    return actual


def _seeded_operations(seed: int, count: int) -> list[tuple]:
    """Deterministic workload with puts, deletes and repeated keys."""
    rng = random.Random(seed)
    keys = [f"g{i % 7}/k{i % 53}" for i in range(97)]
    ops: list[tuple] = []
    for i in range(count):
        key = keys[rng.randrange(len(keys))]
        if i % 11 == 10:
            ops.append(("delete", key))
        else:
            payload = hashlib.sha256(f"{seed}:{i}".encode()).digest()
            value = (payload * ((VALUE_SIZE // len(payload)) + 1))[:VALUE_SIZE]
            ops.append(("put", key, value))
    return ops


def _expected_state(ops: list[tuple]) -> dict[str, bytes]:
    state: dict[str, bytes] = {}
    for op in ops:
        if op[0] == "put":
            state[op[1]] = op[2]
        else:
            state.pop(op[1], None)
    return state


def _chunks(ops: list[tuple], size: int) -> list[list[tuple]]:
    return [ops[i:i + size] for i in range(0, len(ops), size)]


def _run_worker(payload: dict) -> dict:
    """Child-process entry point: import the checkout and time real calls."""
    checkout = Path(payload["checkout"]).resolve()
    expected_sha = payload["expected_sha"]
    actual_sha = _verify_checkout(checkout, expected_sha)

    sys.path.insert(0, str(checkout))
    import opdb  # noqa: E402
    from opdb import TruthStore  # noqa: E402

    loaded = Path(opdb.__file__).resolve()
    if checkout not in loaded.parents:
        raise RuntimeError(
            f"loaded opdb from {loaded}, expected under {checkout}"
        )
    core_loaded = Path(sys.modules["opdb.core"].__file__).resolve()
    if checkout not in core_loaded.parents:
        raise RuntimeError(
            f"loaded opdb.core from {core_loaded}, expected under {checkout}"
        )

    results = []
    for lens in payload["lens_modes"]:
        for chunk_size in payload["chunk_sizes"]:
            samples_ns: list[int] = []
            for round_index in range(payload["rounds"]):
                ops = _seeded_operations(
                    payload["seed"] + round_index, payload["ops_per_round"]
                )
                expected = _expected_state(ops)
                batches = _chunks(ops, chunk_size)
                with tempfile.TemporaryDirectory() as tmp:
                    db_path = Path(tmp) / "task102.sqlite"
                    with TruthStore(db_path, lens=lens) as store:
                        started = time.perf_counter_ns()
                        for batch in batches:
                            store.apply(batch)
                        elapsed = time.perf_counter_ns() - started

                        snapshot = store.snapshot()
                        actual = dict(snapshot.rows)
                        if actual != expected:
                            raise RuntimeError(
                                f"source mismatch lens={lens} chunk={chunk_size} "
                                f"round={round_index}"
                            )
                        if lens:
                            for group in sorted({k.split("/", 1)[0] for k in expected}):
                                stats = store.group_stats(group)
                                want_count = sum(
                                    1 for k in expected if k.split("/", 1)[0] == group
                                )
                                want_bytes = sum(
                                    len(v) for k, v in expected.items()
                                    if k.split("/", 1)[0] == group
                                )
                                if (stats.row_count, stats.value_bytes) != (
                                    want_count, want_bytes
                                ):
                                    raise RuntimeError(
                                        f"lens mismatch group={group} "
                                        f"lens={lens} chunk={chunk_size} "
                                        f"round={round_index}"
                                    )
                samples_ns.append(elapsed)

            results.append({
                "lens": lens,
                "chunk_size": chunk_size,
                "samples_ns": samples_ns,
                "median_ns": statistics.median(samples_ns),
                "min_ns": min(samples_ns),
                "max_ns": max(samples_ns),
                "stdev_ns": (
                    statistics.stdev(samples_ns) if len(samples_ns) > 1 else 0.0
                ),
            })

    return {
        "checkout": str(checkout),
        "sha": actual_sha,
        "loaded_module": str(loaded),
        "loaded_core_module": str(core_loaded),
        "python": sys.version,
        "results": results,
    }


def _spawn(checkout: Path, expected_sha: str) -> dict:
    payload = {
        "checkout": str(checkout),
        "expected_sha": expected_sha,
        "lens_modes": list(LENS_MODES),
        "chunk_sizes": list(CHUNK_SIZES),
        "rounds": ROUNDS,
        "ops_per_round": OPS_PER_ROUND,
        "seed": SEED,
    }
    env = dict(os.environ)
    env["PYTHONPATH"] = str(checkout)
    env["PYTHONDONTWRITEBYTECODE"] = "1"
    proc = subprocess.run(
        [sys.executable, str(Path(__file__).resolve()), "--worker"],
        input=json.dumps(payload),
        capture_output=True,
        text=True,
        env=env,
        cwd=str(checkout),
    )
    if proc.returncode != 0:
        raise RuntimeError(
            f"worker failed for {checkout}:\nSTDOUT:\n{proc.stdout}\n"
            f"STDERR:\n{proc.stderr}"
        )
    return json.loads(proc.stdout)


def _environment() -> dict:
    return {
        "python": sys.version,
        "platform": platform.platform(),
        "machine": platform.machine(),
        "processor": platform.processor(),
        "cpu_count": os.cpu_count(),
        "sqlite_version": __import__("sqlite3").sqlite_version,
    }


def _hypotheses() -> list[dict]:
    return [
        {
            "label": "HYPOTHESIS",
            "statement": (
                "Larger chunk sizes reduce total apply time because fewer "
                "SQLite transactions and fewer commit_seq updates are issued "
                "for the same 1000 operations."
            ),
            "rationale": (
                "Each apply() call performs BEGIN IMMEDIATE, writes, a "
                "commit_seq increment and COMMIT. With synchronous=FULL each "
                "commit forces a durable sync, so commit count is expected to "
                "dominate fixed per-operation work."
            ),
        },
        {
            "label": "HYPOTHESIS",
            "statement": (
                "The Lens-enabled path shows a larger absolute saving from "
                "larger chunks than the Lens-disabled path."
            ),
            "rationale": (
                "The Lens path adds per-batch work (version checks, key length "
                "lookups, group delta tracking, executemany runs) that is "
                "amortized across a batch, so fewer batches should reduce that "
                "overhead more visibly."
            ),
        },
        {
            "label": "HYPOTHESIS",
            "statement": (
                "Median timings for the candidate revision are not slower than "
                "the baseline at the same chunk size and Lens setting."
            ),
            "rationale": (
                "TASK-101 changed the Lens write path to use executemany and "
                "batched key lookups; the intent is to reduce per-operation "
                "Python-to-SQLite calls without changing durability."
            ),
        },
    ]


def _summarize(label: str, data: dict) -> dict:
    return {
        "revision": label,
        "sha": data["sha"],
        "loaded_module": data["loaded_module"],
        "loaded_core_module": data["loaded_core_module"],
        "results": data["results"],
    }


def main(argv: list[str]) -> int:
    if "--worker" in argv:
        payload = json.loads(sys.stdin.read())
        print(json.dumps(_run_worker(payload)))
        return 0

    baseline_dir = Path(
        os.environ.get("OPDB_BASELINE_CHECKOUT", str(REPO_ROOT))
    ).resolve()
    candidate_dir = Path(
        os.environ.get("OPDB_CANDIDATE_CHECKOUT", str(REPO_ROOT))
    ).resolve()

    baseline_sha = _verify_checkout(baseline_dir, BASELINE_SHA)
    candidate_sha = _verify_checkout(candidate_dir, CANDIDATE_SHA)

    baseline = _spawn(baseline_dir, baseline_sha)
    candidate = _spawn(candidate_dir, candidate_sha)

    measurements = {
        "environment": _environment(),
        "config": {
            "rounds": ROUNDS,
            "ops_per_round": OPS_PER_ROUND,
            "chunk_sizes": list(CHUNK_SIZES),
            "lens_modes": list(LENS_MODES),
            "seed": SEED,
            "value_size": VALUE_SIZE,
        },
        "baseline": _summarize("baseline", baseline),
        "candidate": _summarize("candidate", candidate),
    }

    report = {
        "measurements": measurements,
        "hypotheses": _hypotheses(),
    }
    print(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
