"""TASK-101: M2 mixed batch write cost.

Measures the effect of alternating puts and deletes on batch write cost
compared with contiguous runs of the same operations, using deterministic
equivalent workloads of 1000 operations.

This module is an experiment harness only. It never modifies engine behavior,
storage or public contracts, and it uses only temporary local databases.

Run as a script to collect measurements:

    python experiments/task_101_mixed_batch.py --baseline /path/to/baseline/checkout

The baseline checkout is mandatory for comparison. Its git SHA is verified and
the loaded module paths of both revisions are recorded. Each revision is
measured in a separate subprocess so import caching cannot leak between them.
"""
from __future__ import annotations
import argparse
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
# ---------------------------------------------------------------------------
# Workload definition (deterministic, seeded, identical for both revisions)
# ---------------------------------------------------------------------------
OPERATIONS_PER_WORKLOAD = 1000
DEFAULT_BATCHES = 30
DEFAULT_SEED = 101
DEFAULT_VALUE_BYTES = 64
KEY_SPACE = 200
GROUP_COUNT = 8
ORDERINGS = ("contiguous", "mixed")
LENS_MODES = ("source_only", "lens")
def _key_for(index: int) -> str:
    group = index % GROUP_COUNT
    return f"g{group}/k{index:04d}"
def _value_for(index: int, size: int) -> bytes:
    seed = hashlib.sha256(f"task101-value-{index}".encode("utf-8")).digest()
    if size <= len(seed):
        return seed[:size]
    out = bytearray()
    counter = 0
    while len(out) < size:
        out.extend(hashlib.sha256(seed + counter.to_bytes(4, "big")).digest())
        counter += 1
    return bytes(out[:size])
def build_workload(ordering: str, seed: int = DEFAULT_SEED,
                   count: int = OPERATIONS_PER_WORKLOAD,
                   value_bytes: int = DEFAULT_VALUE_BYTES) -> list[tuple]:
    """Build a deterministic list of 1000 put/delete operations.

    Both orderings contain exactly the same multiset of operations (same keys,
    same values, same put/delete counts); only the order differs.

    - "contiguous": all puts first, then all deletes.
    - "mixed": puts and deletes alternate.
    """
    if ordering not in ORDERINGS:
        raise ValueError(f"unknown ordering: {ordering!r}")
    rng = random.Random(seed)
    half = count // 2
    puts = []
    deletes = []
    for i in range(half):
        key_index = rng.randrange(KEY_SPACE)
        key = _key_for(key_index)
        puts.append(("put", key, _value_for(i, value_bytes)))
    for i in range(count - half):
        key_index = rng.randrange(KEY_SPACE)
        key = _key_for(key_index)
        deletes.append(("delete", key))
    if ordering == "contiguous":
        return puts + deletes
    # mixed: interleave puts and deletes, preserving each list's internal order
    mixed = []
    pi = di = 0
    take_put = True
    while pi < len(puts) or di < len(deletes):
        if take_put and pi < len(puts):
            mixed.append(puts[pi])
            pi += 1
        elif di < len(deletes):
            mixed.append(deletes[di])
            di += 1
        elif pi < len(puts):
            mixed.append(puts[pi])
            pi += 1
        take_put = not take_put
    return mixed
def split_batches(operations: list[tuple], batches: int) -> list[list[tuple]]:
    """Split operations into `batches` contiguous chunks of near-equal size."""
    if batches < 1:
        raise ValueError("batches must be >= 1")
    n = len(operations)
    base, extra = divmod(n, batches)
    out = []
    start = 0
    for i in range(batches):
        size = base + (1 if i < extra else 0)
        out.append(operations[start:start + size])
        start += size
    return out
# ---------------------------------------------------------------------------
# Independent expected-state recomputation (no engine helpers)
# ---------------------------------------------------------------------------
def expected_state(operations: list[tuple]) -> dict[str, bytes]:
    """Plain dict model of the final state after applying operations in order."""
    state: dict[str, bytes] = {}
    for op in operations:
        if op[0] == "put":
            state[op[1]] = op[2]
        elif op[0] == "delete":
            state.pop(op[1], None)
        else:
            raise ValueError(f"unknown operation: {op!r}")
    return state
def expected_group_stats(state: dict[str, bytes]) -> dict[str, tuple[int, int]]:
    """Independent group aggregation: group is the text before the first '/'."""
    counts: dict[str, list[int]] = {}
    for key, value in state.items():
        group = key.split("/", 1)[0]
        pair = counts.setdefault(group, [0, 0])
        pair[0] += 1
        pair[1] += len(value)
    return {name: (pair[0], pair[1]) for name, pair in counts.items()}
# ---------------------------------------------------------------------------
# Measurement of one revision (runs inside a subprocess)
# ---------------------------------------------------------------------------
def _load_store_class(repo_root: str):
    """Import TruthStore from a specific checkout, bypassing import caches."""
    root = str(Path(repo_root).resolve())
    for name in list(sys.modules):
        if name == "opdb" or name.startswith("opdb."):
            del sys.modules[name]
    sys.path.insert(0, root)
    try:
        import opdb  # noqa: F401
        from opdb import TruthStore
    finally:
        try:
            sys.path.remove(root)
        except ValueError:
            pass
    return TruthStore, opdb
