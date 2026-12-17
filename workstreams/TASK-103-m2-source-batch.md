# TASK-103 — M2 homogeneous Source batches

## Goal
Reduce the cost of a 1,000-operation batch when TruthStore is not tracking
a Lens. At a1f0e02 the tracking path groups writes with executemany, while
the untracked path executes one statement per operation. This asymmetry
also affects the denominator of the M2 overhead comparison.

## What to build
In opdb/core.py, after validation, try one executemany for an untracked
batch of two or more puts or two or more deletes. Use the existing SQL in
input order, including repeated keys. Preserve mixed, empty, single-op
and tracking behavior, version checks, one BEGIN IMMEDIATE, commit_seq,
rollback, rebuild, WAL/FULL and cached_statements=0. No API or schema changes.

## Tests
Add tests/test_task_103_source_batch.py. Compare every batch with a dict
and a separate SQLite read, including Unicode, empty values, duplicates,
absent deletes and mixed operations. Check group counts and bytes through
a second Lens store and after reopen. Cover an invalid final operation
and an abort midway through executemany. Verify unchanged rows and sequence
on failure, then a successful retry. Run the full Python and offline Rust
suites, an additional independent probe and exact-HEAD CI.

## Measurement
Reuse experiments/lens_bench.py hotspot_batch on identical fresh 10k-row
files. Time only apply on the unchanged base and candidate in alternating
order. Use 30 pairs of 1,000 operations per shape and seed (103 and 701),
including insert, overwrite, delete and repeat. Check against a dict after
each batch. Report both SHAs, environment, commands, raw samples, medians
and spread. Keep the change only for repeatable gains without a material
mixed regression. Report a negative result if necessary.

Rerun experiments/m2_batch_check.py at 10k, 100k and 1M rows with seed 10
and 30 batches. Report absolute times for both modes alongside overhead.
A faster Source alone does not demonstrate cheaper Lens maintenance.
Only the files above, a small new experiment if needed and the task status
are in scope. Use the standard library and keep existing tests unchanged.
