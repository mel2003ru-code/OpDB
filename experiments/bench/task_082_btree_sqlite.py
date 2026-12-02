"""TASK-082: paired SQLite FULL/WAL vs experimental durable Rust B-tree.
All numbers are measured; a failed checksum/model check aborts the report.
Run: python3 experiments/bench/task_082_btree_sqlite.py --binary /path/to/task_082_btree
"""
import argparse
import hashlib
import json
import os
import platform
import random
import sqlite3
import statistics
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path

FNV_START = 0xCBF29CE484222325
FNV_PRIME = 0x100000001B3
WORKLOADS = ("write", "point_read", "range_scan")


def key(index):
    return index.to_bytes(4, "big")


def rows_for(n, value_bytes, seed):
    return [(key(i), bytes(((i * 17 + j * 31 + seed * 3) ^ (j * 7)) & 255
                          for j in range(value_bytes))) for i in range(n)]


def digest(rows):
    h = FNV_START
    for k, v in rows:
        for part in (struct.pack("<I", len(k)), k, struct.pack("<I", len(v)), v):
            for octet in part:
                h = ((h ^ octet) * FNV_PRIME) & 0xFFFFFFFFFFFFFFFF
    return f"{h:016x}"


def percent(values, p):
    return sorted(values)[max(0, (len(values) * p + 99) // 100 - 1)] if values else 0


def sqlite_run(workload, pairs, indices, dbpath, batch):
    conn = sqlite3.connect(dbpath, isolation_level=None)
    assert conn.execute("PRAGMA journal_mode=WAL").fetchone()[0].lower() == "wal"
    conn.execute("PRAGMA synchronous=FULL")
    assert conn.execute("PRAGMA synchronous").fetchone()[0] == 2
    conn.execute("CREATE TABLE kv (k BLOB PRIMARY KEY, v BLOB NOT NULL) WITHOUT ROWID")
    timings, results = [], []
    def write(batch_rows):
        conn.execute("BEGIN")
        try:
            conn.executemany("INSERT INTO kv(k,v) VALUES(?,?)", batch_rows)
            conn.execute("COMMIT")
        except Exception:
            conn.execute("ROLLBACK")
            raise

    if workload == "write":
        for start in range(0, len(pairs), batch):
            t0 = time.perf_counter_ns()
            write(pairs[start:start + batch])
            timings.append(time.perf_counter_ns() - t0)
    else:
        write(pairs)
    conn.close()
    conn = sqlite3.connect(dbpath, isolation_level=None)
    assert conn.execute("PRAGMA journal_mode").fetchone()[0].lower() == "wal"
    assert conn.execute("PRAGMA synchronous").fetchone()[0] == 2
    assert conn.execute("PRAGMA integrity_check").fetchone()[0] == "ok"
    assert conn.execute("SELECT k,v FROM kv ORDER BY k").fetchall() == pairs
    if workload == "write":
        results = conn.execute("SELECT k,v FROM kv ORDER BY k").fetchall()
    elif workload == "point_read":
        for idx in indices:
            t0 = time.perf_counter_ns()
            found = conn.execute("SELECT v FROM kv WHERE k=?", (key(idx),)).fetchone()
            timings.append(time.perf_counter_ns() - t0)
            if found:
                results.append((key(idx), found[0]))
    else:
        for idx in indices:
            low = idx % len(pairs)
            high = min(low + 7, len(pairs) - 1)
            t0 = time.perf_counter_ns()
            selection = conn.execute(
                "SELECT k,v FROM kv WHERE k>=? AND k<=? ORDER BY k",
                (key(low), key(high))).fetchall()
            timings.append(time.perf_counter_ns() - t0)
            results.extend(selection)
    conn.close()
    return {"elapsed_ns": sum(timings), "p95_ns": percent(timings, 95),
            "p99_ns": percent(timings, 99), "samples": len(timings),
            "count": len(results), "digest": digest(results)}


def model_results(workload, pairs, indices):
    lookup = dict(pairs)  # Reference independent of both database engines.
    if workload == "write":
        return pairs
    if workload == "point_read":
        return [(key(i), lookup[key(i)]) for i in indices if key(i) in lookup]
    out = []
    for idx in indices:
        low = idx % len(pairs)
        high = min(low + 7, len(pairs) - 1)
        out.extend((k, v) for k, v in pairs if key(low) <= k <= key(high))
    return out


def machine():
    cpu = "unknown"
    if Path("/proc/cpuinfo").exists():
        for line in Path("/proc/cpuinfo").read_text().splitlines():
            if line.startswith("model name"):
                cpu = line.partition(":")[2].strip()
                break
    mem = "unknown"
    if Path("/proc/meminfo").exists():
        for line in Path("/proc/meminfo").read_text().splitlines():
            if line.startswith("MemTotal:"):
                mem = line.partition(":")[2].strip()
                break
    def output(args):
        try:
            return subprocess.check_output(args, text=True, stderr=subprocess.DEVNULL).strip()
        except (OSError, subprocess.CalledProcessError):
            return "unavailable"
    return {"os": platform.platform(), "cpu": cpu, "ram": mem,
            "load": os.getloadavg() if hasattr(os, "getloadavg") else None,
            "python": sys.version.split()[0], "sqlite": sqlite3.sqlite_version,
            "rustc": output(["rustc", "--version"]),
            "git_sha": output(["git", "rev-parse", "HEAD"])}


def run(args):
    if args.rounds < 15:
        raise SystemExit("TASK-082 acceptance requires >=15 fresh paired runs per cell")
    if args.rows < 10 or args.batch < 1:
        raise SystemExit("need rows>=10 and batch>=1")
    binary = str(Path(args.binary).resolve())
    if not Path(binary).exists():
        raise SystemExit("Rust benchmark binary not found")
    report = {"task": "TASK-082", "machine": machine(), "seed": args.seed,
              "rows": args.rows, "batch": args.batch, "rounds": args.rounds,
              "value_sizes": args.value_sizes, "sqlite_sync": "FULL",
              "sqlite_journal": "WAL", "rust_sync": "EveryBatch",
              "note": "GitHub-hosted CI; Python sqlite3 vs native Rust; shared-host noise; no speed claim",
              "results": []}
    with tempfile.TemporaryDirectory(prefix="opdb-task082-") as home:
        for value_bytes in args.value_sizes:
            pairs = rows_for(args.rows, value_bytes, args.seed)
            indices = list(range(args.rows))
            random.Random(args.seed + 1).shuffle(indices)
            indices += [args.rows + i for i in range(8)]
            data = Path(home, "rows.bin")
            data.write_bytes(struct.pack("<I", len(pairs)) + b"".join(
                struct.pack("<II", len(k), len(v)) + k + v for k, v in pairs))
            queries = Path(home, "queries.bin")
            queries.write_bytes(struct.pack("<I", len(indices)) + b"".join(
                struct.pack("<I", idx) for idx in indices))
            input_digest = hashlib.sha256(data.read_bytes()).hexdigest()
            for workload in WORKLOADS:
                expected = model_results(workload, pairs, indices)
                oracle = {"count": len(expected), "digest": digest(expected)}
                samples = {"sqlite": [], "rust": []}
                for run_id in range(args.rounds):
                    with tempfile.TemporaryDirectory(dir=home, prefix="pair-") as sample:
                        # Alternate contender order to reduce systematic warmup bias.
                        order = ["rust", "sqlite"] if run_id % 2 else ["sqlite", "rust"]
                        for contender in order:
                            if contender == "sqlite":
                                got = sqlite_run(workload, pairs, indices,
                                                 str(Path(sample, "sqlite.db")), args.batch)
                            else:
                                command = [binary, workload, str(data), str(queries),
                                           str(Path(sample, "btree.pages")),
                                           str(Path(sample, "btree.root")), str(args.batch)]
                                got = json.loads(subprocess.check_output(command, text=True))
                            assert got["count"] == oracle["count"] and got["digest"] == oracle["digest"], (
                                f"{contender} {workload} run={run_id}: {got} != {oracle}")
                            samples[contender].append(got)
                summary = {"value_bytes": value_bytes, "workload": workload,
                           "input_sha256": input_digest, "oracle": oracle,
                           "raw_ns": {k: [r["elapsed_ns"] for r in v] for k, v in samples.items()},
                           "latencies_p95_ns": {k: [r["p95_ns"] for r in v] for k, v in samples.items()},
                           "latencies_p99_ns": {k: [r["p99_ns"] for r in v] for k, v in samples.items()},
                           "summary_ns": {k: {"median": statistics.median(r["elapsed_ns"] for r in v),
                                              "min": min(r["elapsed_ns"] for r in v),
                                              "max": max(r["elapsed_ns"] for r in v)} for k, v in samples.items()}}
                report["results"].append(summary)
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True)
    parser.add_argument("--rounds", type=int, default=15)
    parser.add_argument("--rows", type=int, default=48)
    parser.add_argument("--batch", type=int, default=12)
    parser.add_argument("--seed", type=int, default=82021)
    parser.add_argument("--value-sizes", type=int, nargs="+", default=[16, 256])
    arguments = parser.parse_args()
    print("TASK_082_JSON=" + json.dumps(run(arguments), sort_keys=True))
