# Release Stage A — Issue #226 (owner exception to process-task restriction)

Goal: the first usable read-only Python alpha-release preflight, with
independent negative tests and an inventory. This **is not** a ready
B-tree engine task and must not reorder or consume TASK-078..082.
Owner approved the direction in Issue #226; the separate PR requests
\`owner-approved\` for the process-task exception before merge.

Deliver: \`tools/release_gate.py\`, fresh release-gate tests, and
\`docs/release/ALPHA_STAGE_A.md\`. Only unprotected files; no .github
changes, no new agent, VPS, API or public release.

Acceptance: incorrect or missing candidate SHA, CI names/states, test
evidence, artifact checksums and version cause preflight FAIL; even full
synthetic green evidence returns HOLD and nonzero process exit. Tests
cover symlink/path escape, corruption, stale/failed checks and full
synthetic evidence. Existing Python regressions and \`cargo test --offline\`
run through current PR CI; do not merge without green exact-head CI and
owner-approved exception. No protected workflow changes this stage.
