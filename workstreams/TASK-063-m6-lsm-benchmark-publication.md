# TASK-063 — M6 LSM bulk benchmark publication

L01–L15 are accepted; the Rust engine still needs published comparative evidence under the roadmap. Preserve the actual smoke result from PR #198 and measure the full bulk matrix using the accepted adapter. Run the existing `experiments.bench.lsm_compare` script on an authorized runner, 10k/100k × 16/256 bytes, 15 fresh paired runs per cell, 1000 rows per transaction, SQLite WAL/FULL vs LSM EveryBatch. Verify data after reopen. Record real commit, raw samples, data digests, commands, tool versions, machine/load/memory and median/min/max; retain negative results. GitHub-hosted VM results are indicative and separate from the owner-approved throttled VPS1 protocol (TASK-039). No new protected workflow without explicit owner approval. No speed claims beyond measured workload. Do not start B-tree/SQL merely because smoke passed.

Acceptance: raw smoke published with source; full comparison actually executed and independently verified, with raw results and table published. If no approved runner can complete full matrix, report the concrete blocker and keep this task open. The two-run smoke is not sufficient. No unmeasured workloads or guessed values.


## Completion record

The complete 10k/100k × 16/256-byte bulk matrix ran 15 paired repetitions per cell on both the GitHub-hosted runner and VPS1; all 120 runs on each full run verified after reopen. The original cloud run and independent exact-head cloud rerun are linked from `docs/benchmarks/LSM_CLOUD_2026-12-01.md`; VPS1 samples, host evidence, limits and result are in `docs/benchmarks/LSM_VPS1_2026-12-01.md` and its JSON. L01–L15 are DONE (#198); TASK-063 is marked DONE with this PR. Other workloads remain unmeasured.
