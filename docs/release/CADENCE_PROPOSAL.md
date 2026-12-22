# Proposal: alpha release cadence and publication rules

- Date: 2026-12-22
- Status: **ACCEPTED 2026-12-22 — owner chose: at most one alpha release per
  day and only at gated milestones** (decision in
  [issue #340](https://github.com/mel2003ru-code/OpDB/issues/340)). The rules
  below are kept as the agreed text. Implementation: `cadence_hold()` in
  `tools/alpha_release_publish.py` enforces `max_alpha_per_utc_day` (set to 1
  in `docs/release/ALPHA_POLICY.json`); "gated milestone" remains the owner's
  release-gate decision, not an automatic rule.

## Current state (observed)

The repository publishes GitHub prereleases `v0.1.0-alpha.N`. 2026-12-19 to
2026-12-22, alphas.28–37 appeared: roughly one every 2–4 hours, each carrying
the header "EXPERIMENTAL Rust LSM only (Linux x86_64)" and a source SHA. That
cadence makes the Releases page unreadable and turns the release gate into a
timestamp counter rather than a gate.

## Problem

Releases are marketing assets and trust anchors. An alpha-per-cycle rhythm
(a) hides real releases among noise, (b) trains readers to expect a new
number, not a new guarantee, and (c) makes rollback harder because nothing can
be pinned as "the known-good release".

## Proposed rules (proposal, not a decision)

1. **At most one alpha release per day**, and only when main is green on the
   release gate.
2. **Released only at gated milestones** — meaningfully merged work (e.g. a
   new M6 stage with a benchmark, a new documented recovery boundary) — not
   on every cycle.
3. **Each release must carry the stage evidence** (dry-run archive, manifest,
   failure-probe evidence) — the existing release gate already enforces the
   artifact checks; the cadence rule adds the timing discipline.
4. **Rollback and pin policy is explicit**: one `known-good` alpha per stage,
   recorded next to the ALPHA_POLICY.json entry, with the source SHA.
5. **No auto-publish on failure of anything**; alpha releases stay
   prereleases and never carry "supported" language.

## What it would take to change in this repository

- `.github/workflows/alpha-release-gate.yml` — cadence gate (protected path;
  owner-approved label required).
- `docs/release/ALPHA_POLICY.json` — a cadence and known-good section.
- The Releases page on the repository itself.

## Owner questions

1. One alpha per day, or **no automatic alphas at all** until the owner
   considers a stage stable?
2. What exactly is a "gated milestone" for the first stable alpha?
3. Is pinning one `known-good` alpha per stage wanted?
