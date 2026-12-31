# TASK-192 — M6 LSM manifest encode: single pass over entries instead of a sizing pre-walk

## Goal
In rust/opdb-core/src/lsm/manifest.rs, encode(entries) currently walks the entry slice twice: once to compute the exact body length for the header/count field and once to write each entry's name, seq and length prefix. Replace the sizing pre-walk with a single pass that reserves a conservative capacity, writes the count placeholder, appends each entry once, then patches the count and appends the CRC. Keep the on-disk bytes, error variants and public signatures (write_manifest, read_manifest, ManifestEntry) unchanged so existing manifests stay readable and byte-identical for the same input.

## Scope
Existing source allowed: rust/opdb-core/src/lsm/manifest.rs. Add only rust/opdb-core/tests/task_192_lsm_manifest_encode_size_prewalk.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add an integration test in rust/opdb-core/tests that, through the public write_manifest/read_manifest API only, asserts: (1) round-trip of an empty entry list, a single entry, and a 512-entry list yields identical ManifestEntry values in order; (2) the manifest file bytes produced for a fixed entry list are byte-for-byte identical before and after the change (compare against a hard-coded expected byte vector or a recorded length+CRC pair), proving the format is unchanged; (3) a BTreeMap<Vec<u8>, u64> built from read_manifest output matches the input entries exactly, including duplicate-name rejection behavior if encode rejects duplicates; (4) failure cases: an entry name longer than u32::MAX is rejected with the existing error, a truncated manifest file still returns Error::Corrupt, and a manifest with a bad CRC still returns Error::Corrupt. No private fields or cfg(test) hooks may be used.

## Measurement
In the same integration test, time encode(entries) over a 4096-entry list with 32-byte names using std::time::Instant, repeated 50 times, and assert the median duration is not worse than the pre-change baseline recorded in the test comment; additionally assert the produced byte length equals the expected 12 + 4 + sum(4 + name_len + 12) + 4 formula so the single pass is verified to write exactly the same bytes.

Run full offline Rust and Python suites. Record raw evidence and limits.
