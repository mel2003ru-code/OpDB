# Issue #226 Stage B3 — downloaded experimental CLI candidate

**HOLD: no public release.** This stage upgrades the read-only
Linux-x86_64 GitHub Actions dry-run from a benchmark-only binary to the
experimentally implemented LSM CLI: `alpha_cli` plus `lsm_bulk`.
The candidate includes immutable Rust sources and Apache-2.0 license.

The first Actions job builds both under pinned Rust 1.100.0 on Ubuntu 24.04,
runs full Python regression and `cargo test --offline`, packs a deterministic
tar.gz, checks SHA-256, rejects damaged or unsafe archive contents,
and uploads a seven-day internal GitHub Actions artifact.

A **second GitHub Actions job** downloads those actual bytes using the
pinned `actions/download-artifact`, verifies exact SHA + artifact checksum
+ required manifest fields, extracts into fresh scratch, and runs
`init -> put -> get -> scan -> delete -> get` as separate CLI processes.
It reports `DOWNLOADED_CLI_REOPEN_PASS` after successful reopen checks.

Existing Stage A release gate still returns `HOLD` with exit 2,
`publish_authorized=false`. No write permission, no GitHub Release
publication or external production installation is performed.

Protected .github workflow and existing Python test file need a fresh
`owner-approved` label for this PR, exact-head CI and independent probe.
This work does not touch the active TASK-078 B-tree implementation.

Release remains on HOLD pending additional crash/corruption/failure
injection and independently verified exact-SHA CI release attestations,
blocking issue verification, owner-approved immutable prerelease-only
publisher and post-publication installation/checksum validation.