def _module_paths(opdb_module) -> dict[str, str]:
    paths = {}
    for name, mod in sorted(sys.modules.items()):
        if name == "opdb" or name.startswith("opdb."):
            paths[name] = getattr(mod, "__file__", None) or "<unknown>"
    return paths
def measure_revision(repo_root: str, batches: int, seed: int,
                     repeats: int) -> dict:
    """Measure one revision. Returns raw samples and verification results."""
    TruthStore, opdb_module = _load_store_class(repo_root)
    paths = _module_paths(opdb_module)
    results = {
        "repo_root": str(Path(repo_root).resolve()),
        "module_paths": paths,
        "workloads": {},
    }
    for ordering in ORDERINGS:
        operations = build_workload(ordering, seed=seed)
        expected = expected_state(operations)
        expected_groups = expected_group_stats(expected)
        chunks = split_batches(operations, batches)
        for lens_mode in LENS_MODES:
            use_lens = lens_mode == "lens"
            samples_ns: list[int] = []
            verified = True
            verify_detail = ""
            for _ in range(repeats):
                with tempfile.TemporaryDirectory(prefix="opdb-task101-") as tmp:
                    db_path = os.path.join(tmp, "store.sqlite")
                    store = TruthStore(db_path, lens=use_lens)
                    try:
                        started = time.perf_counter_ns()
                        for chunk in chunks:
                            store.apply(chunk)
                        elapsed = time.perf_counter_ns() - started
                        samples_ns.append(elapsed)
                        # Verify Source rows against the independent model.
                        snapshot = store.snapshot()
                        actual = {k: v for k, v in snapshot.rows}
                        if actual != expected:
                            verified = False
                            verify_detail = "source mismatch"
                        if snapshot.row_count != len(expected):
                            verified = False
                            verify_detail = "row_count mismatch"
                        # Verify group stats against the independent model.
                        for group, (count, size) in expected_groups.items():
                            stats = store.group_stats(group)
                            if (stats.row_count, stats.value_bytes) != (count, size):
                                verified = False
                                verify_detail = f"group mismatch for {group}"
                        # A group with no rows must report zero.
                        empty_stats = store.group_stats("no-such-group")
                        if (empty_stats.row_count, empty_stats.value_bytes) != (0, 0):
                            verified = False
                            verify_detail = "empty group mismatch"
                    finally:
                        store.close()
            samples_ns.sort()
            results["workloads"][f"{ordering}/{lens_mode}"] = {
                "ordering": ordering,
                "lens_mode": lens_mode,
                "operations": len(operations),
                "batches": batches,
                "repeats": repeats,
                "samples_ns": samples_ns,
                "median_ns": statistics.median(samples_ns),
                "min_ns": samples_ns[0],
                "max_ns": samples_ns[-1],
                "stdev_ns": statistics.stdev(samples_ns) if len(samples_ns) > 1 else 0.0,
                "verified": verified,
                "verify_detail": verify_detail,
            }
    return results
# ---------------------------------------------------------------------------
# Baseline checkout verification
# ---------------------------------------------------------------------------
def git_sha(repo_root: str) -> str:
    proc = subprocess.run(
        ["git", "-C", repo_root, "rev-parse", "HEAD"],
        capture_output=True, text=True, check=True,
    )
    return proc.stdout.strip()
def verify_baseline(baseline_root: str, expected_sha: str) -> str:
    root = Path(baseline_root).resolve()
    if not root.is_dir():
        raise SystemExit(f"baseline checkout not found: {root}")
    if not (root / "opdb" / "__init__.py").is_file():
        raise SystemExit(f"baseline checkout has no opdb package: {root}")
    actual = git_sha(str(root))
    if actual != expected_sha:
        raise SystemExit(
            f"baseline SHA mismatch: expected {expected_sha}, got {actual}"
        )
    return actual
# ---------------------------------------------------------------------------
# Subprocess orchestration
# ---------------------------------------------------------------------------
def _run_measure_subprocess(repo_root: str, batches: int, seed: int,
                            repeats: int) -> dict:
    cmd = [
        sys.executable, str(Path(__file__).resolve()),
        "--measure-only",
        "--repo-root", repo_root,
        "--batches", str(batches),
        "--seed", str(seed),
        "--repeats", str(repeats),
    ]
    proc = subprocess.run(cmd, capture_output=True, text=True)
    if proc.returncode != 0:
        raise SystemExit(
            f"measurement subprocess failed for {repo_root}:\n{proc.stderr}"
        )
    return json.loads(proc.stdout)
def environment_info() -> dict:
    return {
        "python": sys.version,
        "platform": platform.platform(),
        "machine": platform.machine(),
        "processor": platform.processor(),
        "cpu_count": os.cpu_count(),
    }
