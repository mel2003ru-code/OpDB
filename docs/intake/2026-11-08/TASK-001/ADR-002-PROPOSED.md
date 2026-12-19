# ADR-002 — OpDB Safety Protocol / Proof Gate

- **Project:** OpDB Foundry / TASK-001 SAFETY
- **Date:** 2026-11-08
- **Status:** **REVISED RESEARCH RECORD (0.2); original PROPOSED design retained, not an accepted implementation contract**
- **Scope:** safe admission of optional derivative data structures (Lens, secondary indexes, materialized summaries, read accelerators)
- **Priority:** correct, reproducible query results > optimization benefit.
- **Authority:** research proposal, **not** a change to a production OpDB system.


## Revision 0.2 — 2026-12-16: reconciliation and research disposition

**Status:** historical research proposal, revised for the accepted [ADR-001](../../../adr/ADR-001.md) and [ADR-006](../../../adr/ADR-006-trust-boundary.md). This revision records the owner's request to retire the standalone Safety research task; it is **not** an approval of the entire original Proof Gate design, a frozen API, or a verification of current Python/Rust storage. The accepted ADRs and current engine task contracts take precedence over this historical proposal. Sections 0–11 below preserve the original 2026-11-08 research record; their statements about unavailable ADR-001, the original trust policy and future work are historical, not current instructions.

### Current decision and scope

