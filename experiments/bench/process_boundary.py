"""Paired bulk comparison with an equal parent/child process boundary.

Both contenders are launched as separate child processes from the same parent
process, so the Python interpreter boundary is no longer asymmetric:

- the SQLite side runs in a child Python process doing the same
  SqliteContender.bulk_insert plus a fresh reopen check, exactly as
  experiments.bench.lsm_compare does for legacy harness runs;
- the OpDB LSM side runs the release binary of examples/lsm_bulk, printed
  by the same parent.

Each child reports its own internal insert/close timings; the parent additionally
times the full child wall time. The report shows the internal insert time
(the engine-side number, comparable across engines) and the parent wall
time (the launch+engine number, same shape for both). No published numbers
are accepted here: the JSON is data, not a claim.

Run from repository root:

    python -m experiments.bench.process_boundary --sizes 10000 --value-bytes 16 \
        --runs 15 --output docs/benchmarks/PROCESS_BOUNDARY_<date>.json

The script needs a working `cargo` on PATH to build the release binary.
"""
import argparse
from contextlib import closing
import json
import math
import os
import shutil
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import time

from experiments.bench import data, timing
from experiments.bench.sqlite_contender import SqliteContender

ROOT = Path(__file__).resolve().parents[2]
CRATE = ROOT / "rust" / "opdb-core"


def command(*args, cwd=ROOT):
    return subprocess.check_output(args, cwd=cwd, text=True).strip()


def child_command(*args, cwd=ROOT):
    return subprocess.check_output(args, cwd=cwd, text=True)


def make_input_hex(rows, path):
    with path.open("w", encoding="ascii") as f:
        for key, value in rows:
            f.write(key.encode("utf-8").hex() + " " + value.hex() + "\n")


def sqlite_child(db_path, rows, batch):
    """Run inside a child process, printing one line of JSON on stdout."""
    db = SqliteContender(db_path, synchronous="FULL")
    try:
        if db.db.execute("PRAGMA journal_mode").fetchone()[0].lower() != "wal":
            raise RuntimeError("SQLite is not using WAL")
        if db.db.execute("PRAGMA synchronous").fetchone()[0] != 2:
            raise RuntimeError("SQLite is not using FULL")
        start = time.perf_counter_ns()
        db.bulk_insert(rows, batch=batch)
        insert_ms = (time.perf_counter_ns() - start) / 1e6
    finally:
        start = time.perf_counter_ns()
        db.close()
        close_ms = (time.perf_counter_ns() - start) / 1e6
    with closing(sqlite3.connect(str(db_path))) as reopened:
        actual = dict(reopened.execute("SELECT k,v FROM kv"))
        integrity = reopened.execute("PRAGMA integrity_check").fetchone()[0]
    if actual != dict(rows) or integrity != "ok":
        raise RuntimeError("SQLite reopen verification failed")
    print(json.dumps({
        "engine": "sqlite",
        "rows": len(rows),
        "batch": batch,
        "sync": "FULL",
        "journal_mode": "WAL",
        "insert_ms": insert_ms,
        "close_ms": close_ms,
        "verified": True,
        "digest": data.digest(rows),
    }))


def verify_result(result, engine, rows_n, batch, digest):
    if (not isinstance(result, dict)
            or result.get("engine") != engine
            or result.get("rows") != rows_n
            or result.get("batch") != batch
            or result.get("verified") is not True
            or ("digest" in result and result["digest"] != digest)
            or (engine == "opdb-lsm" and result.get("sync") != "every_batch")
            or any(type(result.get(k)) not in (int, float)
                   or not math.isfinite(result[k]) or result[k] < 0
                   for k in ("insert_ms", "close_ms"))):
        raise RuntimeError("child verification/metadata mismatch for %s" % engine)


