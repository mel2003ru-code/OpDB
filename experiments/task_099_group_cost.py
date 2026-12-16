"""TASK-099 benchmark: repeated-key Lens group derivation cost.

Measures real TruthStore.apply calls on identical seeded workloads for the
current checkout and a mandatory unchanged baseline checkout. Each revision
runs in its own subprocess so module import caching cannot leak between them.
The baseline SHA is verified and loaded module paths are checked.

Usage:
    python experiments/task_099_group_cost.py --baseline /path/to/base
    python experiments/task_099_group_cost.py --baseline /path/to/base --json out.json
"""
from __future__ import annotations

import argparse
import json
import os
import random
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

BASELINE_SHA = "510845f8254310a462eef6f96845a2b9f581d43c"
BATCHES = 30
OPS_PER_BATCH = 1000
SEED = 20250999
WORKLOADS = ("repeated", "distinct")


def _git_sha(repo: Path) -> str:
    result = subprocess.run(
        ["git", "-C", str(repo), "rev-parse", "HEAD"],
        capture_output=True, text=True, check=True,
    )
    return result.stdout.strip()


def _verify_baseline(repo: Path) -> str:
    if not repo.is_dir():
        raise SystemExit(f"baseline checkout not found: {repo}")
    sha = _git_sha(repo)
    if sha != BASELINE_SHA:
        raise SystemExit(
            f"baseline SHA mismatch: expected {BASELINE_SHA}, got {sha}"
        )
    return sha


def _make_workload(kind: str, batches: int, ops: int, seed: int) -> list[list[tuple]]:
    """Deterministic workload shared by both revisions."""
    rng = random.Random(seed)
    groups = ["alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta"]
    unicode_groups = ["grüppe", "日本語", "ключ", "emoji😀"]
    all_groups = groups + unicode_groups
    result: list[list[tuple]] = []
    if kind == "repeated":
        hot_keys = [
            f"{all_groups[i % len(all_groups)]}/hot/{i:03d}"
            for i in range(40)
        ]
        for b in range(batches):
            batch: list[tuple] = []
            for i in range(ops):
                key = hot_keys[rng.randrange(len(hot_keys))]
                if rng.random() < 0.25:
                    batch.append(("delete", key))
                else:
                    payload = f"v{b}-{i}".encode("utf-8")
                    batch.append(("put", key, payload))
            result.append(batch)
    elif kind == "distinct":
        for b in range(batches):
            batch = []
            for i in range(ops):
                group = all_groups[(b * ops + i) % len(all_groups)]
                key = f"{group}/k/{b:04d}/{i:04d}"
                if rng.random() < 0.25:
                    batch.append(("delete", key))
                else:
                    payload = f"v{b}-{i}".encode("utf-8")
                    batch.append(("put", key, payload))
            result.append(batch)
    else:
        raise ValueError(f"unknown workload: {kind}")
    return result


def _run_worker(repo: Path, kind: str, batches: int, ops: int, seed: int) -> dict:
    """Executed inside a fresh subprocess with repo first on sys.path."""
    repo = repo.resolve()
    sys.path.insert(0, str(repo))
    import opdb  # noqa: F401
    import opdb.core as core
    import opdb.lens as lens

    loaded = {
        "opdb": str(Path(opdb.__file__).resolve()),
        "core": str(Path(core.__file__).resolve()),
        "lens": str(Path(lens.__file__).resolve()),
    }
    for name, path in loaded.items():
        if not path.startswith(str(repo) + os.sep):
            raise SystemExit(
                f"module {name} loaded from unexpected path {path} (repo {repo})"
            )

    workload = _make_workload(kind, batches, ops, seed)
    samples: list[float] = []
    with tempfile.TemporaryDirectory() as tmp:
        db_path = Path(tmp) / "bench.sqlite"
        store = core.TruthStore(db_path, lens=True)
        try:
            for batch in workload:
                started = time.perf_counter_ns()
                store.apply(batch)
                elapsed = time.perf_counter_ns() - started
                samples.append(elapsed / 1e6)
        finally:
            store.close()
    return {"loaded": loaded, "samples_ms": samples}


