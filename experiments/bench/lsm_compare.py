"""Serial paired bulk comparison: same rows, batch boundaries, verified reopen.

Run from repository root with python -m experiments.bench.lsm_compare.
No published numbers until a real run finishes; default protocol is 15 runs/cell.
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


def rust_one(binary, input_path, db_path, rows, batch):
    result = json.loads(command(str(binary), str(input_path), str(db_path),
                                str(batch), "every_batch"))
    if (result.get("engine") != "opdb-lsm"
            or result.get("rows") != len(rows)
            or result.get("distinct_keys") != len(rows)
            or result.get("batch") != batch
            or result.get("sync") != "every_batch"
            or result.get("verified") is not True
            or any(not isinstance(result.get(k), (int, float)) or not math.isfinite(result[k]) or result[k] < 0
                   for k in ("insert_ms", "close_ms"))):
        raise RuntimeError("Rust verification/metadata mismatch")
    return result


def sqlite_one(path, rows, batch):
    db = SqliteContender(path, synchronous="FULL")
    try:
        if db.db.execute("PRAGMA journal_mode").fetchone()[0].lower() != "wal":
            raise RuntimeError("SQLite is not using WAL")
        if db.db.execute("PRAGMA synchronous").fetchone()[0] != 2:
            raise RuntimeError("SQLite is not using FULL")
        checkpoint = db.db.execute("PRAGMA wal_autocheckpoint").fetchone()[0]
        start = time.perf_counter_ns()
        db.bulk_insert(rows, batch=batch)
        insert_ms = (time.perf_counter_ns() - start) / 1e6
    finally:
        start = time.perf_counter_ns()
        db.close()
        close_ms = (time.perf_counter_ns() - start) / 1e6
    with closing(sqlite3.connect(path)) as reopened:
        actual = dict(reopened.execute("SELECT k,v FROM kv"))
        integrity = reopened.execute("PRAGMA integrity_check").fetchone()[0]
    if actual != dict(rows) or integrity != "ok":
        raise RuntimeError("SQLite reopen verification failed")
    return {"engine": "sqlite", "rows": len(rows), "batch": batch,
            "sync": "FULL", "journal_mode": "WAL", "wal_autocheckpoint": checkpoint,
            "insert_ms": insert_ms, "close_ms": close_ms, "verified": True}


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--sizes", default="10000,100000")
    ap.add_argument("--value-bytes", default="16,256")
    ap.add_argument("--runs", type=int, default=15)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--batch", type=int, default=1000)
    ap.add_argument("--output", required=True, type=Path)
    args = ap.parse_args(argv)
    exact_command = list(sys.argv) if argv is None else ["python", "-m", "experiments.bench.lsm_compare", *argv]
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
    subprocess.run(["cargo", "build", "--release", "--offline", "--example", "lsm_bulk"],
                   cwd=CRATE, check=True)
    suffix = ".exe" if os.name == "nt" else ""
    target = Path(os.environ.get("CARGO_TARGET_DIR", CRATE / "target"))
    if not target.is_absolute():
        target = CRATE / target
    binary = (target / "release" / ("examples/lsm_bulk" + suffix)).resolve()
    report = {"schema": 1, "commit": sha, "command": exact_command,
              "machine": timing.machine_info(), "rustc": command("rustc", "--version"),
              "seed": args.seed, "runs_per_cell": args.runs,
              "protocol_run_count_met": args.runs >= 15 and args.batch == 1000,
              "durability_scope": "process kill contract, not power-loss proof",
              "timing_scope": "batch insert calls including internal flush/compaction; close separate",
              "languages": {"sqlite": "Python sqlite3", "opdb-lsm": "Rust native"},
              "maintenance": "SQLite default WAL checkpoint incl. close; LSM 4 MiB estimated flush, compaction at 4 tables, final WAL retained",
              "runner": "GitHub Actions" if os.environ.get("GITHUB_ACTIONS") == "true" else "local/other",
              "cells": []}
    try:
        report["loadavg_start"] = os.getloadavg()
        report["disk_free_start"] = shutil.disk_usage(tempfile.gettempdir()).free
        meminfo = Path("/proc/meminfo")
        if meminfo.exists():
            report["meminfo_start"] = [s for s in meminfo.read_text().splitlines() if s.startswith(("MemTotal:", "MemAvailable:", "SwapFree:"))]
    except (AttributeError, OSError):
        pass
    for size in sizes:
        for width in widths:
            rows = data.make_rows(size, args.seed, width)
            samples = {"sqlite": [], "opdb-lsm": []}
            with tempfile.TemporaryDirectory(prefix="opdb-pair-") as root:
                root = Path(root)
                input_path = root / "rows.hex"
                with input_path.open("w", encoding="ascii") as f:
                    for k, v in rows:
                        f.write(k.encode("utf-8").hex() + " " + v.hex() + "\n")
                for i in range(args.runs):
                    # Alternate order; each contender gets a fresh database.
                    order = ("sqlite", "opdb-lsm") if i % 2 == 0 else ("opdb-lsm", "sqlite")
                    for name in order:
                        with tempfile.TemporaryDirectory(dir=root) as run_dir:
                            db_path = Path(run_dir) / "db"
                            result = (sqlite_one(db_path, rows, args.batch) if name == "sqlite"
                                      else rust_one(binary, input_path, db_path, rows, args.batch))
                            result.update({"round": i, "order": list(order)})
                            samples[name].append(result)
            report["cells"].append({"rows": size, "value_bytes": width, "batch": args.batch,
                "digest": data.digest(rows), "samples": samples,
                "summary": {name: {
                    "insert": timing.summarize([x["insert_ms"] for x in runs]),
                    "insert_plus_close": timing.summarize([x["insert_ms"] + x["close_ms"] for x in runs])
                } for name, runs in samples.items()}})
    if command("git", "rev-parse", "HEAD") != sha or command("git", "status", "--porcelain", "--untracked-files=no"):
        raise RuntimeError("checkout changed during benchmark")
    try:
        report["loadavg_end"] = os.getloadavg()
    except (AttributeError, OSError):
        pass
    report["complete"] = True
    report["protocol_location_met"] = False  # VPS1 requires an externally recorded, throttled run; do not infer it.
    report["scope"] = "bulk_insert only; other workloads not measured"
    args.output.parent.mkdir(parents=True, exist_ok=True)
    tmp = args.output.with_name(args.output.name + ".tmp")
    with tmp.open("x", encoding="utf-8") as f:
        json.dump(report, f, indent=2)
        f.write("\n")
    os.replace(tmp, args.output)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
