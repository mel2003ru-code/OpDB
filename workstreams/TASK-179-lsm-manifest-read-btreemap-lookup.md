# TASK-179 — M6 LSM manifest read: falsifiable hypothesis on per-entry BTreeMap lookup cost

## Goal
Test whether read_manifest's per-entry work is dominated by a BTreeMap lookup or allocation rather than by byte decoding. The current read_manifest decodes each ManifestEntry into a Vec and returns it; a hypothesis is that a caller-visible cost (e.g. duplicate-name detection or entry lookup) is paid per entry via a BTreeMap. Bounded experiment: build manifests with 1, 100, 1000, and 5000 entries via write_manifest, then time read_manifest over 200 iterations each, recording median nanoseconds per entry. Falsify the hypothesis if per-entry time is flat across sizes (no superlinear growth) or if the BTreeMap path is not exercised. Failure cases: corrupt magic, bad CRC, truncated body, and count mismatch must still return the existing errors unchanged; no format or public API change.

## Scope
Existing source allowed: No engine files. Add only rust/opdb-core/tests/task_179_lsm_manifest_read_btreemap_lookup.rs. Preserve public contracts, storage format and existing tests. Use Rust std and temporary directories. Do not modify protected files.

## Acceptance
Add a Rust integration test that uses only public APIs: write_manifest(dir, &entries) then read_manifest(dir) for entry counts 1, 100, 1000, 5000, asserting the returned Vec equals the input and that a BTreeMap built from the returned entries has the same length and key order. Assert read_manifest still returns Error::BadMagic for a corrupted magic byte, Error::Corrupt for a flipped CRC byte, and Error::Corrupt for a truncated body. Record per-entry median timing for each size and assert the 5000-entry per-entry cost is within 2x of the 100-entry per-entry cost (falsification threshold). No changes to manifest format, public signatures, or protected files.

## Measurement
Observable through public write_manifest/read_manifest only: median nanoseconds per entry for 1, 100, 1000, 5000 entries over 200 iterations, plus equality of returned Vec and BTreeMap length/order, plus the three error cases. Hypothesis is falsified if per-entry cost grows more than 2x from 100 to 5000 entries or if any error case changes.

Run full offline Rust and Python suites. Record raw evidence and limits.
