"""Paired OpDB runs on Linux. Pass paths to baseline and candidate release rlibs.
Run from the candidate repo root with TMPDIR on the benchmark filesystem.
An optional third library adds the pre-FIFO prototype as a control.
Timings are total nanoseconds for each phase. Resource counters cover the whole process.
"""
import csv
import os
from pathlib import Path
import subprocess
import sys
import tempfile

from .data import digest, make_rows

MODES = ("baseline", "default", "4MiB")
METRICS = ("insert", "reopened", "random", "hot", "missing", "prefix", "mix95", "mix50")
COUNTERS = ("hits", "misses", "charged", "random_hits", "random_misses", "hot_hits", "hot_misses")


def compare(work, baseline, candidate, prototype=None):
    builds = {"old": baseline, "new": candidate}
    modes = MODES
    if prototype:
        builds["prototype"] = prototype
        modes += ("prototype",)
    for name, lib in builds.items():
        flags = ["--cfg", "new_reader"] if name != "old" else []
        subprocess.run(["rustc", "--edition=2021", "-O", *flags, Path(__file__).with_suffix(".rs"),
                        "--extern", f"opdb_core={lib}", "-o", work / name], check=True)

    out = csv.writer(sys.stdout, lineterminator="\n")
    out.writerow(["width", "digest", "round", "position", "mode", *METRICS,
                  *COUNTERS, "cpu_ms", "peak_kib", "inblock", "oublock"])
    for width in (256, 16):
        rows = make_rows(100_000, 1, width)
        data = work / "rows"
        with data.open("w") as f:
            for k, v in rows:
                print(k, v.hex(), file=f)
        fingerprint = digest(rows)
        for r in range(15):
            n = len(modes)
            for pos in range(n):
                mode = modes[(r + (pos if (r // n) % 2 == 0 else -pos)) % n]
                exe = work / {"baseline": "old", "prototype": "prototype"}.get(mode, "new")
                budget = 4 * 1024**2 if mode in ("4MiB", "prototype") else 0
                with (work / "sample").open("w+") as f:
                    with subprocess.Popen([exe, data, str(budget)], stdout=f) as proc:
                        _, status, usage = os.wait4(proc.pid, 0)
                        proc.returncode = os.waitstatus_to_exitcode(status)
                        if proc.returncode:
                            raise RuntimeError((mode, width, r, proc.returncode))
                    f.seek(0)
                    values = {k: int(v) for k, v in (s.split() for s in f)}
                out.writerow([width, fingerprint, r, pos, mode, *[values[k] for k in METRICS],
                              *[values[k] if mode != "baseline" else "" for k in COUNTERS],
                              round(1000 * (usage.ru_utime + usage.ru_stime), 3),
                              usage.ru_maxrss, usage.ru_inblock, usage.ru_oublock])
                sys.stdout.flush()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as d:
        compare(Path(d), *sys.argv[1:])
