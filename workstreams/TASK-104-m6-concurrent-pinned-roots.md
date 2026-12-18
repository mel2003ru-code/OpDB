# TASK-104 — Concurrent pinned root reads

## Goal
Verify that readers of several published B-tree generations remain consistent
while the writer publishes new roots. This is a correctness experiment for the
existing supported Unix API.

## Scope
Add only rust/opdb-core/tests/task_104_concurrent_roots.rs. Do not change
engine code, public APIs, storage formats or existing tests. Use Rust std only,
temporary directories and the public RootPublisher, PinnedRoot and DiskPage APIs.

## Tests and measurement
Publish deterministic generations with distinct page contents. Keep older
snapshots alive on reader threads while the writer publishes further pages.
Use bounded coordination and join every thread. Compare every read against an
independent BTreeMap captured at the corresponding generation. Check that future
page IDs are invisible to older snapshots, that root metadata remains fixed,
and that the writer's directory ownership survives until the final clone drops.
Run the full offline Rust and Python suites. Record generations, readers and
verified reads; do not infer a throughput guarantee from this test.