def run_experiment(baseline_root: str, expected_sha: str, batches: int,
                   seed: int, repeats: int) -> dict:
    verified_sha = verify_baseline(baseline_root, expected_sha)
    current_root = str(Path(__file__).resolve().parent.parent)
    baseline = _run_measure_subprocess(baseline_root, batches, seed, repeats)
    current = _run_measure_subprocess(current_root, batches, seed, repeats)
    # Verify loaded module paths point at the intended checkouts.
    baseline_prefix = str(Path(baseline_root).resolve())
    current_prefix = str(Path(current_root).resolve())
    for name, path in baseline["module_paths"].items():
        if not path.startswith(baseline_prefix):
            raise SystemExit(
                f"baseline module {name} loaded from unexpected path: {path}"
            )
    for name, path in current["module_paths"].items():
        if not path.startswith(current_prefix):
            raise SystemExit(
                f"current module {name} loaded from unexpected path: {path}"
            )
    measurements = {
        "baseline": baseline,
        "current": current,
    }
    hypotheses = [
        {
            "id": "H1",
            "statement": (
                "Alternating puts and deletes in a batch will cost more than "
                "contiguous runs of the same operations, because the Lens "
                "write path splits SQL writes into more executemany runs and "
                "the Source path issues more distinct statements."
            ),
            "rationale": (
                "The engine groups contiguous same-kind operations into "
                "executemany runs; alternating operations produce up to one "
                "run per operation, increasing Python-to-SQLite call overhead."
            ),
            "status": "hypothesis_not_measured",
        },
        {
            "id": "H2",
            "statement": (
                "The Lens mode will show a larger ordering difference than "
                "source-only mode, because the Lens path performs per-key "
                "length lookups and group delta bookkeeping in addition to "
                "the SQL writes."
            ),
            "rationale": (
                "Lens tracking adds Python-side work proportional to the "
                "number of operations and distinct keys, which is identical "
                "across orderings, but the write-run splitting differs."
            ),
            "status": "hypothesis_not_measured",
        },
        {
            "id": "H3",
            "statement": (
                "Any measured ordering difference will be small relative to "
                "run-to-run variability on a local filesystem with "
                "synchronous=FULL."
            ),
            "rationale": (
                "Each batch commits with synchronous=FULL, so fsync latency "
                "may dominate and mask per-operation Python overhead."
            ),
            "status": "hypothesis_not_measured",
        },
    ]
    return {
        "task": "TASK-101",
        "baseline_sha": verified_sha,
        "environment": environment_info(),
        "parameters": {
            "operations_per_workload": OPERATIONS_PER_WORKLOAD,
            "batches": batches,
            "seed": seed,
            "repeats": repeats,
            "orderings": list(ORDERINGS),
            "lens_modes": list(LENS_MODES),
        },
        "measurements": measurements,
        "hypotheses": hypotheses,
    }
def _print_summary(report: dict) -> None:
    print(f"TASK-101 baseline SHA: {report['baseline_sha']}")
    print(f"Environment: {json.dumps(report['environment'])}")
    for revision in ("baseline", "current"):
        print(f"\n== {revision} ==")
        workloads = report["measurements"][revision]["workloads"]
        for name, data in workloads.items():
            print(
                f"  {name}: median={data['median_ns']} ns "
                f"min={data['min_ns']} max={data['max_ns']} "
                f"stdev={data['stdev_ns']:.1f} verified={data['verified']}"
            )
    print("\nHypotheses (NOT measured results):")
    for h in report["hypotheses"]:
        print(f"  {h['id']}: {h['statement']}")
        print(f"      rationale: {h['rationale']}")
def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="TASK-101 mixed batch experiment")
    parser.add_argument("--baseline", help="path to unchanged baseline checkout")
    parser.add_argument("--baseline-sha", default="f36a198f762fcd0b3977490719ee4dc7cd7640d5",
                        help="expected git SHA of the baseline checkout")
    parser.add_argument("--batches", type=int, default=DEFAULT_BATCHES)
    parser.add_argument("--seed", type=int, default=DEFAULT_SEED)
    parser.add_argument("--repeats", type=int, default=5)
    parser.add_argument("--json", action="store_true",
                        help="emit the full report as JSON")
    parser.add_argument("--measure-only", action="store_true",
                        help=argparse.SUPPRESS)
    parser.add_argument("--repo-root", help=argparse.SUPPRESS)
    args = parser.parse_args(argv)
    if args.measure_only:
        if not args.repo_root:
            raise SystemExit("--measure-only requires --repo-root")
        result = measure_revision(args.repo_root, args.batches, args.seed,
                                  args.repeats)
        print(json.dumps(result))
        return 0
    if not args.baseline:
        raise SystemExit(
            "an unchanged baseline checkout is mandatory: pass --baseline"
        )
    report = run_experiment(args.baseline, args.baseline_sha, args.batches,
                            args.seed, args.repeats)
    if args.json:
        print(json.dumps(report, indent=2))
    else:
        _print_summary(report)
    return 0
if __name__ == "__main__":
    raise SystemExit(main())
