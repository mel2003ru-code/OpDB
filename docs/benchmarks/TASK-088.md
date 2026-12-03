# TASK-088: unchanged page bytes, paired codec and durable replacements

## Scope and reproducibility

Measured on the office laptop in Ubuntu 24.04 WSL2, Ryzen 5 5500U,
Rust 1.100.1, Linux limited to 4 GiB / 2 CPUs. The measurement service had
800 MiB / 100% CPU limits, no network and no credentials. Shared Windows/WSL
noise and CPU throttling apply. No concurrent heavy test service was running.

The before tree is main `3ac9bf4df03cf173560da31bfdbc72290107aced`; the after
tree is `e3ab7b652c7c56d5bd0e859512e2886d913a08c1`. Later commits add only
tests, the harness and evidence; the measured production codec is unchanged.
The raw codec report records both codec SHA256 values, script/driver hashes,
compiler arguments, actual commands, order and all samples. Compilation is
excluded. Each fresh process encodes and decodes 2,000 alternating leaf and
binary branch pages; the implementation is the actual checked-out module.
Both implementations are compiled with the same `rustc -C opt-level=3`.

From a directory containing two clean checkouts named `old` and `new`:

```sh
python3 new/experiments/bench/task_088_crc32.py --old old --new new \
  --pairs 15 --iterations 2000 --fixture golden.bin --output codec.json
cd new/rust/opdb-core
cargo build --offline --bin task_082_btree
cd ../..
python3 experiments/bench/task_082_btree_sqlite.py \
  --binary rust/opdb-core/target/debug/task_082_btree --replacement \
  --rounds 15 --rows 180 --seed 87021 --value-sizes 16 256
python3 experiments/bench/task_082_btree_sqlite.py \
  --binary rust/opdb-core/target/debug/task_082_btree --replacement \
  --rounds 15 --rows 72 --seed 88119 --value-sizes 32
```

The fixed fixture was emitted by the pre-change binary and compared byte for
byte with the new encoder, then checked using Python zlib. Its SHA256 is
`42f03f60caf8fd25a9f3eb57f8aaa70a92c8330e167ec4e27977d603a74be6f2`.
The new test independently reconstructs its header and bitwise checksum,
compares the frozen file, and flips each of all 32,768 page bits.

## Observations

Codec medians for 2,000 operations (15 fresh alternating pairs):

| Actual codec | Encode ms | Decode ms |
| --- | ---: | ---: |
| Old bit loop | 16.448 | 17.429 |
| Compile-time table | 17.239 | 17.417 |

This optimized-profile run **does not demonstrate a codec speedup**. Encode
was about 4.8% slower; decode was essentially unchanged. Compiler optimization,
shared-host noise and limited workload prevent broad conclusions. The table
is retained as a bounded, bit-identical implementation with honest negative
evidence; no durability or validation work was removed.

The replacement workload uses debug Rust, EveryBatch sync versus Python
SQLite WAL/FULL, matching TASK-087's operation and durability settings.
All 15 pairs per size check counts and digests against the independent model.
See raw replacement reports for medians, individual calls and page counts.
These are different host/compiler observations from the earlier CI dataset,
which remains in `TASK-087-raw.json`; they are not a before/after speedup.
The release codec benchmark and debug durable workload are distinct studies.
No claim of superiority over SQLite is supported by this run.

## Verification

On measured HEAD e3ab7b6, the ordinary parallel Rust suite and all Python
unittests passed. TASK-081's nine parallel tests passed 100 complete repetitions.
The earlier CI `Storage(Busy)` at manifest reopen was not reproduced; this PR
does not claim to fix locking or change existing tests. A separately authored
disposable probe passed 93 new leaf/branch cases, zlib, real PageStore writes,
sync/reopen and refusal of a second owner (probe SHA256
`bbb4b0cd7cf0e829d3090616a67a165edd315c9c2a6b7847357ca1d9b92c23c1`).
Final exact-HEAD full tests and CI remain mandatory before merge; this document
alone is not evidence that a later HEAD has passed.
