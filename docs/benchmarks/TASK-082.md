# TASK-082: Rust persistent B-tree vs SQLite

This is an experimental, **not production**, durability-matched comparison.
The Rust implementation rebuilds an immutable tree per batch; it is not
expected to be fast. There are no presupposed winners.

## Reproduce

From repository root, on a quiet machine with Python 3/sqlite3 and Rust:

    cd rust/opdb-core && cargo build --offline --bin task_082_btree && cd ../..
    python3 experiments/bench/task_082_btree_sqlite.py --binary rust/opdb-core/target/debug/task_082_btree --rounds 15 --rows 48 --batch 12 --seed 82021 --value-sizes 16 256

The same comparison is enforced by:

    cd rust/opdb-core && cargo test --offline --test task_082_btree_sqlite_bench -- --nocapture

- Exactly 15 fresh database *pairs* for each workload and value size.
- Three workloads: write, point_read, range_scan.
- Independent Python model and FNV64 digest must agree for *both* contenders.
- All rows/query order within each pair are identical and SHA-256 input is recorded.
- SQLite: journal_mode=WAL, synchronous=FULL; Rust: EveryBatch.
- Batches of 12 rows, fixed query seed. Timers exclude database setup for reads.
- Each output has raw per-pair elapsed nanoseconds, min/median/max, measured per-call
  p95/p99, commit SHA, OS, CPU, RAM, load, Python/SQLite/Rust versions.
- The SQLite participant is accessed via Python; the Rust participant is native.
  Interpreter overhead differs and the results are *not* an engine-only comparison.
- GitHub-hosted CI measurements are **not VPS1** and are noisy; no extrapolation
  to unrelated machines, production workloads or power-loss durability.
- Benchmarks do not excuse any failed test or unverified data.

## Independently measured check (GitHub Actions #46968233754)

Reviewer seed 82022, 32 rows, 16-byte values, batch 8, 15 paired fresh runs per workload. Code SHA 6c5c49a17290b6039332d53037a69deb852733e9. CPU AMD EPYC 9V45 96-Core Processor; OS Linux-7.0.0-1020-azure-x86_64-with-glibc2.43; Rust rustc 1.100.0 (0ef1bc386 2026-11-09); SQLite 3.46.1; Python 3.11.18; RAM 16366632 kB; load 1.2373046875, 0.65966796875, 0.2626953125. CI host, not VPS1. This is a separate reviewer scenario, **not** the complete primary 48-row/two-value-size report. PostgreSQL/other engines were not tested.

| Workload | SQLite median (ms) | Rust B-tree median (ms) |
|---|---:|---:|
| write | 1.005 | 23.903 |
| point_read | 0.152 | 20.090 |
| range_scan | 0.243 | 52.282 |

This negative comparison is measured, not inferred. It includes Python call overhead on the SQLite side and the expensive full-tree COW implementation on the Rust side. No engine-wide speed claim.

Raw 15-pair timings in nanoseconds, per-run p95/p99, model digests and SHA256 inputs:

