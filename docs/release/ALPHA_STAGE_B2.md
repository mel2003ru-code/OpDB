# Issue #226 Stage B2 — Experimental Rust LSM CLI

**NOT A RELEASE.** These commands are only for a Linux x86_64
experimental LSM candidate. They do not change the LSM or B-tree
storage algorithms, imply SQL support or grant format compatibility.

\`\`\`bash
cd rust/opdb-core
cargo build --offline --release --example alpha_cli
CLI=target/release/examples/alpha_cli
"$CLI" init /tmp/opdb-alpha-demo
"$CLI" put /tmp/opdb-alpha-demo 616263 00ff
"$CLI" get /tmp/opdb-alpha-demo 616263
"$CLI" scan /tmp/opdb-alpha-demo 61
"$CLI" delete /tmp/opdb-alpha-demo 616263
"$CLI" get /tmp/opdb-alpha-demo 616263
\`\`\`

All keys/values/prefixes are hexadecimal byte sequences. The commands
return \`OK\`, \`VALUE <hex>\`, \`NOT_FOUND\`, or ordered
\`ENTRY <hex-key> <hex-value>\` lines ending in \`END\`.
Each command opens and replays the LSM with \`SyncPolicy::EveryBatch\`,
then closes before reporting success; subsequent invocations exercise
reopen. Independent seeded Rust tests compare state to \`BTreeMap\`.

This is a convenience CLI, not an approved durable alpha release.
Still required: exact-SHA and downloaded-binary qualification,
error/fault/corruption and process-kill tests for the release candidate,
supported filesystems, dependency/toolchain pin, genuine trusted
CI attestations, blocking-issue gate, owner-approved publishing policy
and verified install. The alpha workflow continues to produce a
benchmark-only dry-run until a separately reviewed Stage B3 patch.
