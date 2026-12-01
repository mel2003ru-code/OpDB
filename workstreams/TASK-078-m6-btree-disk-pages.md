# TASK-078 — M6 COW disk page storage

Goal: append encoded 4096-byte pages to a **new B-tree-only file**, expose verified page-ID reads and explicit sync. Never overwrite published pages or access LSM/Lens files.

Build one writer/owner lock, allocated nonzero page IDs and checked offsets with overflow protection. Reject unexpected existing file contents, duplicate IDs, truncated/corrupt reads; fail closed on uncertain append/sync errors. Keep unpublished pages unreachable. Include reopening a real file and an independent map of allocated IDs, arbitrary page corruption, truncated-tail and second-owner checks. No root publication yet. Run Python and offline Rust suites.
