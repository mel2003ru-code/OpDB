# LSM paired bulk benchmark

Run from the root of a clean checkout:
```sh
python -m experiments.bench.lsm_compare --sizes 2000 --value-bytes 16 --runs 2 --batch 1000 --output /tmp/opdb-lsm-smoke.json
python -m experiments.bench.lsm_compare --sizes 10000,100000 --value-bytes 16,256 --runs 15 --batch 1000 --output /tmp/opdb-lsm-comparison.json
```
The second command is the intended bulk workload matrix; execute on an approved, quiet runner. Each run uses a fresh database and the same deterministic rows, alternates contender order, verifies both databases after reopen, and records raw times, medians, min/max, versions and data digests. SQLite uses WAL/FULL, OpDB EveryBatch. Close timings are separate; SQLite closes/checkpoints while the LSM may retain the final WAL; this is not a measurement of equivalent fully materialized SSTable vs checkpointed database state. Cloud measurements are indicative; the VPS1 throttled protocol must be verified separately. No figures are claimed before execution; point read, scan, transaction and crash performance are not measured by this script.
