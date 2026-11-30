# R-RUST-03 — whole-LSM model-based fuzz (experimental)

Hypothesis: after every completed batch, flush, compaction, reopen or simulated interruption, visible keys and values equal an independent BTreeMap updated only by the input operations. A counterexample rejects the hypothesis.

Reproduce from rust/opdb-core: cargo test --offline --test task_l13_model_fuzz -- --nocapture. Defaults: 20 seeds, 150 steps each. Replay one seed with OPDB_FUZZ_SEED=<seed> OPDB_FUZZ_COUNT=1. The oracle self-test must reject missing, reordered and incorrect entries. Record exact Git SHA, toolchain, seed, count, elapsed time, stderr and exit status; missing execution is NOT_RUN, not PASS. A model test is not a power-loss proof. Known WAL and concurrent-open defects remain separate acceptance blockers.

The default seeds and operation counts are bounded for ordinary CI; larger runs require a controlled runner. No results claimed until executed.
