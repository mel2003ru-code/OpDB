# TASK-062 — M6 L13 whole-LSM differential research

Goal: reproducible model verification against independent BTreeMap, including batch writes, deletes, point reads, full/prefix scans, bounded scans, flush, compaction, reopen and simulated interruption. Publish R-RUST-03 template. No storage format changes.

Acceptance: ordinary Python/Rust regression; 20 deterministic seeds × 150 steps; actual rendered research template positive run and deliberately incorrect-model negative run rejected; fixtures verified against template; additional separately authored independent review probe. Report executed seeds/steps and limitations. Model results are not physical power-loss evidence.