```json
{"batch":8,"machine":{"cpu":"AMD EPYC 9V45 96-Core Processor","git_sha":"6c5c49a17290b6039332d53037a69deb852733e9","load":[1.2373046875,0.65966796875,0.2626953125],"os":"Linux-7.0.0-1020-azure-x86_64-with-glibc2.43","python":"3.11.18","ram":"16366632 kB","rustc":"rustc 1.100.0 (0ef1bc386 2026-11-09)","sqlite":"3.46.1"},"note":"GitHub-hosted CI; Python sqlite3 vs native Rust; shared-host noise; no speed claim","results":[{"input_sha256":"16c30a4612e26c00aec7228a2cf55aa6b9b5f7833a8e4854a4166b63df5a10f1","latencies_p95_ns":{"rust":[7878295,7817874,7788600,7650232,7609471,7569471,7717964,7627297,7999787,7537082,7593226,7827969,8004554,7991746,7594608],"sqlite":[275324,294633,656417,248033,258608,402425,254833,278158,264037,291749,253762,325189,342424,405940,279640]},"latencies_p99_ns":{"rust":[7878295,7817874,7788600,7650232,7609471,7569471,7717964,7627297,7999787,7537082,7593226,7827969,8004554,7991746,7594608],"sqlite":[275324,294633,656417,248033,258608,402425,254833,278158,264037,291749,253762,325189,342424,405940,279640]},"oracle":{"count":32,"digest":"acd986e6f999d265"},"raw_ns":{"rust":[23794320,24234865,24205853,23852482,23902828,23270607,27049918,23926112,24068376,23543470,23448033,23475323,24783371,24457032,23319710],"sqlite":[1005283,1033316,1457222,960174,977089,1233012,975067,1020535,983710,979965,965787,1160103,1197258,1160405,968396]},"summary_ns":{"rust":{"max":27049918,"median":23902828,"min":23270607},"sqlite":{"max":1457222,"median":1005283,"min":960174}},"value_bytes":16,"workload":"write"},{"input_sha256":"16c30a4612e26c00aec7228a2cf55aa6b9b5f7833a8e4854a4166b63df5a10f1","latencies_p95_ns":{"rust":[522135,524789,527463,537789,531439,525771,525040,528574,537008,527833,528986,529626,523107,522495,527413],"sqlite":[4357,3906,3666,4207,3765,3926,3806,3856,3826,3996,3666,5248,3665,5278,3766]},"latencies_p99_ns":{"rust":[523838,526522,546432,542636,535094,530558,525811,582806,566061,529416,536687,538540,525730,527674,534113],"sqlite":[116835,14402,12639,14532,12619,13910,11748,14301,11647,13550,11397,18889,11277,20151,12258]},"oracle":{"count":32,"digest":"f7044ca15201eb9d"},"raw_ns":{"rust":[19956464,20026610,20154492,20488552,20142834,20040650,20039211,20105005,20449126,20090464,20139921,20133217,19958677,19966371,20006150],"sqlite":[265649,152388,149237,157306,151746,151344,147379,152015,150488,151671,147349,169614,148123,176205,148913]},"summary_ns":{"rust":{"max":20488552,"median":20090464,"min":19956464},"sqlite":{"max":265649,"median":151671,"min":147349}},"value_bytes":16,"workload":"point_read"},{"input_sha256":"16c30a4612e26c00aec7228a2cf55aa6b9b5f7833a8e4854a4166b63df5a10f1","latencies_p95_ns":{"rust":[1314206,2462292,1318252,1320165,1312654,1353345,1336740,1305973,1317170,1316970,1340105,2160188,1311151,1329609,1330050],"sqlite":[7722,6250,5909,6540,6670,6991,15564,7101,5909,7521,6109,9173,5878,8262,5739]},"latencies_p99_ns":{"rust":[1323139,2849634,1327977,1330320,1313115,1967228,1352013,1309479,1345042,1317891,1351612,2249452,1317581,1527426,1341968],"sqlite":[37016,18698,15804,19469,31337,18988,34001,18358,16175,18398,15974,28593,15874,20160,15222]},"oracle":{"count":292,"digest":"137db14e33ad88ed"},"raw_ns":{"rust":[52248864,58796860,52288011,52281640,52201713,53540006,52731471,51932026,52160451,52242103,52904320,84472015,52008361,52256205,52592592],"sqlite":[275524,229526,221565,235656,257395,243550,281039,242593,222288,249851,226902,289008,222553,271012,219710]},"summary_ns":{"rust":{"max":84472015,"median":52281640,"min":51932026},"sqlite":{"max":289008,"median":242593,"min":219710}},"value_bytes":16,"workload":"range_scan"}],"rounds":15,"rows":32,"rust_sync":"EveryBatch","seed":82022,"sqlite_journal":"WAL","sqlite_sync":"FULL","task":"TASK-082","value_sizes":[16]}
```
