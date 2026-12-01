# Research runs inside the controller cycle

Research does NOT run as a second scheduler and spends no GitHub Actions minutes. The VPS controller (the one
conductor of the development cycle) runs it at the end of a cycle, one run at a time, so heavy runs can never overlap
with task builds.

## How a run works
1. When due (default every 60 minutes) and the host is healthy, the controller reads `research/hypotheses.json` from
   the current `main` and takes the next runnable hypothesis (round robin).
2. It renders the hypothesis template (`research/rust/*.rs.tmpl`) with a fresh seed (derived from the `main` SHA and a
   counter), drops the generated test into the snapshot and runs it in the existing isolated Rust sandbox:
   `cargo test --offline`, no network, CPU/memory limits, 570 s timeout. Only numbers and a 40-hex SHA are substituted.
3. The test prints ONE JSON line: hypothesis, engine, result, commit, seed, configuration, evidence counters, the
   reproduce command and the limits of the claim. The controller keeps it in its state and, in `publish` mode, updates
   one marked comment of Issue #43 in place (no duplicates, nothing is committed to `main`).

## Rules for results
- `PASS` means only: no mismatch found on these seeds in this configuration. It is not a proof.
- No result line means `ERROR`, never `PASS`. A direction without an implementation is `NOT_IMPLEMENTED`.
- A `FAIL` is a finding: it carries the SHA, the seed and the exact command that reproduces it. A person turns it into a
  backlog task; the controller does not create tasks or issues from research.
- Rust and Python (SQLite) results are reported separately.

## Running a hypothesis by hand (throttled: the VPS is shared)
```
python3 render_research.py r_rust_01.rs.tmpl rust/opdb-core/tests/research_r_rust_01.rs 11 20000 24 <40-hex main SHA>
cd rust/opdb-core
nice -n 19 cargo test --offline --test research_r_rust_01 -- --nocapture
```
On a shared server also use a CPU quota (for example `systemd-run --scope -p CPUQuota=20%`). To prove the harness can
fail, set `INJECT_MODEL_FAULT` to `true` in the rendered file: the run must end in `FAIL`.

## Controller switches
- `/var/lib/opdb-agent/research.mode`: `dry` (default: record and log only), `publish`, `off`.
- `/var/lib/opdb-agent/research.disabled`: kill switch without a restart.

## Adding a hypothesis
Add an entry to `hypotheses.json` (id `R-<AREA>-NN`, `engine`, `template` under `research/rust/`, `test_name`
`research_...`, `ops` 100..200000, `keys` 1..64) and the template with the placeholders `__SEED__`, `__OPS__`,
`__KEYS__`, `__SHA__`, each exactly once. Check the template by hand first, including the fault-injection run.

## Hypotheses
- `R-RUST-01`: the Rust store equals a `HashMap` model under random put/delete, clean reopens and torn-tail cuts of the last record.
- `R-RUST-02`: corrupting ANY single byte of a store file is never silent. Every byte of a generated file is corrupted in turn;
  the damaged copy must open as `BadMagic`, `UnsupportedVersion`, `Corrupt` at the exact record offset, or as a truncated tail
  holding exactly the contents before that record. An `Ok` with other data is a FAIL. First run: 3670 bytes, 12 header errors,
  2755 `Corrupt`, 903 truncated tails, 0 violations.
- `R-RUST-04`: B-tree insert/replace, point read and inclusive range scan against an independent `BTreeMap` oracle; maps only to R03/R10.
- `R-RUST-05`: deterministic B-tree point and inclusive range latency distributions, with oracle validation outside timed sections; maps narrowly to R08 and is not a storage or production benchmark.
- `R-RUST-06`: bounded Rust B-tree upsert/delete workload comparing test-only incremental tenant sums and repeated scan aggregates to a full `BTreeMap` oracle; contributes partial R01 evidence and is not a native Lens.
- `R-PY-01`: `NOT_IMPLEMENTED` (Python Lens against an SQLite/dict oracle).

## Rust Core mapping for R01–R10

`R-RUST-04` is the first runnable Rust Core adapter. It checks the in-memory B-tree's insert/replace, point-read and bounded-range behavior against an independent `BTreeMap` and maps narrowly to R03 and R10. The full capability map, including unsupported Rust topics, is in [RUST_RESEARCH_MAP.md](RUST_RESEARCH_MAP.md). Existing Python/SQLite probes are retained as a separate engine result; an unsupported Rust capability is `NOT_IMPLEMENTED`, never a Rust `PASS`.

- R-RUST-07: bounded Rust LSM logical WAL/SSTable byte accounting through updates, flush and compaction; this is not physical I/O. See TASK-070.
- R-RUST-08: bounded Rust B-tree point/range and update observations versus linear scan; this is not adaptive index selection or a native Lens. See TASK-071.
- R-RUST-09: dynamic Rust B-tree secondary-index lifecycle model with create/drop/rebuild and per-step oracle checks; test harness only, not an engine optimizer. See TASK-072.
- R-RUST-10: oracle-checked Rust B-tree lookups drive bounded FIFO/LRU models over synthetic key groups; not a real engine page cache. See TASK-073.
- R-RUST-11: bounded synthetic phase-change prediction/admission decisions checked against independent prefix recomputation; not an engine optimizer, Reflex control, or SSD prefetch. See TASK-074.