def _summarize(samples: list[float]) -> dict:
    ordered = sorted(samples)
    n = len(ordered)
    median = statistics.median(ordered)
    q1 = ordered[n // 4]
    q3 = ordered[(3 * n) // 4]
    return {
        "count": n,
        "median_ms": median,
        "min_ms": ordered[0],
        "max_ms": ordered[-1],
        "q1_ms": q1,
        "q3_ms": q3,
        "iqr_ms": q3 - q1,
        "stdev_ms": statistics.stdev(ordered) if n > 1 else 0.0,
        "raw_ms": samples,
    }


def _run_revision(repo: Path, kind: str, batches: int, ops: int, seed: int) -> dict:
    cmd = [
        sys.executable, str(Path(__file__).resolve()),
        "--worker", str(repo), kind, str(batches), str(ops), str(seed),
    ]
    env = dict(os.environ)
    env.pop("PYTHONPATH", None)
    result = subprocess.run(
        cmd, capture_output=True, text=True, check=True, env=env,
    )
    return json.loads(result.stdout)


def _compare(current: Path, baseline: Path, batches: int, ops: int, seed: int) -> dict:
    report: dict = {
        "baseline_sha": BASELINE_SHA,
        "batches": batches,
        "ops_per_batch": ops,
        "seed": seed,
        "workloads": {},
    }
    for kind in WORKLOADS:
        base = _run_revision(baseline, kind, batches, ops, seed)
        cur = _run_revision(current, kind, batches, ops, seed)
        base_summary = _summarize(base["samples_ms"])
        cur_summary = _summarize(cur["samples_ms"])
        base_median = base_summary["median_ms"]
        cur_median = cur_summary["median_ms"]
        speedup = base_median / cur_median if cur_median > 0 else float("inf")
        report["workloads"][kind] = {
            "baseline": base_summary,
            "current": cur_summary,
            "baseline_loaded": base["loaded"],
            "current_loaded": cur["loaded"],
            "speedup_median": speedup,
        }
    return report


def _worker_main(argv: list[str]) -> int:
    repo = Path(argv[0])
    kind = argv[1]
    batches = int(argv[2])
    ops = int(argv[3])
    seed = int(argv[4])
    payload = _run_worker(repo, kind, batches, ops, seed)
    sys.stdout.write(json.dumps(payload))
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", required=False, help="unchanged baseline checkout")
    parser.add_argument("--batches", type=int, default=BATCHES)
    parser.add_argument("--ops", type=int, default=OPS_PER_BATCH)
    parser.add_argument("--seed", type=int, default=SEED)
    parser.add_argument("--json", help="write full report to this path")
    parser.add_argument("--worker", nargs=5, metavar=("REPO", "KIND", "BATCHES", "OPS", "SEED"))
    args = parser.parse_args(argv)

    if args.worker:
        return _worker_main(args.worker)

    if not args.baseline:
        parser.error("--baseline is required for comparison")

    baseline = Path(args.baseline).resolve()
    _verify_baseline(baseline)
    current = Path(__file__).resolve().parents[1]

    report = _compare(current, baseline, args.batches, args.ops, args.seed)
    text = json.dumps(report, indent=2, sort_keys=True)
    if args.json:
        Path(args.json).write_text(text, encoding="utf-8")
    sys.stdout.write(text + "\n")

    for kind, data in report["workloads"].items():
        speedup = data["speedup_median"]
        if speedup > 1.0:
            sys.stderr.write(
                f"{kind}: median speedup {speedup:.3f}x "
                f"(baseline {data['baseline']['median_ms']:.3f} ms, "
                f"current {data['current']['median_ms']:.3f} ms)\n"
            )
        else:
            sys.stderr.write(
                f"{kind}: no gain, negative result "
                f"(speedup {speedup:.3f}x)\n"
            )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
