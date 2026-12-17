"""TASK-100: M2 group cardinality batch costs.

Measures Lens batch maintenance across low and high group cardinality using
the public TruthStore API and temporary local databases. Standard library only.

Run as a script to execute the benchmark; import to use the helpers.
"""
from __future__ import annotations
import argparse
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
REPO_ROOT = Path(__file__).resolve().parent.parent
BASELINE_SHA = "8b22363fa2b6c5930a307902be6d849499bd6a70"
GROUPS = (1, 10, 1000)
BATCHES = 30
OPS_PER_BATCH = 1000
SEED = 100_100
VALUE_BYTES = 16
def _group_key(group_index: int, key_index: int) -> str:
    return f"g{group_index:04d}/k{key_index:06d}"
def _value_for(group_index: int, key_index: int, version: int) -> bytes:
    raw = f"{group_index}:{key_index}:{version}".encode("utf-8")
    if len(raw) >= VALUE_BYTES:
        return raw[:VALUE_BYTES]
    return raw + b"x" * (VALUE_BYTES - len(raw))
def build_workload(groups: int, batches: int = BATCHES,
                   ops_per_batch: int = OPS_PER_BATCH,
                   seed: int = SEED) -> list[list[tuple]]:
    """Deterministic seeded workload: mixed puts/deletes, repeated keys.

    The same seed and shape produce identical operations for both revisions.
    """
    rng = random.Random(seed + groups * 1009 + batches * 31 + ops_per_batch)
    key_space = max(groups * 8, 64)
    batches_out: list[list[tuple]] = []
    version = 0
    for _ in range(batches):
        ops: list[tuple] = []
        for _ in range(ops_per_batch):
            group_index = rng.randrange(groups)
            key_index = rng.randrange(key_space)
            key = _group_key(group_index, key_index)
            version += 1
            if rng.random() < 0.25:
                ops.append(("delete", key))
            else:
                ops.append(("put", key, _value_for(group_index, key_index, version)))
        batches_out.append(ops)
    return batches_out
def oracle_apply(state: dict[str, bytes], ops: list[tuple]) -> None:
    for op in ops:
        if op[0] == "put":
            state[op[1]] = op[2]
        else:
            state.pop(op[1], None)
def oracle_group_stats(state: dict[str, bytes], group: str) -> tuple[int, int]:
    count = 0
    size = 0
    prefix = group + "/"
    for key, value in state.items():
        if key == group or key.startswith(prefix):
            count += 1
            size += len(value)
    return count, size
def _percentile(sorted_values: list[float], fraction: float) -> float:
    if not sorted_values:
        return 0.0
    index = int(round(fraction * (len(sorted_values) - 1)))
    return sorted_values[max(0, min(index, len(sorted_values) - 1))]
def summarize(samples_ns: list[int]) -> dict:
    values = [float(v) for v in samples_ns]
    ordered = sorted(values)
    median = statistics.median(values) if values else 0.0
    mean = statistics.fmean(values) if values else 0.0
    stdev = statistics.stdev(values) if len(values) > 1 else 0.0
    return {
        "count": len(values),
        "raw_ns": [int(v) for v in samples_ns],
        "median_ns": median,
        "mean_ns": mean,
        "stdev_ns": stdev,
        "min_ns": ordered[0] if ordered else 0.0,
        "max_ns": ordered[-1] if ordered else 0.0,
        "p95_ns": _percentile(ordered, 0.95),
        "cv": (stdev / mean) if mean else 0.0,
    }
def environment_info() -> dict:
    return {
        "python": sys.version,
        "platform": platform.platform(),
        "machine": platform.machine(),
        "processor": platform.processor(),
        "cpu_count": os.cpu_count(),
        "sqlite": __import__("sqlite3").sqlite_version,
        "pid": os.getpid(),
    }
def measure_revision(groups: int, lens: bool, batches: int = BATCHES,
                     ops_per_batch: int = OPS_PER_BATCH,
                     seed: int = SEED) -> dict:
    """Measure one (groups, lens) configuration in the current process.

    Returns raw per-batch timings plus aggregate statistics. The caller is
    responsible for running each revision in a separate process.
    """
    from opdb import TruthStore
    workload = build_workload(groups, batches, ops_per_batch, seed)
    state: dict[str, bytes] = {}
    batch_ns: list[int] = []
    read_ns: list[int] = []
    with tempfile.TemporaryDirectory(prefix="opdb_task100_") as tmp:
        db_path = Path(tmp) / "store.sqlite"
        store = TruthStore(db_path, lens=lens)
        try:
            for ops in workload:
                started = time.perf_counter_ns()
                store.apply(ops)
                batch_ns.append(time.perf_counter_ns() - started)
                oracle_apply(state, ops)
                read_started = time.perf_counter_ns()
                for group_index in range(groups):
                    group = f"g{group_index:04d}"
                    stats = store.group_stats(group)
                    expected_count, expected_size = oracle_group_stats(state, group)
                    if (stats.row_count, stats.value_bytes) != (
                        expected_count, expected_size
                    ):
                        raise AssertionError(
                            f"group {group} mismatch: {stats} vs "
                            f"{(expected_count, expected_size)}"
                        )
                read_ns.append(time.perf_counter_ns() - read_started)
        finally:
            store.close()
    return {
        "groups": groups,
        "lens": lens,
        "batches": batches,
        "ops_per_batch": ops_per_batch,
        "seed": seed,
        "apply": summarize(batch_ns),
        "group_reads": summarize(read_ns),
    }
def _git(args: list[str], cwd: Path) -> str:
    result = subprocess.run(
        ["git", *args], cwd=str(cwd), capture_output=True, text=True, check=True
    )
    return result.stdout.strip()
