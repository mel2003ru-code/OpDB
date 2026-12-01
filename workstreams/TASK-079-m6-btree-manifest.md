# TASK-079 — M6 atomic B-tree root publication

Goal: add a B-tree-only versioned manifest (generation, root page ID, checksum) whose atomic replacement publishes complete COW pages, with EveryBatch semantics.

Persist in this exact order: write new pages -> data fsync -> create/write temporary manifest -> temp fsync -> atomic rename -> parent directory fsync. Reject unknown versions, torn/truncated/bad checksums and uncertain outcomes. Poison writer on errors after publication may have begun, prohibit acknowledged writes unless full sequence succeeds. Verify syscall boundaries/failure injection and reopen result against independent model. Do not edit LSM or claim support for filesystems lacking durable rename/dir sync.
