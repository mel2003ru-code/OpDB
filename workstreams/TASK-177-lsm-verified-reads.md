# TASK-177 — M6 verified LSM point reads

Owner-directed work on the Rust alpha. Target repeated reads and the measured cost of checking immutable blocks. Keep this as one implementation PR.

## Scope

- Keep the data format, write path, WAL, durability, CRC polynomial and full entry validation unchanged.
- Accelerate the read-side checksum. Preserve the existing standalone table cache API. Point hits must borrow the validated block and copy only the selected value.
- Expose an opt-in byte budget on Db, shared across all SSTables. Default and reopen start disabled. Invalidate retained buffers on configuration and table set changes. Scans and compaction through Db must still validate their input.
- Production changes are limited to rust/opdb-core/src/lsm/{db,sstable}.rs. Add tests and the paired driver in experiments/bench. Standard library only.

## Acceptance

1. Compare checksum to the bitwise writer over unaligned tails, empty input and block boundaries. Reject malformed entries after an early match.
2. Check against an independent ordered model. Include eviction, multiple tables, empty values, deletes, failed reads, compaction, disable, reopen and charged bytes. A scan that detects damage must evict the affected block.
3. Run both complete suites and an independent probe on the exact candidate. Keep old and candidate results, including regressions.

## Measurement

Run 15 alternating triples per size through Db, new directories on the same virtual volume. Use make_rows(100000, 1, width), widths 16 and 256, EveryBatch, batches of 1000, baseline vs candidate default vs candidate with a 4 MiB budget. Report 2000 random and 2000 hot reads, misses, prefix, insert and 95/5 and 50/50 mixes. Check all answers outside timing. Aim to halve compacted random read time at 256 bytes without sacrificing bulk writes. Keep cache opt-in even if hot reads improve.