def verify_baseline_checkout(baseline: Path, expected_sha: str = BASELINE_SHA) -> str:
    """Verify the baseline checkout exists and is at the expected commit.

    Raises RuntimeError if the checkout is missing, dirty, or at another SHA.
    """
    baseline = Path(baseline).resolve()
    if not baseline.is_dir():
        raise RuntimeError(f"baseline checkout missing: {baseline}")
    if not (baseline / "opdb" / "__init__.py").is_file():
        raise RuntimeError(f"baseline checkout lacks opdb package: {baseline}")
    actual = _git(["rev-parse", "HEAD"], baseline)
    if actual != expected_sha:
        raise RuntimeError(
            f"baseline SHA mismatch: expected {expected_sha}, got {actual}"
        )
    status = _git(["status", "--porcelain"], baseline)
    if status:
        raise RuntimeError(f"baseline checkout is not clean:\n{status}")
    return actual
def _child_measure(repo: Path, groups: int, lens: bool, batches: int,
                   ops_per_batch: int, seed: int) -> dict:
    """Run measure_revision in a fresh interpreter rooted at `repo`."""
    code = (
        "import json, sys\n"
        f"sys.path.insert(0, {str(repo)!r})\n"
        "import opdb\n"
        "from experiments.task_100_group_cardinality import measure_revision\n"
        "result = measure_revision("
        f"{groups}, {lens!r}, {batches}, {ops_per_batch}, {seed})\n"
        "result['loaded_opdb'] = opdb.__file__\n"
        "print(json.dumps(result))\n"
    )
    env = dict(os.environ)
    env.pop("PYTHONPATH", None)
    proc = subprocess.run(
        [sys.executable, "-c", code],
        cwd=str(repo),
        capture_output=True,
        text=True,
        env=env,
        check=True,
    )
    return json.loads(proc.stdout.strip().splitlines()[-1])
def build_hypotheses(measurements: list[dict]) -> list[dict]:
    """Explicitly labelled, unverified explanations for the measured costs.

    These are hypotheses only; they are never presented as measured results.
    """
    hypotheses = [
        {
            "label": "HYPOTHESIS",
            "id": "H1",
            "statement": (
                "With Lens enabled, per-batch apply cost grows with the number "
                "of distinct groups touched because the Lens path builds a "
                "per-group delta map and updates one aggregate entry per group."
            ),
            "rationale": (
                "The Lens apply path accumulates changes keyed by group and "
                "then advances each touched group aggregate, so more distinct "
                "groups per batch implies more Python dict and aggregate work."
            ),
            "status": "unverified",
        },
        {
            "label": "HYPOTHESIS",
            "id": "H2",
            "statement": (
                "The Lens-off path is largely insensitive to group cardinality "
                "because it writes operations directly without group tracking."
            ),
            "rationale": (
                "Without the Lens, apply executes one SQL statement per "
                "operation and never computes group_of or group deltas, so "
                "group count should not change its cost profile."
            ),
            "status": "unverified",
        },
        {
            "label": "HYPOTHESIS",
            "id": "H3",
            "statement": (
                "Group read cost scales with the number of groups queried per "
                "batch because each group_stats call performs a version check "
                "and a dictionary lookup."
            ),
            "rationale": (
                "The measurement loop reads every group after each batch; "
                "each read validates Lens versions and looks up one group, so "
                "read time should grow roughly linearly with group count."
            ),
            "status": "unverified",
        },
    ]
    return hypotheses
def run_comparison(baseline: Path, current: Path, groups_list=GROUPS,
                   batches: int = BATCHES, ops_per_batch: int = OPS_PER_BATCH,
                   seed: int = SEED) -> dict:
    """Compare baseline and current revisions in separate processes.

    Output separates MEASURED costs from HYPOTHESES.
    """
    baseline = Path(baseline).resolve()
    current = Path(current).resolve()
    baseline_sha = verify_baseline_checkout(baseline)
    results = {
        "baseline_sha": baseline_sha,
        "environment": environment_info(),
        "measurements": [],
        "hypotheses": [],
    }
    for groups in groups_list:
        for lens in (False, True):
            base = _child_measure(baseline, groups, lens, batches, ops_per_batch, seed)
            cur = _child_measure(current, groups, lens, batches, ops_per_batch, seed)
            base_path = Path(base["loaded_opdb"]).resolve()
            cur_path = Path(cur["loaded_opdb"]).resolve()
            if baseline not in base_path.parents:
                raise RuntimeError(
                    f"baseline process loaded opdb from {base_path}, not {baseline}"
                )
            if current not in cur_path.parents:
                raise RuntimeError(
                    f"current process loaded opdb from {cur_path}, not {current}"
                )
            results["measurements"].append({
                "groups": groups,
                "lens": lens,
                "baseline": base,
                "current": cur,
                "baseline_loaded_opdb": str(base_path),
                "current_loaded_opdb": str(cur_path),
            })
    results["hypotheses"] = build_hypotheses(results["measurements"])
    return results
def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", required=True, type=Path,
                        help="path to unchanged baseline checkout")
    parser.add_argument("--current", type=Path, default=REPO_ROOT)
    parser.add_argument("--output", type=Path, default=None)
    args = parser.parse_args(argv)
    report = run_comparison(args.baseline, args.current)
    text = json.dumps(report, indent=2, sort_keys=True)
    if args.output:
        args.output.write_text(text + "\n", encoding="utf-8")
    else:
        print(text)
    return 0
if __name__ == "__main__":
    raise SystemExit(main())
