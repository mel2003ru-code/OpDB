# TASK-074 — Rust R05 synthetic prediction admission probe

Goal: transfer the existing deterministic R05 phase-change workload and confidence/cost guard into a Rust research harness, without representing it as an engine feature.

Workload: run 800 events by default, with deterministic stable phases followed by seeded random events; retain the last 32 events, begin decisions after 8 observations, and model admission only when confidence is at least 0.8 and the assumed net-gain expression `confidence * 4 - (1 - confidence) * 7 - 1` is positive. Report attempts, admissions, rejections and admitted wrong predictions.

Required checks: register `R-RUST-11` within controller bounds; render the four standard placeholders to the committed fixture; compare every live decision and aggregate counter with a separately implemented prefix-scan oracle; include reference-fault and invalid-bounds controls; show both admission and rejection branches; run Python unit discovery and `cargo test --offline` in exact-head CI.

Acceptance: emitted JSON includes seed, commit SHA, workload configuration, decision counters, independent check count, and explicit limits. Reference fault and invalid bounds must fail with actionable diagnostics.

Limits: partial R05 evidence only. Workload and thresholds are synthetic and cost coefficients are assumptions. This is not a Rust query optimizer, engine predictor, Reflex control, SSD prefetch implementation, or production performance measurement. No dependencies or production changes.
