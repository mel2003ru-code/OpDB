# M6 · Verified LSM point reads

Use release builds of the parent and candidate, Rust std and Python 3 on Linux.
Set TMPDIR to an executable directory on the test volume. From the candidate root
run the following with BASE pointing at a separate clean checkout of the parent.

```sh
cargo build --offline --release --lib --manifest-path "$BASE/rust/opdb-core/Cargo.toml"
cargo build --offline --release --lib --manifest-path rust/opdb-core/Cargo.toml
python -m experiments.bench.lsm_verified_reads \
  "$BASE/rust/opdb-core/target/release/libopdb_core.rlib" \
  rust/opdb-core/target/release/libopdb_core.rlib > runs.csv
```

An optional third library built from d93a11c4834711b1cb067f5b0d287a34958e0b54
adds the previous lowest-index prototype with the same 4 MiB budget.
Use 15 rounds per width. The order rotates and reverses. Each process starts
a fresh store with EveryBatch, seed 1 and 100 batches of 1,000 records.
Timings cover whole phases in ns. Each read phase follows an ordered model
check which warms the OS cache. After compaction and reopen, 2,000 random
reads precede 2,000 reads among 32 keys without a cache reset. Two mixes
each have 200 operations, with 10 and 100 synchronous writes respectively.
Retain all rows and compare medians and ranges for each width and phase.
Target a 50% reduction in compacted random read time at 256 bytes with
no bulk insert regression. Keep negative outcomes. CPU, peak RSS and I/O
include model checks and setup. The cache charge covers retained byte and
offset buffers. Map, queue and allocator overhead are additional.
