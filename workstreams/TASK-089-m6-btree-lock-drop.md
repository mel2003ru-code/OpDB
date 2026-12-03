# TASK-089 — release B-tree lifetime locks at logical owner destruction

Goal: remove transient false Busy on reopen caused by duplicate/inherited
open file descriptions retaining a flock after the owning Rust object closes.
CI on TASK-088 failed in TASK-081 and TASK-086 at manifest reopen. Preserve
exclusive ownership while the owner is alive and all durability checks.

Implement a private std-only acquired-lock guard for B-tree page and manifest
handles. Explicitly unlock on Drop, only in the acquiring process; then close
the descriptor. Wrap only a successfully acquired exclusive lock. Keep pages
dropped before manifest ownership, including error/unwind paths. No retries,
sleeps, weakened tests, fork-use API, dependencies, public API or disk changes.

Before implementation reproduce both failures with deterministic safe
File::try_clone unit tests using the real private page/manifest handles.
After Drop reopen must succeed with the duplicate still alive; closing the
old duplicate must never release the next owner's lock. Check real bytes,
normal second-owner rejection, error/unwind cleanup, process lifetime and
the unchanged ordinary parallel Rust suite (especially TASK-081/086).
Run all Python tests, independent extra probe and exact-HEAD green CI.
No throughput claim; measure repeated parallel regression outcomes.
