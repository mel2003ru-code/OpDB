# TASK-088: unchanged page bytes, paired codec and durable replacements

## Scope and reproducibility

Measured on the office laptop in Ubuntu 24.04 WSL2, Ryzen 5 5500U,
Rust 1.100.1, Linux limited to 4 GiB / 2 CPUs. The measurement service had
800 MiB / 100% CPU limits, no network and no credentials. Shared Windows/WSL
noise and CPU throttling apply. No concurrent heavy test service was running.

The current before tree is main `1ccd276333e17b1a37a1a7c0af29f3e19990adc6`; the after
tree is `63fd41ea3683accfa5f41c965b53019d1b64743a`. Both include TASK-089's
explicit lifetime lock release. Later commits add only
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
| Old bit loop | 16.316 | 17.612 |
| Compile-time table | 16.689 | 17.330 |

This optimized-profile run **does not demonstrate a codec speedup**. Encode
was about 2.3% slower; decode about 1.6% faster. Compiler optimization,
shared-host noise and limited workload prevent broad conclusions. The table
is retained as a bounded, bit-identical implementation with honest negative
evidence; no durability or validation work was removed.

Earlier pre-lock-fix measurements (main 3ac9bf4 versus e3ab7b6, encode
16.448/17.239 ms, decode 17.429/17.417 ms) remain in `TASK-088-prelock-*.json`.
Those data also showed no reliable general speedup. The updated driver includes
the private lock module in both standalone codec builds where present.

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
TASK-089 separately reproduced the duplicate-descriptor lifetime-lock failure
with two deterministic regressions and fixed it in #255. Its ordinary parallel
suite, ten repeated TASK-081/086 runs and independent probe passed before merge.
Final exact-HEAD full tests and CI remain mandatory before this CRC merge; this document
alone is not evidence that a later HEAD has passed.
