# TASK-081 — M6 persistent B-tree operations

Goal: integrate get/insert/update/delete/ordered range into the on-disk COW tree using published roots, without rewriting committed pages. Existing in-memory B-tree semantics are the reference, not the persistence implementation.

Use a single owner and writer; EveryBatch acknowledgement strictly after durable publication. Independent std::collections::BTreeMap traces must cover split/root changes, replacement, deletion/merges, binary keys, empty values, batches and restart at every step. Test crash during modifications and verify only acknowledged operations remain guaranteed; no silent data loss on corrupt pages. No SQL, snapshots, shared files or performance claim.
