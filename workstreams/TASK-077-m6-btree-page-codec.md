# TASK-077 — M6 persistent Rust B-tree page codec

Goal: create real versioned, fixed 4096-byte on-disk B-tree page bytes, independently of existing LSM/Lens. Owner approved the format on 2026-12-01.

Implement a standard-library-only module in rust/opdb-core with public encode/decode; LE numbers, magic/version, CRC32 over page bytes, strict bounded size/count parsing, canonical zero padding, sorted unique byte keys, valid leaf/internal child counts and nonzero page IDs/generation. Reject oversized, truncated, unsupported, corrupt and structurally invalid input without panic or silent truncation. No publication or durability promise in this task.

Tests: independent std::collections::BTreeMap oracle with binary and empty values; internal and empty leaf; complete one-byte corruption sweep, malicious lengths/counts and CRC-resealed structurally invalid pages; **real** file write, sync, close, reopen and read. Run ordinary Python unittest and cargo test --offline. Record actual results/machine, do not claim tests not run.

Acceptance: working codec and passing model/corruption/file tests; Rust tests and Python regressions green; ≤~600 new lines, no protected files, no new dependencies. This is the first slice, not yet a persisted database.
