# TASK-194 — M6 LSM manifest read: falsifiable hypothesis on per-entry allocation and bounds-check cost

## Goal
Test a falsifiable hypothesis about read_manifest in rust/opdb-core/src/lsm/manifest.rs: the current decode loop performs per-entry checked_add bounds arithmetic and allocates a fresh name String plus a Vec<ManifestEntry> that grows without a capacity hint, so decode cost scales with per-entry allocation and check overhead rather than with manifest byte length. Run a bounded experiment that measures read_manifest wall time and allocation-sensitive behavior across manifest sizes (e.g. 1, 64, 512, 2048 entries) and entry-name lengths, and record whether cost per entry is roughly constant or grows. Do not change the on-disk manifest format, public API, or trust model; the hypothesis may be confirmed or refuted.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_194_lsm_manifest_read_alloc_hypothesis.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
A new Rust integration test in rust/opdb-core/tests exercises only public APIs: write_manifest then read_manifest over generated entry sets of 1, 64, 512 and 2048 entries with short and long names, asserting round-trip equality of every ManifestEntry and that read_manifest returns Err on truncated, bad-magic, bad-version and bad-CRC inputs. The test records per-entry read time and reports a BTreeMap<usize, f64> mapping entry count to mean nanoseconds per entry, plus a BTreeMap<usize, usize> of returned entry counts, so the hypothesis is falsifiable from observable output alone. Failure cases must include: empty manifest round-trip, duplicate-name entries preserved verbatim, and a manifest whose declared count exceeds the body length returning an error rather than panicking. No private fields or cfg(test) internals are used.

## Measurement
From the integration test output, compare mean nanoseconds per entry at 1, 64, 512 and 2048 entries for short and long names. Hypothesis is supported if per-entry cost stays within a 2x band across sizes (linear in entries, no superlinear growth) and long names add cost proportional to name length; refuted if per-entry cost grows with entry count or if long-name cost is flat. Report the BTreeMap<usize, f64> table and the error-case outcomes.

Run full offline Rust and Python suites. Record raw evidence and limits.
