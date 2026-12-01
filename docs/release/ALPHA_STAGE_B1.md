# Issue #226 — Stage B1: candidate dry-run, not a public release

**HOLD: GitHub Release publication is disabled by design.** This new
workflow has only repository \`contents: read\`, never receives release
secrets, never creates a tag and never uses an endpoint that publishes a
GitHub Release. It does not activate the historical Foundry launch gate.

The job checks out an immutable exact commit SHA without credentials;
manual \`workflow_dispatch\` runs require \`main\` and an exact SHA matching
the checkout. PR runs use the exact PR head. The runner is Ubuntu 24.04
Linux x86_64, Python 3.11, Rust toolchain 1.100.0, Cargo dependencies
offline. Full Python regression tests and \`cargo test --offline\` run
before \`cargo build --offline --release --example lsm_bulk\`.

The internal tar.gz is built with zero timestamps, stable order, no
symbolic links, normalized ownership and permissions. Its manifest
records the exact commit, compiler, size and SHA-256. The verification
step checks the SHA-256 and scans entries without extracting archive
members. The sample \`lsm_bulk\` is an experimental **benchmark example**,
not the final installation/put/get/delete/scan CLI or approved engine.
The archive is downloadable from GitHub Actions for seven days only.

The job deliberately calls the Stage A release gate with missing
attestation and verifies \`HOLD\`, \`publish_authorized=false\` and
exit code 2. Passing this job is not evidence that alpha can ship.

Negative tests reject stale SHA, changed archive bytes, forged
authorization, missing binary, repeated member names, traversal, links
and malformed manifest.

**Protected file review:** \`.github/workflows/alpha-candidate-dry-run.yml\`
requires a new \`owner-approved\` label on its own PR, separate from the
approval of PR #227, plus exact-head CI and independent review probe.
Do not merge without approval. No B-tree or LSM engine code changes.

Next blockers before even considering Stage C: a documented installable
Rust API or CLI with \`put/get/delete/scan\` and reopen; real kill/
corruption/fail-closed proofs, reproducible exact-SHA build and clean
download verification, owner-approved release policy, independently
authenticated CI evidence and blocking issue checks. Stage C must
introduce a separate, owner-approved publication workflow and restrict
write access to its release job. No claim of production/power-failure
durability or SQL completeness.
