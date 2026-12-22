# Manifest: external agent controller (outside this repository)

- Date: 2026-12-22
- Owner decision (2026-12-22, issue #341): **only this manifest is published;
  the `/opt/opdb-agent` sources are NOT copied into the repository.**
- Status: **documentation only.** Facts below are quoted from
  [PROGRESS.md](../PROGRESS.md) (entries of 2026-11-25 and 2026-11-26) and were
  not independently re-verified while writing this file. The code itself lives
  outside the repository; publishing it needs an owner decision.

The repository contains the task rules and the in-repo automation parts
(`foundry/`, `tools/`, `.github/workflows/`), but the main cycle conductor — the
service that polls, authors, reviews and merges — runs on the owner's VPS1 and
is **not** in this repository.

## What exists outside the repository (per PROGRESS.md)

| Component | Where | Role |
| --- | --- | --- |
| `opdb-executor.service` | VPS1 systemd daemon | Single cycle conductor, polls every ~15 min, holds `executor.lock` (`flock`), daily model-call budget (200/day as of 2026-11-25) |
| `agent.py` | `/opt/opdb-agent/` | Author → precheck → review → sandbox → CI → merge gate main loop |
| `author_text.py` | `/opt/opdb-agent/` | Plain-text author protocol (`=== FILE: path ===` … `=== END ===`) |
| `precheck.py` | `/opt/opdb-agent/` | Sandbox pre-check before model review (Python and Rust aware); a code line in `agent.py` calls it |
| `rust_track.py` | `/opt/opdb-agent/` | Rust-track queue routing (`cargo test` precheck, Rust context) |
| `queue_guard.py` | `/opt/opdb-agent/` | Closes exhausted task PRs, auto-rebases a task branch when `main` moves |
| `merge_gate.py` | `/opt/opdb-agent/` | Merges its own task PR only when review approved, required checks green, exact HEAD SHA, no protected path |
| `merge.disabled` | `/var/lib/opdb-agent/` | Kill switch: creating this file disables merge without a restart |
| Backups | `/root/opdb-backups/` (`premerge-…`, `preroles`, `preraw`, `pretemp`, `pretext`, `prerev`, `prectx`, `preprecheck-20261125T1742Z`) | Restore point for each controller change |
| Raw author replies | `raw-*.json` (last 12) | Diagnostics |
| Model endpoint | OpenRouter free models (author: `nvidia/nemotron-3.5-super-vl` first, then `ultra`, `lightning`) | Authoring; independent reviewer model |
| Disabled timers | `opdb-test-queue-worker.timer` | Not active |

## What is reproducible from the repository

- Task specs and acceptance criteria: `workstreams/TASK-*.md`, `AGENTS.md`.
- CI checks: `.github/workflows/*` (foundry CI, handoff schema, protected
  paths, release gate dry-run, alpha release gate).
- In-repo sandbox/queue helpers: `foundry/*`, `scripts/*`, `tools/*`.

## What is NOT reproducible from the repository

- `agent.py` and the helper modules above — no source copy in git, no hash
  recorded.
- The systemd unit file for `opdb-executor.service`, the GitHub App install,
  the model endpoint credentials and the budgets.
- The exact VPS state; VPS2 is explicitly untouched by owner decision.
- The restore procedure for the controller is only described in prose in
  PROGRESS.md; there is no checked-in restore script or checksum of the
  deployed files.

## If the controller breaks

1. The daily rate limit resets at 00:00 UTC; the daemon retries with backoff.
2. To stop merges without stopping the loop: create `/var/lib/opdb-agent/merge.disabled`.
3. To revert a controller change: restore the corresponding
   `/root/opdb-backups/<name>/agent.py` and restart `opdb-executor.service`.
4. `.github/` changes need the `owner-approved` label.

## Questions for the owner

1. Should the controller sources (`/opt/opdb-agent/*.py`, unit file) be
   committed to this repository, at least as a read-only snapshot with hashes?
2. Should PROGRESS.md remain the only manifest of the external state, or should
   this file be maintained alongside it?
3. Is there a backup or export of the VPS1 configuration that should be kept in
   the repository or in another approved location?
