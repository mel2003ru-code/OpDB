# TASK-129 — M6 native B-tree cache cost study

## Goal

Test whether choosing a page-cache policy based on observed workload can outperform fixed FIFO and LRU in the persistent Rust B-tree after accounting for the cost of the decision. This is a research experiment on the native engine, not a change to the storage format or public cache contract.

## Scope

Use the existing persistent B-tree APIs and cache instrumentation. Measure fixed no-cache, FIFO, LRU, and one bounded adaptive decision rule on equal data and phase-changing point and range workloads. First identify what the current API exposes and avoid a synthetic model in place of native reads. Keep the candidate rule outside the engine until its benefit and correctness are demonstrated. Use a separate `BTreeMap` as the data oracle and preserve old pinned roots across phases.

Record the hypothesis before running, the control policies, the decision and maintenance costs, page reads, misses, memory, latency distribution, workload seeds, exact SHA, machine, raw measurements, and negative outcomes. Repeat on at least two working-set sizes, including one larger than the configured cache. Do not infer production benefit from a single seed or from cache-miss counts alone.

## Acceptance

Every policy returns the same results as the independent oracle, including after reopen. The report includes raw per-phase results and the total cost of the adaptive rule. It distinguishes a native measurement from earlier R-RUST model experiments. Decide whether to proceed to a separate bounded engine change, revise the hypothesis, or stop. Existing tests and public contracts remain intact, and required PR checks pass.
