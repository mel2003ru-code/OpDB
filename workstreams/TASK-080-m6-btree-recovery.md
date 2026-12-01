# TASK-080 — M6 B-tree reachable-page recovery

Goal: on reopen, load the published manifest and verify the referenced root and complete reachable COW page graph before permitting reads/writes. Never reset a damaged published store to empty.

Test bad manifest/page CRC, wrong IDs, missing/truncated pages, cycles, wrong child count, generation overflow, orphan handling and kill/abrupt termination at each durability step, including real subprocess kill. Compare each acknowledged EveryBatch operation to a separate durable Python/Rust model after restart; unknown outcomes are fail-closed. Preserve files for diagnosis on corruption. No MVCC or WAL.
