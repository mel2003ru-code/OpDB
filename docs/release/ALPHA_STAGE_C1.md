# Issue #226 Stage C1 — GitHub-authenticated alpha gate (READ ONLY)

The policy lives in \`docs/release/ALPHA_POLICY.json\`. Its default is
\`enabled=false\`, \`owner_approved=false\`, approval_pr 0. No unattended
release is permitted until an explicit, reviewed, owner-approved PR
changes the policy and makes it independently verifiable via GitHub API.

On a push to main touching Rust engine, candidate tooling or release
files, the exact SHA is built and qualified by the established dry-run
workflow. Only a **successful push/main** completion invokes the
separate **read-only** GitHub-authenticated readiness workflow.
It downloads the actual candidate and qualification from that run,
checks checksum and binary identities, asks the live GitHub API for
the exact successful run ID/SHA, required steps and updated main,
checks the policy's merged owner-approved PR, and refuses any open
\`release-blocker\` issue.

If **any** input is missing, old, contradictory, forged or unsuccessful,
it emits \`decision=HOLD\` and exits nonzero. Even genuine READY carries
\`publish_authorized=false\`: this first step has NO release endpoint,
NO write token, NO tag creation and NO VPS deployment.
It does not accept a caller-supplied JSON declaration of CI success.

Stage C2 must add a separate tightly restricted \`contents:write\` job,
immutable v0.1.0-alpha.N tag handling, draft asset verification before
publish, rate limiting, release logs and independent public download
audit. That stage must not activate until successful C1 checks, owner
approval of the exact alpha policy and complete qualification.

This experimental LSM-only alpha explicitly excludes production,
cross-platform compatibility, SQL and power-loss guarantees. B-tree
TASK-078–082 is a separate ongoing development queue.
