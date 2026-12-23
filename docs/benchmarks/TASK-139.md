# TASK-139 — LSM compaction merge cost hypothesis

Research only. No change to `merge_tables`, `SsTable`, manifest, WAL, or any
protected file. No optimization was attempted and no speedup is claimed.

## Hypothesis

`merge_tables(tables: &[&SsTable])` in `rust/opdb-core/src/lsm/compaction.rs`
iterates every table in full (`iter_all`) and inserts each entry into a
`BTreeMap<Vec<u8>, Option<Vec<u8>>>`, then collects the survivors into a
`Vec<(Vec<u8>, Vec<u8>)>`. The hypothesis is that its cost is dominated by
per-entry `Vec` allocation and repeated full-table iteration, so it scales
with **total input entries** rather than with **key comparison count**.

## Predicted cost model

    cost ≈ c_alloc * total_input_entries + c_cmp * comparisons + c_fixed

with `c_alloc` the dominant term. Consequences:

1. At equal total input entries, a disjoint-range shape (zero key overlap,
   minimal comparison work) and an overlap-heavy shape (identical key sets,
   maximal replacement work) should have comparable nanoseconds per input
   entry — a small constant difference, not a multiple.
2. Changing the number of tables while holding the shape disjoint should not
   change per-entry cost materially, because comparison count stays ~0.

## Falsification criteria

- **Falsified** if the overlap/disjoint ratio of ns per input entry exceeds
  2x (time tracking comparison count instead of total entries).
- **Falsified** if the 8-table vs 2-table disjoint ratio of ns per input entry
  exceeds 2x (time tracking table/comparison count instead of total entries).

## Harness

`rust/opdb-core/tests/task_139_lsm_compaction_merge_cost_hypothesis.rs`
builds SSTables with `write_sstable`, opens them with `SsTable::open`, and
measures `merge_tables` over one warm-up plus 5 timed repetitions (median
reported). Fixed seeds and sizes: 2–8 tables, 1,000–20,000 entries per table.
Shapes: disjoint ranges, fully overlapping identical key sets, interleaved
keys with RNG-generated tombstones, and one empty table plus one large table.
Every output is checked against an independent `BTreeMap` oracle (newest
table wins, tombstones dropped, keys strictly ascending).

## Observed numbers

From the last local Rust sandbox run of this test (median of 5 runs, 1 warm-up):

| shape | tables | input | output | median_us | ns/input_entry | out/in |
|---|---:|---:|---:|---:|---:|---:|
| disjoint | 4 | 20000 | 20000 | 160604.8 | 8030.2 | 1.000 |
| overlap | 4 | 20000 | 5000 | 132703.6 | 6635.2 | 0.250 |
| interleaved_tombstones | 4 | 20000 | 10255 | 147294.2 | 7364.7 | 0.513 |
| empty_plus_large | 2 | 20000 | 20000 | 162347.0 | 8117.4 | 1.000 |
| disjoint_2 | 2 | 10000 | 10000 | 80250.7 | 8025.1 | 1.000 |
| disjoint_8 | 8 | 20000 | 20000 | 142642.2 | 7132.1 | 1.000 |

Derived ratios:

- disjoint vs overlap ns/input_entry (overlap/disjoint): **0.826**
- disjoint_2 vs disjoint_8 ns/input_entry (8/2 tables): **0.889**

Output/input ratios confirm handling: disjoint and empty_plus_large are 1.000
(no duplicates, no tombstones); overlap is 0.250 (4 identical key sets
collapse to one, newest wins); interleaved_tombstones is 0.513 (duplicates
plus dropped tombstones).

## Verdict: **supported**

Reasoning:

- At equal total input entries (20,000), the overlap-heavy shape is **not**
  more expensive per entry than the disjoint shape; it is slightly cheaper
  (ratio 0.826, well under the 2x falsification threshold). The overlap shape
  produces fewer output entries (5,000 vs 20,000), so it allocates fewer
  surviving `Vec`s, which is consistent with allocation being the dominant
  term rather than comparison count.
- The table-count sweep is also consistent: 8 disjoint tables cost 0.889x the
  per-entry cost of 2 disjoint tables, i.e. per-entry cost does not grow with
  table count when comparison work stays near zero.
- The empty_plus_large shape (20,000 entries, one empty table) lands at
  8,117 ns/entry, in the same band as the other 20,000-entry shapes, again
  pointing at total input entries as the driver.

Both falsification criteria were checked and neither triggered, so the
hypothesis is **supported** by this bounded experiment. This is a local
harness measurement only; no SQLite comparison was performed, and no
before/after optimization measurement exists, so no speedup is claimed.

## Failure cases exercised

All passed, each checked against the independent oracle:

- empty table slice → empty output
- single table → passes through unchanged
- tables with only tombstones → empty output
- duplicate keys across all tables → collapse to one entry per key, newest
  table wins

## Limits

- Wall-clock timings are from one local sandbox run and are noisy; the
  verdict rests on the ratios being far from the 2x threshold, not on the
  absolute numbers.
- The harness measures `merge_tables` only; it does not isolate allocation
  from iteration or comparison cost directly, so "allocation-dominated" is
  inferred from the shape ratios rather than profiled.
- Sizes are bounded (≤20,000 input entries, ≤8 tables); behavior at much
  larger scales was not measured.