- Source is authoritative; derived structures are optional and disposable. Correctness and recovery of acknowledged Source writes take precedence over optimization. A detected stale or invalid Lens must not answer; use the authoritative path with the same applicable snapshot semantics. If the required Source itself is corrupt or its result cannot be established, report an explicit error rather than fabricate an answer.
- ADR-001 is now available and was reviewed. Its seven required properties remain research/engineering obligations, not proved guarantees. ADR-006 (accepted 2026-11-10) amends requirement 5: **only OpDB API writers are supported**. Direct modification of the database file, WAL, schema, triggers or storage metadata by external processes is outside the threat model. Preserve the journal-forgery counterexample as a boundary test, not a claim that arbitrary external tampering is prevented.
- P0 [#21](https://github.com/mel2003ru-code/OpDB/issues/21) was closed on 2026-11-10 by that explicit owner decision, not by authenticating hostile writers. Engine-owned capture must accompany mutations in the same storage transaction; no SQLite trigger-based capture is required. In the SQLite-backed engine, commit sequence and connection-local data_version mismatch are best-effort detection, followed by Lens invalidation, Source fallback and rebuild as appropriate. These checks are not authentication and do not guarantee detection of every outside change.
- The accepted single-writer assumption means INV-14 is an engine ownership/deployment precondition, not a requirement to defeat a privileged filesystem writer. A caller assertion or digest is not a security boundary. Do not advertise safe unrestricted external writes. Do not reinstate the retired blanket P0 denial for the engine-maintained Lens solely because the original laboratory prototype used it.
- TASK-006 / [PR #41](https://github.com/mel2003ru-code/OpDB/pull/41) is recorded DONE in the live backlog. Its opt-in aggregate Lens uses engine-maintained deltas, transactional commit_seq, publication after successful COMMIT, and invalidation on a version mismatch. Arbitrary historical Lens candidate admission remains distinct. This is a narrower approach than the original background snapshot + journal replay proposal. See [Lens 0.1](../../../LENS_0.1.md) and [TASK-006](../../../../workstreams/TASK-006-lens-0.1.md). Later persisted, numeric and Rust structures have separate task-specific durability, isolation and acceptance contracts; do not infer their correctness from this SQLite model.
- No new global Proof Gate, handoff format, automatic release gate, or parallel Foundry development loop is proposed. Future safety fixes and measurements belong to the live engine queue under [AGENTS.md](../../../../AGENTS.md) and [BACKLOG.md](../../../../workstreams/BACKLOG.md). Do not merge unsafe optimizations or relax existing tests.

### Invariant reconciliation (original IDs retained)

| ID | Current interpretation | Evidence boundary |
|---|---|---|
| INV-01 | Source is the authority for acknowledged writes; Lens is not required for recovery. | Storage-specific durability assumptions; not native ACID proof. |
| INV-02 | Engine-owned capture/delta and Source changes share the relevant atomic transaction; rollback publishes neither. | TASK-006 design; each storage implementation requires its own tests. |
| INV-03 | If a replay stream is used, it must be complete, correctly ordered, tied to generation and transaction boundaries; otherwise reject/rebuild. | Historical row-event stream is not a universal commit LSN; current aggregate need not implement replay. |
| INV-04 | Initial derivation uses a consistent snapshot; validate against independent Source semantics. | Historical prototype tested; no universal content proof. |
| INV-05 | Incremental update must preserve semantic equivalence through all supported mutations. | Inductive obligation, independently test per Lens type. |
| INV-06 | Use only a healthy, valid Lens for the query's visible state and supported semantics, under ADR-006 ownership assumptions. | Version/data_version alone are not semantic proof. |
| INV-07 | Accelerated result equals authoritative result for the same visible snapshot. | Target release-blocking property, not universally proven. |
| INV-08 | Publication has a defined atomic boundary relative to reads and commits. | Current engine contracts determine details; general linearizability unproved. |
| INV-09 | Readers cannot observe partially changed or reclaimed Lens contents; synchronize or retain safe versions. | Immutable publication was the original model, not mandatory representation for every later engine. |
| INV-10 | Bound replay/work and resource use; reject or defer unsafe optimization work. | Original event/time limits are lab policy, not hard real-time guarantees. |
| INV-11 | Uncertain Lens validity means Source fallback; unhealthy required Source means explicit failure. | Must verify actual read paths; not just metadata checks. |
| INV-12 | Recover only trusted, matching derived state; rebuild/discard if invalid. | Volatile model and opt-in persistent/native implementations have different recovery evidence. |
| INV-13 | Do not use stale compiled plans after incompatible schema/Lens changes. | R12 regression motivates actual plan-lifecycle tests when applicable. |
| INV-14 | Single engine-owned write domain per ADR-006; outside raw writes out of scope, cheap detection best-effort. | No protection promised against privileged tampering. |

### Evidence and remaining work

The 2026-11-08 isolated Python/SQLite research delivery reported 24 tests, 960 matching reads and 120 cutover attempts (92 published, 28 rejected). One passing negative test deliberately demonstrates an incorrect result with a forged journal. These are historical laboratory observations, not production acceptance. The 2026-12-16 Safety re-audit report records a repeat run of the model, plus separate additional checks; Headquarters/Quality did not independently verify the integrated current implementation as part of this revision. The original source ZIP remains a separate research artifact; this document-only revision does not import it or execute CI.

Outstanding obligations remain: independent target-engine differential checks, actual concurrency/publication histories and prepared-plan invalidation where applicable, bounded resource/latency measurements, recovery and corruption tests appropriate to each engine, and explicit durability assumptions including untested physical power loss. General serializability, linearizability, native ACID, and hard timing bounds remain NOT VERIFIED. Keep the historical [integration issue #5](https://github.com/mel2003ru-code/OpDB/issues/5) and its evidence status separate; closing the standalone research issue is not a combined Quality PASS.

**Disposition:** standalone Foundry TASK-001 research delivered; further work on that historical experimental design is superseded by the accepted trust boundary and current engine backlog. Retire [issue #2](https://github.com/mel2003ru-code/OpDB/issues/2) administratively as not planned/superseded, not as passing its original integrated acceptance gate. No production authorization. No changes to engine behavior or CI are made by this revision.

---

## 0. Provenance and missing source material

Read directly: library reports `REPORT_R12.md` (98 lines), `REPORT_R13.md` (154 lines), code `opdb_r14_independent.py` (275 lines), accessible `opdb_research_lab_r15_results.json` excerpts and project-history summaries. R12 reported a stale prepared-statement result in its Python/SQLite environment, not a universally confirmed SQLite engine defect. R13 found a stale Lens after direct external SQL writes. R14 available independent code is an in-memory/SQLite research model, not a proof of industrial safety. R15 reports a same-version Lens content-tamper counterexample.

**Unavailable:** full authoritative text of ADR-001, full primary transcripts for Headquarters and all R7–R14, full canonical package `OpDB_R14_Research_Package.zip` (only separate accessible research code/report fragments were verified). Local searches in project/Library and connector searches in Drive and accessible GitHub installations did not reveal ADR-001. Therefore this proposal must be reconciled with ADR-001 before adoption. Historical summaries are secondary context, not authoritative ADR text.

## 1. Decision

### 1.1 Principle

An optimization cannot authorize its own correctness. Proof Gate controls the *right to use* a derivative structure, not the truth of the data.

1. **Source is authoritative.** No optional Lens may be the only durable copy of a committed state. An absent/stale/unproven Lens must not prevent queries against a healthy Source.
2. **A visible snapshot, not a wall clock, defines read correctness.** Read the fence tuple and the query data in the *same* transaction snapshot.
3. **Unverified journal provenance means Lens disabled.** Ordinary external DML may be supported only when the storage engine unavoidably captures its changes atomically. Privileged modification of the capture path, meta or journal is outside this trust model: capability isolation or source-only operation is mandatory.
4. **Publish immutable Lens only after verifying the initial snapshot and a contiguous committed delta stream.** A version alone or a sampled checksum is not a proof.
5. **Short cutover is policy-bounded.** Reject/cancel if tail size, lock acquisition time, validation budget or dependencies exceed limits. Do not move unbounded source scans into a writer-locked section.
6. **Fail closed by default.** A broken Lens means `SOURCE_ONLY`; a corrupt or unknowably durable Source means **error/quarantine**, not silent use of Lens.

### 1.2 Proposed certificate (logical interface, not a cryptographic proof)

```
ProofCertificate {
  protocol_version, source_generation, schema_epoch,
  source_snapshot_id, snapshot_seq,
  applied_seq, lens_generation, plan_epoch,
  lens_type, supported_query_semantics,
  source_snapshot_digest, lens_content_digest,
  journal_watermark, validation_method,
  immutable_lens_id, validated_at,
  capture_attestation, trust_domain
}
```

The certificate records checkable claims. Hashes only detect some accidental corruption; **neither a digest nor a version guarantees semantic equivalence** if Source, journal, verifier or catalog is malicious. The laboratory fingerprint (`XOR(SHA256(group,value))`) is an incremental non-authenticating consistency aid; it is explicitly **not** a tamper-resistant signature or full proof.

## 2. Consistency model: ACID, isolation, snapshots

- **Atomicity:** Source mutation and the corresponding before/after change record must be committed in the same storage transaction. A rolled-back transaction contributes no committed delta.
- **Consistency:** checked constraints and application invariants must hold for Source; index invariants are *additional* and cannot weaken Source constraints.
- **Isolation:** for transaction `T`, `read_source(T)` and `read_certificate_fence(T)` must observe the same visible snapshot. At `READ COMMITTED`, this may mean one statement snapshot; at `REPEATABLE READ`/snapshot isolation, the whole transaction's pinned snapshot. Serializable isolation must be provided by Core, not inferred from Proof Gate.
- **Durability:** after acknowledged commit, Source recovery follows the storage engine's real durable-commit contract; Lens is disposable. SQLite `WAL + synchronous=FULL` under a suitable VFS models a baseline, not OpDB power-loss durability.
- **Long readers:** release builder snapshots promptly, because long-lived WAL readers may prevent checkpoint completion; retention/pressure must be accounted for.

**Do not conflate:** transaction serializability, statement snapshot consistency, pointer-cutover linearizability and power-failure durability. These are different proof obligations.

## 3. State machine

```
SOURCE_ONLY
  -> SNAPSHOT_PINNED -> BUILDING -> VERIFYING -> CATCHING_UP
  -> READY -> PUBLISHING -> ACTIVE

SNAPSHOT_PINNED|BUILDING|VERIFYING|CATCHING_UP|READY|PUBLISHING
  --error/cancel/budget/invalid journal--> ABORTED -> SOURCE_ONLY
ACTIVE --epoch change/schema change/log loss/health signal--> INVALIDATED -> SOURCE_ONLY
ANY --untrusted source or journal / corruption / operator safety stop--> QUARANTINED
QUARANTINED --documented source/journal audit + rearm + NEW build--> SOURCE_ONLY
PROCESS_RESTART -> RECOVERING -> SOURCE_ONLY (published Lens is ephemeral in v0)
```

**Modeled vs implemented:** the Python reference implements a restricted logical subset: `SOURCE_ONLY`, built/verified `Candidate`, attempted `PUBLISHING`, immutable `ACTIVE` and `QUARANTINED`. The complete state-machine diagram is a proposed Core contract; durable or distributed transitions are not implemented.

| Transition | Preconditions | Atomic commitment / action | On failure |
|---|---|---|---|
| Begin build | Source healthy, capture attested | Pin a consistent snapshot and record its generation/seq/schema | Abort |
| Verify candidate | Independent Source result at same snapshot, candidate digest | Record certificate for immutable candidate | Discard |
| Catch up | Every `seq` after snapshot present once in order, all before-images consistent | Deterministic replay with duplicate/gap checks | Discard |
| Publish | Tail and lock budget acceptable, same source generation/schema, not superseded | Commit cutover metadata then atomically expose versioned immutable pointer | Keep previous safe path; no partial Lens |
| Read | Query supports Lens semantics, certificate matches read snapshot and plan epoch | Use Lens | Read Source from same snapshot |
| Source unhealthy | Integrity/authentication/durability uncertain | Quarantine Source and Lens | Error; no false success |

## 4. Formal invariant proposals (NOT machine-checked)

Let `S(g,v)` be committed Source state in generation `g` at visible sequence `v`; `L` be a derivative structure; `F_q(S)` be the independent correct answer for supported query `q`; and `G_q(L)` its Lens evaluation.

- **INV-01 Single authority:** `Committed(T) => DurableAuthority(T)=Source` within the declared storage durability assumptions; Lens is never required for Source recovery.
- **INV-02 Transactional journal:** `Delta(e) <=> corresponding Source row mutation committed` with both in the same transaction; rollbacks create neither visible change nor visible increment.
- **INV-03 Order/continuity:** for a build from `v0` to `v1`, replay receives exactly `v0+1, ..., v1`, once and in committed order; no gaps or duplicates; generation unchanged.
- **INV-04 Snapshot equivalence:** `L0 = Derive(S(g,v0))` and independent exhaustive reference comparison for the explicitly supported query family passes on the same snapshot.
- **INV-05 Inductive replay:** if `L_i = Derive(S(g,i))` and `Delta(i+1)` is accurate and the updater respects `Derive`, then `Apply(L_i,Delta(i+1)) = Derive(S(g,i+1))`. This is a **proof obligation**, not an established theorem of OpDB.
- **INV-06 Admission guard:** `UseLens(q,T,L) => AttestedCapture AND TrustedLens AND HealthySource AND g_L=g_T AND v_L=v_T AND schema_L=schema_T AND plan_epoch_valid AND Supports(L,q)`.
- **INV-07 Semantic result:** `UseLens(q,T,L) => G_q(L)=F_q(Snapshot(T))`. This is the *target* correctness property, dependent on INV-02–06 and correct implementation.
- **INV-08 Atomic publication:** one versioned pointer is visible per read admission decision; concurrent publication and plan invalidation cannot create a partially initialized Lens.
- **INV-09 Immutability/retention:** published Lens and its metadata cannot change; old read leases retain their immutable version or fall back to their original Source snapshot.
- **INV-10 Budgeted cutover:** unbounded work is forbidden while holding writer locks. If tail > N, lease invalid, deadline exceeded, or log retention insufficient, no publication occurs. A software deadline is **not** a hard wall-clock guarantee under OS scheduling or storage stalls.
- **INV-11 Fail closed:** if any admission precondition is unknown/false, `UseLens=False`; if Source is also unsafe, report explicit failure.
- **INV-12 Crash recovery:** every recovered Lens must have a verified manifest and matching source generation/watermark, otherwise absent/invalidated. In reference v0 Lens is never persisted.
- **INV-13 No stale plan:** a compiled plan referencing a Lens generation cannot silently survive a cutover/schema generation change; refresh/replan or use Source.
- **INV-14 Trust separation:** writers permitted to change Source must not be able to forge change records/certificates independently of the storage engine. If such permissions exist, disable Lens.

### Proof sketch / gap

Under trusted atomic capture (INV-02), complete contiguous events (INV-03), correct initial derivation (INV-04), correct delta evaluator (INV-05), immutable publication (INV-08–09), and same-snapshot fencing (INV-06), induction from `v0` through `v1` implies the target semantic result (INV-07). **None of the trust axioms, updater semantics or concurrent implementation has been formally proven here.** The negative journal-forgery test falsifies the property when trusted capture is absent.

## 5. Cutover and linearization

1. Gather `(generation, seq=v0, schema)` and Source rows/reference aggregation under one consistent reader snapshot.
2. Release the read transaction. Build/verifiably seal a private candidate outside locks.
3. Prepare copies outside the writer-critical section. Acquire a short storage fence; confirm generation/schema; read current committed watermark `v1`.
4. Abort if `v1-v0 > MAX_TAIL`, log gap, old-row mismatch, timeout, superseded candidate, untrusted origin, or any verification failure.
5. Replay the bounded tail under the fence, preserving immutable publication.
6. Release the fence, then atomically publish a versioned pointer. A writer can commit between release and pointer publication; **reads still compare the Lens's `v1` against their own snapshot `v` and fall back if unequal**.
7. Increment plan generation and invalidate stale handles; a query already attached to an older transaction snapshot uses an appropriate immutable Lens or Source from that same snapshot.

The pointer assignment is the **candidate linearization point for the cutover operation**, not a proof of general database linearizability. A snapshot-isolated read may legitimately return the value of an older pinned transaction and is not a fresh linearizable read. Full linearizability and serializable histories for arbitrary OpDB transactions are **unproven**.

## 6. External writers, DDL, statement cache

- External `INSERT/UPDATE/DELETE` through regular SQLite SQL triggers are captured in the same database transaction in this prototype, even when the application `ProofGate` API is bypassed.
- `DROP TRIGGER` changes SQLite's schema cookie and causes Source fallback, **provided the schema cookie itself is trustworthy**.
- External privileged manipulation of `changes`, `meta`, `sqlite_schema` or unsafe recovery tools is **not supported**; the negative test shows forged journal payloads can fool the replay. A Boolean laboratory trust flag is not an attestation system.
- Recommended Core control: engine-owned immutable commit stream, protected capability-separated catalog/manifest, strict epoch invalidation, and deny Lens acceleration when independent raw writers cannot be captured reliably.
- After DDL or Lens generation change, invalidate and recompile prepared plans; do not assume a plan cache remains safe. The Python model uses `cached_statements=0` only as a conservative test isolation measure.

## 7. Crash, corruption and recovery matrix

| Fault window | Expected v0 behavior | Verified here? |
|---|---|---|
| Crash before candidate completion | discard candidate, Source untouched by builder | Simulated process exit |
| Crash during catch-up | same; no persistent partial Lens | Process exit before publish simulated |
| Crash immediately after publication | restart has no in-memory Lens; Source-only | Process exit after publish simulated |
| Crash during storage Source COMMIT | defer to storage/WAL guarantees | Not fully fault injected |
| Loss of power or torn write/fsync lie | quarantined/recover Source using trusted backups, don't assert durability | **Not tested** |
| Candidate corruption before publish | reject | Tested |
| Tamper after verification but before publication | reject via prepublication fingerprint | Tested in a limited injected window |
| Source corruption while still queryable | detect with application checksum/audit; quarantine if detectable | **Not verified** |
| Privileged journal forgery | must disable Lens at trust boundary | **Counterexample demonstrates unsafety** |
| Stalled lock holder | reject publication after short timeout; Source remains available | Tested locally, not hard real time |
| New schema/plan | invalidate Lens/plan, Source-only until renewed proof | Tested for schema; not all prepared SQL variants |

`PRAGMA integrity_check=ok` checks low-level storage invariants, not application meaning or acknowledged-transaction history; it must not be treated as proof of user data correctness.

## 8. Performance, constraints, and safe rejection

Policy defaults **for the laboratory only:** `MAX_TAIL=16`, nominal writer-lock budget 25 ms; this is a measurable policy target, not a universal SLO. Persisted snapshots and logs need bounded storage plus lease/retention protocol, absent from v0. Builders must be cancellable on memory pressure and avoid long-lived WAL snapshots; large tails, repeated failures, malformed events or unknown trusted capture must disable acceleration and preserve Source reads.

Strict admission is likely slower and more expensive than early index availability. Resource admission, ROI choice and predictive switching remain **out of scope** for Safety; Core/Cost Guard decides whether a *safe* optional structure is worth building.

## 9. Test acceptance conditions and rollout blockers

Mandatory Core+Quality acceptance, **not all met**:

- A contract-level test suite enumerates at least INV-01–INV-14 and traces every check to the owning API.
- Multi-process read/write/DDL schedules, rollback, duplicate/gap/malicious delta, large-tail cancellation, overflow, schema invalidation and prepared-plan races exhibit no silent wrong answer within declared threat model.
- Trusted change capture must be enforced by capabilities/storage design, not caller assertion.
- A real OpDB storage implementation must verify durable-commit acknowledgements, manifest recovery, fault injections including power loss and bit rot, replay retention/GC, exactly-once or idempotent replay.
- Formal state-machine model (TLA+/PlusCal or equivalent) with at least safety invariants and fairness/liveness assumptions must be explored; real implementation must be checked against model traces.
- Observe p50/p95/p99/max writer stalls for realistic heavy and multi-process traffic, including background snapshot CPU/RAM/I/O, and reject any optimization that violates latency budgets.
- ADR-001 MUST be obtained and reconciled; Core/Quality interfaces must be reviewed before merger.

## 10. Rejected approaches

- **Version-only proof:** R15 negative result shows content can be wrong despite matching epoch.
- **Sample queries under final writer lock:** not exhaustive and produced long cutover stalls in R13.
- **Unbounded replay under final lock:** latency hazard; abort and retry instead.
- **Trusting an in-process `Store` API:** external SQL bypasses its instrumentation; use engine-owned atomic capture or disable acceleration.
- **Assuming `integrity_check=ok` implies user-data durability:** checks a different property.
- **Publishing disk-persistent Lens in v0:** avoid until verified manifest/recovery protocol exists.

## 11. References — primary sources

- PostgreSQL, MVCC / concurrency control: https://www.postgresql.org/docs/current/mvcc.html
- PostgreSQL, transaction isolation: https://www.postgresql.org/docs/current/sql-set-transaction.html
- PostgreSQL, concurrent index builds: https://www.postgresql.org/docs/current/sql-createindex.html
- PostgreSQL, prepared plan invalidation: https://www.postgresql.org/docs/current/sql-prepare.html
- PostgreSQL, logical decoding, slots, exported snapshots: https://www.postgresql.org/docs/current/logicaldecoding-explanation.html
- SQLite, WAL snapshots/checkpoint pressure: https://www.sqlite.org/wal.html
- SQLite, isolation and `BEGIN IMMEDIATE`: https://www.sqlite.org/isolation.html
- SQLite, trigger behavior: https://www.sqlite.org/lang_createtrigger.html
- SQLite, durability settings: https://www.sqlite.org/pragma.html
- SQLite, prepared-statement lifecycle: https://www.sqlite.org/c3ref/prepare.html
- SQLite, integrity checks: https://www.sqlite.org/pragma.html#pragma_integrity_check
- RocksDB, MANIFEST/VersionEdit recovery: https://github.com/facebook/rocksdb/wiki/MANIFEST
- Herlihy, M. and Wing, J. (1990), *Linearizability: A Correctness Condition for Concurrent Objects*, ACM TOPLAS 12(3), 463–492, DOI 10.1145/78969.78972; author's PDF https://www.cs.cmu.edu/~wing/publications/HerlihyWing90.pdf

**Decision:** do not enable Proof Gate on production data; submit to ADR review. The test prototype is a correctness research instrument with a known counterexample for privileged journal manipulation.