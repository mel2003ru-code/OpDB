# Issue #226 Stage C2 — reviewed GitHub experimental prerelease

The one-time alpha-only owner approval is recorded by the explicit
owner-approved label of the merged PR referenced in ALPHA_POLICY.json.
The scope is strictly experimental Rust LSM on Ubuntu Linux x86_64.
No SQL, on-disk compatibility, production, cross-platform or power-loss
guarantee; no VPS or production deployment.

The existing GitHub Actions push-to-main dry-run first builds and
qualifies the exact candidate SHA. The read-only C1 readiness job
checks the authenticated live GitHub CI, exact main, SHA256 artifacts,
four process-kill/corruption/failure-injection scenarios, approved
policy PR and no open release-blocker issues. Missing data means HOLD.

Only downstream publish-alpha gets contents:write. The job rechecks
the live gate under its own token, rejects stale tags, unresolved
drafts, orphan tags and future publication timestamps, and supports
same-SHA idempotency. Owner decision 2026-12-22: at most
`max_alpha_per_utc_day` (1) alpha prerelease may be published per UTC day;
a second qualifying candidate on the same day is a HOLD, and a release is
meant for gated milestones only. Only v0.1.0-alpha.N prerelease tags can be made.
It creates a draft, uploads archive, SHA256SUMS, build manifest and
qualification report, requires GitHub asset SHA256 digests to match
and only then publishes as prerelease with make_latest false.

Separate audit-public-download uses contents:read; it independently
downloads the published GitHub Release, checks tag and SHA256, extracts
the verified Linux CLI, and runs init/put/get/scan/delete/get in
separate processes. It records audit evidence in GitHub Actions.

No separate AI agent, API subscription, VPS or production data used.
Any red CI, wrong SHA, failed fault probe, blocking issue, missing
owner policy or GitHub permission causes HOLD; no bypass of controls.
