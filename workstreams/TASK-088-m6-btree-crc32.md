# TASK-088 — M6 faster CRC32 without weakening persistent page verification

## Goal
Reduce CPU work in persistent B-tree page encoding and decoding while preserving
every on-disk byte and every validation. TASK-087 recorded 225–228 ms median
per 20 durable replacements in debug Rust versus about 3 ms in Python SQLite
on a shared CI host. Those are current-implementation results, not a profile
of individual components or a before/after comparison. The bit-at-a-time
CRC32 loop in the 4096-byte page codec is a concrete optimization candidate.

## Implementation
- Replace the bit-at-a-time page CRC32 with a standard-library-only,
  compile-time 256-entry lookup table for the identical reflected IEEE
  polynomial 0xEDB88320, initial/final XOR and checksum byte range.
- Keep the existing CRC offset, byte order, page format, version, encoding,
  validation, reads, durability, and locking unchanged. No cached validation,
  skipped checks, unsafe code, dependencies, manifest changes or disk-format
  migration. The old algorithm may remain in an independent new test.
- Do not eliminate the full-tree read in the existing-key replacement path
  here: that read incidentally detects CRC errors on off-path pages. Evaluate
  count caching and its corruption-detection implications separately.
- Scope only the persistent B-tree page codec and new tests/benchmark
  evidence. Preserve LSM, Lens and protected files.

## Acceptance
- Compare actual encoded page CRC against an independently implemented
  bitwise IEEE reference for varied valid leaf/branch pages, binary and empty
  keys/values, page-boundary payloads, and deterministic random seeds.
- Compare complete encoded page bytes with a pre-change golden fixture, and
  decode unchanged old-format bytes. Independently validate a standard
  reference vector (CRC32("123456789") == 0xcbf43926) and compare with Python
  stdlib zlib.crc32 on actual page bytes. Verify all malformed/corruption
  checks remain active; flip bits across header, payload, padding and checksum.
- Demonstrate real paired encode/decode timings for the old reference and
  new implementation under the same compiler profile/host, alternating
  order, at least 15 fresh pairs. Preserve raw samples, medians, input sizes,
  code SHA, machine metadata, and exact commands. Report negative results.
  A CRC microbenchmark is not an end-to-end SQLite comparison.
- Re-run TASK-087 replacement workload with 15 pairs per size; keep both
  raw datasets and disclose different hosts/profiles. Do not claim a
  before/after speedup from incomparable runs.
- Full exact-HEAD Python unittest and cargo test --offline, protected-files
  PASS and independently authored different-seed review probe required.
