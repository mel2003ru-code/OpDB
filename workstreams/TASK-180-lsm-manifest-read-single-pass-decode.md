# TASK-180 — M6 LSM manifest read: decode entries in one pass without per-entry re-slicing

## Goal
In rust/opdb-core/src/lsm/manifest.rs, read_manifest currently validates the header and CRC, then walks the body entry by entry, re-deriving each entry's bounds with checked_add and re-slicing the body for every name and field. Replace that loop with a single forward pass that decodes the count and each entry from one cursor over the CRC-verified body, keeping the exact same error variants (BadMagic, UnsupportedVersion, Corrupt) and the same acceptance/rejection behavior for every malformed input. No format change, no public API change, no new dependencies.

## Scope
Existing source allowed: rust/opdb-core/src/lsm/manifest.rs. Add only rust/opdb-core/tests/task_180_lsm_manifest_read_single_pass_decode.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
read_manifest(dir) keeps its exact signature and returns the same Vec<ManifestEntry> for valid manifests. Malformed inputs still fail closed with the existing errors: short file, bad magic, unsupported version, CRC mismatch, truncated count, entry length that overflows or exceeds the body, trailing bytes after the declared count, and non-UTF-8 or empty names. The decode loop must not call checked_add per field or re-slice the body per entry; it advances one cursor and reads each field once. A new Rust integration test in rust/opdb-core/tests/ writes manifests through the public write_manifest API (including an empty manifest and one with many entries), reopens them with read_manifest, and asserts round-trip equality; it then corrupts copies byte-by-byte (magic, version, CRC, count, entry length, name bytes) and asserts each returns the expected error. A BTreeMap keyed by corruption offset records observed error kinds so the test fails if any offset is accepted.

## Measurement
The integration test counts read_manifest calls and asserts exact equality of decoded entries against the written input for 0, 1, and 1000 entries, and asserts a fixed expected error for each of at least 12 single-byte corruptions. Timing is not asserted; the observable improvement is that the decode path performs one cursor advance per field, verified by the test passing on the refactored code and failing if any corruption is silently accepted.

Run full offline Rust and Python suites. Record raw evidence and limits.
