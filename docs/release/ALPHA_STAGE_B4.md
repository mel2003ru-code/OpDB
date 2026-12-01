# Issue #226 Stage B4 — qualified candidate process-kill/corruption probes

**No public release.** This stage tests the actual downloaded
Linux x86_64 Rust candidate with a second GitHub Actions job.
It executes four bounded, independent failure scenarios:

1. Run a test-only writer in the downloaded archive, fsync each
   \`EveryBatch\` write, read 12 sequential ACK lines, issue a real
   \`SIGKILL\` **before the normal Db.close** and independently compare
   all acknowledged key/value pairs to the reopened CLI's full scan.
   The unacknowledged last write may or may not be present.
2. Flip a bit in the trailing CRC of a live WAL. Require a nonzero
   exit rather than missing data or success, and confirm the failed
   open does not modify damaged WAL; restore bytes and reopen.
3. Append an incomplete WAL record; require subsequent writes
   to fail without changing the corrupted file; old value readable.
4. Set the WAL file to read-only as a non-root runner; require a
   write refusal and persistence of the previously acknowledged data.

The test-only worker is shipped in the seven-day internal artifact
alongside the actual Rust CLI and SHA256-verified source tree. The
qualification script emits a deterministic JSON report in a
separate seven-day Actions artifact and **always keeps**
\`publish_authorized=false\`. A failure gives nonzero exit and stops
the job. These are Linux process crashes and bounded I/O faults,
**not** proof against power loss, every possible filesystem,
concurrency anomaly, kernel bug or production deployment.

\`Stage A\` still reports unconditional HOLD. The new workflow and
changes to existing archive tests remain protected and require
a valid \`owner-approved\` label and exact-head independent CI.
Do not touch B-tree TASK-078 or publish on qualification PASS.
