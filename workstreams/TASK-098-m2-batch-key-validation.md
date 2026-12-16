# TASK-098 — M2 repeated-key batch validation cost

## Goal
Reduce repeated UTF-8 key validation work in a batch when ordinary string keys
repeat, while preserving all validation and batch limits.

## Scope
Change opdb/core.py and add tests/test_task_098_key_validation.py and
experiments/task_098_key_validation.py. Keep caches bounded to a single batch.
Preserve behavior for str subclasses, invalid Unicode, empty and oversized keys,
invalid values and the total payload limit. Do not change public APIs, storage,
transactions or Lens semantics.

## Tests and measurement
Compare validation and resulting Source and Lens against independent references
for repeated and distinct keys, Unicode and invalid batches. Verify rollback
and boundary values. Measure at least 30 batches of 1000 operations with
distinct and repeated keys against the unchanged base, using identical seeded
inputs. Report raw timings, medians and variability. Retain an optimization
only with a repeatable gain. A negative result is acceptable.
Run full Python and offline Rust suites.
