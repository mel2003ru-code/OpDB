# TASK-171 — M6 LSM manifest encode: size and write entries in one pass instead of two

## Goal
In rust/opdb-core/src/lsm/manifest.rs, write_manifest currently calls encode(entries), which walks the entry list once to compute the total byte length and again to serialize each name, level and seq. Replace that with a single-pass encoder that reserves the header, appends each encoded entry into one pre-sized buffer, and backfills the count and trailing CRC32, so each entry is visited once. Keep the on-disk MANIFEST bytes, version, CRC coverage, error variants and the existing temp-file/rename/sync ordering unchanged, and keep the public write_manifest and read_manifest signatures identical.

## Scope
Existing source allowed: rust/opdb-core/src/lsm/manifest.rs. Add only rust/opdb-core/tests/task_171_lsm_manifest_encode_single_pass.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
write_manifest(dir, entries) must produce bytes that read_manifest(dir) decodes back to exactly the same Vec<ManifestEntry> (same names, levels, seqs, order) for empty, single-entry and multi-entry lists, and the file must remain byte-identical to the current encoding for the same input. A new integration test must assert: (1) round-trip equality for 0, 1 and 200 entries with mixed name lengths; (2) the MANIFEST file length equals 16 + sum(4 + name.len() + 12) + 4 and the trailing 4 bytes equal the CRC32 of the preceding bytes; (3) a manifest whose stored CRC is flipped is rejected by read_manifest with Error::Corrupt; (4) a truncated manifest is rejected; (5) a name longer than u32::MAX or a count overflow still returns an error rather than panicking. No BTreeMap is introduced; entry order must be preserved exactly as supplied.

## Measurement
The integration test records the number of entry-name byte slices visited during one write_manifest call by passing entries whose names are counted via a wrapper-free approach: it compares wall-clock time of 2000 write_manifest calls with 64 entries each before and after the change and asserts the new path is not slower, and it asserts the encoded byte length and CRC match the formula above. Failure cases (bad CRC, truncation, oversized name) must return errors, not panic.

Run full offline Rust and Python suites. Record raw evidence and limits.
