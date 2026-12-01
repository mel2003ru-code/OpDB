# Issue #226 — release alpha, Stage A (inventory / read-only HOLD gate)

**Status: NO PUBLICATION, NO PUBLIC RELEASE PERMITTED.** The Stage A script
is a preflight **only**. It does not publish tags, GitHub Releases, or
artifacts and does not use a GitHub token. Even a fully passing preflight
returns \`decision=HOLD\`, \`publish_authorized=false\` and exit code 2.
Caller-supplied JSON and URLs are **not authenticated CI evidence**.

## Current inventory, checked against main on 2026-12-01

- Repository license: Apache-2.0 (\`LICENSE\`); the Rust crate
  \`rust/opdb-core/Cargo.toml\` is version **0.0.1**, not a released 0.1 API.
  Rust crate uses no external Cargo dependencies.
- \`rust/opdb-core/src/lsm/db.rs\` has \`Db::open\`, \`put\`, \`try_get\`,
  \`delete\`, \`scan_all\`, \`write_batch\`, \`close\`; examples
  \`lsm_bulk.rs\` and \`bench_v0.rs\` are **not** a documented stable CLI.
  LSM remains experimental. Candidate selection and supported filesystem
  durability need separate release qualification.
- B-tree: TASK-077 completed a validated 4096-byte page codec. TASK-078
  through TASK-082 remain READY at inspection time: there is **no durable
  root publication / crash recovery / persistent B-tree API yet**.
- CI currently runs Python regressions and Rust \`cargo test --offline\`
  on PRs in \`.github/workflows/handoff-schema.yml\`; protected-path checks
  use \`.github/workflows/protected-paths.yml\`. A successful PR job is not
  automatically a release attestation or pinned artifact certificate.
- \`docs/FOUNDRY_LAUNCH_PROTOCOL.md\` is historical **NOT READY** for
  autonomous production Foundry launch. It must not be used as evidence
  for a GitHub-only alpha, nor silently enabled.

## Release contract to qualify BEFORE Stage B/C

- Experimental \`v0.1.0-alpha.N\` **prerelease only**; Linux x86_64 is the
  proposed first target, not yet validated. No stable format/API or SQL
  claim, no production deployment or automatic installation.
- Choose and document one installable Rust API/CLI with
  \`put/get/delete/scan\` **and reopen**; pin supported Linux/filesystem,
  process-kill guarantees and limitations of power-loss durability.
- Require true independent oracle/differential, corruption, restart,
  kill/crash and I/O-failure safety tests under the exact candidate SHA.
  Confirm no blocking correctness defects; provide benchmarks without
  unmeasured speed claims.
- Require immutable candidate, reproducible build recipe and toolchain,
  complete SHA256 artifact digest, source/license list, release notes and
  independent download/reopen verification.
- Stage B: separate GitHub Actions PR changing **protected .github/**
  workflows, requiring an explicit \`owner-approved\` label and all CI
  checks. Restricted release-job \`contents:write\` only; no agent token.
- Stage C: separate one-time **owner policy approval**; checked tag,
  exact-SHA live CI, immutable artifact, blocking issues, single-use
  idempotent release and audit log. Never replace published releases.
  Any uncertainty = HOLD.

## Stage A executable contract

\`tools/release_gate.py\` accepts \`--candidate-sha\` (exact checkout SHA)
and \`--evidence\` (local JSON); compares SHA with actual \`git rev-parse
HEAD\`, requires schema 1, repo name, \`v0.1.0-alpha.N\`, known PR check
names with pinned SHA/success/run URLs, and five required separately
identified local test-result files, all pinned and SHA256-verified.
File paths must stay inside the evidence directory and not use symlinks.
Absence, corruption, mismatch, failed or stale proof causes preflight FAIL.
Even plausible evidence causes overall HOLD because it is untrusted.

Examples (these **do not** publish anything):

\`\`\`bash
python -m unittest -v tests.test_release_gate_226
python -m tools.release_gate --candidate-sha "$(git rev-parse HEAD)" \
  --evidence /path/to/readonly-evidence.json
# Exit 2 and decision=HOLD regardless of caller-supplied evidence.
\`\`\`

No release workflow has been created or activated. Completing Stage A
does **not** satisfy Issue #226 or authorize any GitHub prerelease.
