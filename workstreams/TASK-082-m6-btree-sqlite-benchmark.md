# TASK-082 — M6 B-tree vs SQLite reproducible comparison

Goal: publish real repeatable comparison of durable Rust B-tree v0 and SQLite for point reads, ordered range scans and writes on the same machine/data (not unimplemented workloads).

Use independent model and digest checks before accepting samples. SQLite WAL/synchronous=FULL versus Rust EveryBatch, same batch size, seed and input rows, 15 fresh paired runs/cell, raw numbers, median/min/max, commit hash, exact commands, OS/CPU/RAM/load and tool versions. Reopen verification and long-tail p95/p99 where measured. Label platform and limitations. Report negative results; do not claim speedups outside measured workloads. Never run unthrottled on shared VPS1.