def find_rust_binary():
    subprocess.run(["cargo", "build", "--release", "--offline", "--example", "lsm_bulk"],
                   cwd=CRATE, check=True)
    suffix = ".exe" if os.name == "nt" else ""
    target = Path(os.environ.get("CARGO_TARGET_DIR", CRATE / "target"))
    if not target.is_absolute():
        target = CRATE / target
    binary = (target / "release" / ("examples/lsm_bulk" + suffix)).resolve()
    if not binary.exists():
        raise RuntimeError("Rust lsm_bulk example was not built: %s" % binary)
    return binary


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__,
                                 formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--sizes", default="10000",
                    help="comma-separated row counts, each at most 100000")
    ap.add_argument("--value-bytes", default="16",
                    help="comma-separated value widths, each at most 256")
    ap.add_argument("--runs", type=int, default=15)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--batch", type=int, default=1000)
    ap.add_argument("--output", type=Path, default=None)
    ap.add_argument("--child", choices=["sqlite"], default=None,
                    help="internal child mode: run the SQLite contender in a child process")
    ap.add_argument("--child-db", type=Path, default=None)
    ap.add_argument("--child-rows", type=int, default=None)
    ap.add_argument("--child-width", type=int, default=None)
    ap.add_argument("--child-seed", type=int, default=None)
    ap.add_argument("--child-batch", type=int, default=None)
    args = ap.parse_args(argv)

    if args.child == "sqlite":
        if args.child_rows is None or args.child_width is None or args.child_seed is None:
            ap.error("--child sqlite requires --child-rows --child-width --child-seed")
        if args.child_db is None:
            ap.error("--child sqlite requires --child-db")
        rows = data.make_rows(args.child_rows, args.child_seed, args.child_width)
        sqlite_child(args.child_db, rows, args.child_batch or 1000)
        return 0
    if args.output is None:
        ap.error("--output is required")

    exact_command = list(sys.argv) if argv is None else ["python", "-m", "experiments.bench.process_boundary", *argv]
    sizes = [int(x) for x in args.sizes.split(",")]
    widths = [int(x) for x in args.value_bytes.split(",")]
    if not (1 <= args.runs <= 100 and 1 <= args.batch <= 100000):
        ap.error("invalid runs or batch")
    if any(n <= 0 or n > 100000 for n in sizes) or any(w <= 0 or w > 256 for w in widths):
        ap.error("bounded workload: up to 100000 rows and 256-byte values")
    if args.output.exists() or args.output.with_name(args.output.name + ".tmp").exists():
        ap.error("output already exists; choose a fresh path")
    if command("git", "status", "--porcelain", "--untracked-files=no"):
        raise RuntimeError("tracked checkout must be clean")
    sha = command("git", "rev-parse", "HEAD")
    binary = find_rust_binary()

    report = {
        "schema": 1,
        "commit": sha,
        "command": exact_command,
        "machine": timing.machine_info(),
        "rustc": command("rustc", "--version"),
        "seed": args.seed,
        "runs_per_cell": args.runs,
        "protocol_run_count_met": args.runs >= 15 and args.batch == 1000,
        "durability_scope": "process kill contract, not power-loss proof",
        "timing_scope": "bulk insert calls in a child process, same parent for both engines",
        "languages": {"sqlite": "Python sqlite3 (child process)",
                      "opdb-lsm": "Rust native (child process)"},
        "maintenance": "SQLite default WAL checkpoint incl. close; LSM 4 MiB estimated flush, compaction at 4 tables, final WAL retained",
        "runner": "GitHub Actions" if os.environ.get("GITHUB_ACTIONS") == "true" else "local/other",
        "cells": [],
    }
    try:
        report["loadavg_start"] = os.getloadavg()
        report["disk_free_start"] = shutil.disk_usage(tempfile.gettempdir()).free
        meminfo = Path("/proc/meminfo")
        if meminfo.exists():
            report["meminfo_start"] = [s for s in meminfo.read_text().splitlines()
                                       if s.startswith(("MemTotal:", "MemAvailable:", "SwapFree:"))]
    except (AttributeError, OSError):
        pass

    for size in sizes:
        for width in widths:
            rows = data.make_rows(size, args.seed, width)
            digest = data.digest(rows)
            samples = {"sqlite": [], "opdb-lsm": []}
            with tempfile.TemporaryDirectory(prefix="opdb-process-boundary-") as root:
                root = Path(root)
                input_path = root / "rows.hex"
                make_input_hex(rows, input_path)
                for i in range(args.runs):
                    order = ("sqlite", "opdb-lsm") if i % 2 == 0 else ("opdb-lsm", "sqlite")
                    for name in order:
                        with tempfile.TemporaryDirectory(dir=root) as run_dir:
                            db_path = Path(run_dir) / "db"
                            start = time.perf_counter_ns()
                            if name == "sqlite":
                                raw = child_command(
                                    sys.executable, "-m", "experiments.bench.process_boundary",
                                    "--child", "sqlite",
                                    "--child-db", str(db_path),
                                    "--child-rows", str(size),
                                    "--child-width", str(width),
                                    "--child-seed", str(args.seed),
                                    "--child-batch", str(args.batch),
                                    cwd=ROOT)
                            else:
                                raw = child_command(str(binary), str(input_path), str(db_path),
                                                    str(args.batch), "every_batch", cwd=ROOT)
                            wall_ms = (time.perf_counter_ns() - start) / 1e6
                            result = json.loads(raw)
                            verify_result(result, name, size, args.batch, digest)
                            result["wall_ms"] = wall_ms
                            result["parent_wall_minus_internal_ms"] = max(0.0, wall_ms - result["insert_ms"])
                            result.update({"round": i, "order": list(order)})
                            samples[name].append(result)
            report["cells"].append({
                "rows": size, "value_bytes": width, "batch": args.batch,
                "digest": digest, "samples": samples,
                "summary": {name: {
                    "insert": timing.summarize([x["insert_ms"] for x in runs]),
                    "wall": timing.summarize([x["wall_ms"] for x in runs]),
                } for name, runs in samples.items()},
            })

    if command("git", "rev-parse", "HEAD") != sha or command("git", "status", "--porcelain", "--untracked-files=no"):
        raise RuntimeError("checkout changed during benchmark")
    try:
        report["loadavg_end"] = os.getloadavg()
    except (AttributeError, OSError):
        pass
    report["complete"] = True
    report["scope"] = "bulk_insert only, child-process parent/child boundary, equal engine shape"
    args.output.parent.mkdir(parents=True, exist_ok=True)
    tmp = args.output.with_name(args.output.name + ".tmp")
    with tmp.open("x", encoding="utf-8") as f:
        json.dump(report, f, indent=2)
        f.write("\n")
    os.replace(tmp, args.output)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
