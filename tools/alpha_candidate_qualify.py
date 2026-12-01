#!/usr/bin/env python3
"""Independent process-kill, corruption and read-only fault probes on downloaded alpha."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import selectors
import shutil
import signal
import subprocess
import time

ACK_COUNT = 12
TIMEOUT = 15


def _run(cli, command, db, *params):
    return subprocess.run([str(cli), command, str(db), *params],
                          text=True, capture_output=True, timeout=TIMEOUT)


def _expect(cli, command, db, *params, output):
    result = _run(cli, command, db, *params)
    if result.returncode or result.stdout != output:
        raise ValueError(f"{command} unexpectedly failed: rc={result.returncode} "
                         f"stdout={result.stdout!r} stderr={result.stderr!r}")


def _hex_id(i):
    return i.to_bytes(4, "big").hex()


def _hex_value(i):
    return (i ^ 0xA5A5A5A5).to_bytes(4, "big").hex()


def validate_acknowledged(output, expected):
    """Independent model: every acknowledged key must survive SIGKILL."""
    parsed = {}
    if not output.endswith("END\n"):
        raise ValueError("scan incomplete")
    for line in output.splitlines()[:-1]:
        fields = line.split(" ")
        if len(fields) != 3 or fields[0] != "ENTRY":
            raise ValueError("malformed scan row")
        key, value = fields[1:]
        if key in parsed:
            raise ValueError("duplicate key")
        parsed[key] = value
    for i in expected:
        if parsed.get(_hex_id(i)) != _hex_value(i):
            raise ValueError(f"acknowledged write {i} lost or mismatched")
    return len(parsed)


def qualify_process_kill(cli, worker, db):
    """Kill a live writer after fsynced ACKs, before its normal close."""
    proc = subprocess.Popen([str(worker), str(db), "4096"],
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                            bufsize=0)
    acknowledged = []
    read_buffer = b""
    sel = selectors.DefaultSelector()
    sel.register(proc.stdout, selectors.EVENT_READ)
    deadline = time.monotonic() + TIMEOUT
    try:
        while len(acknowledged) < ACK_COUNT:
            if time.monotonic() >= deadline:
                raise ValueError("writer ACK timeout")
            events = sel.select(timeout=min(0.5, max(0, deadline - time.monotonic())))
            if not events:
                if proc.poll() is not None:
                    raise ValueError(f"writer exited early: {proc.returncode}")
                continue
            chunk = os.read(proc.stdout.fileno(), 4096)
            if not chunk:
                raise ValueError("writer EOF before expected ACKs")
            read_buffer += chunk
            while b"\n" in read_buffer:
                line, read_buffer = read_buffer.split(b"\n", 1)
                if not line.startswith(b"ACK ") or not line[4:].isdigit():
                    raise ValueError("malformed writer acknowledgement")
                index = int(line[4:])
                if index != len(acknowledged):
                    raise ValueError("non-sequential writer acknowledgement")
                acknowledged.append(index)
                if len(acknowledged) >= ACK_COUNT:
                    break
        if proc.poll() is not None:
            raise ValueError("writer exited before SIGKILL")
        proc.kill()
        rc = proc.wait(timeout=TIMEOUT)
        if rc != -signal.SIGKILL:
            raise ValueError(f"SIGKILL did not terminate writer: {rc}")
    finally:
        sel.close()
        if proc.poll() is None:
            proc.kill()
            proc.wait(timeout=TIMEOUT)
        proc.stdout.close()
        proc.stderr.close()
    scanned = _run(cli, "scan", db, "")
    if scanned.returncode:
        raise ValueError(f"reopen after SIGKILL failed: {scanned.stderr!r}")
    rows = validate_acknowledged(scanned.stdout, acknowledged)
    return {"ack_count": len(acknowledged), "rows_after_kill": rows,
            "signal": "SIGKILL", "passed": True}


def _single_live_wal(db):
    matches = sorted(db.glob("wal-*.log"))
    if len(matches) != 1 or matches[0].is_symlink():
        raise ValueError(f"expected exactly one regular live WAL: {matches}")
    return matches[0]


def qualify_corruption(cli, db):
    key, value = "616263", "0102ff"
    _expect(cli, "put", db, key, value, output="OK\n")
    _expect(cli, "get", db, key, output="VALUE " + value + "\n")
    wal = _single_live_wal(db)
    original = wal.read_bytes()
    if len(original) < 30:
        raise ValueError("unexpected WAL header/record size")
    damaged = bytearray(original)
    damaged[-1] ^= 0x41  # flip trailing record checksum, not a short/torn tail
    wal.write_bytes(damaged)
    result = _run(cli, "get", db, key)
    if result.returncode == 0 or "NOT_FOUND" in result.stdout:
        raise ValueError("bad WAL CRC was silently accepted")
    if wal.read_bytes() != damaged:
        raise ValueError("read-only corrupt open unexpectedly mutated WAL")
    wal.write_bytes(original)
    _expect(cli, "get", db, key, output="VALUE " + value + "\n")
    return {"wal_crc_bitflip": "FAIL_CLOSED", "restored_value": True, "passed": True}


def qualify_torn_tail(cli, db):
    _expect(cli, "put", db, "aa", "bb", output="OK\n")
    wal = _single_live_wal(db)
    with wal.open("ab") as stream:
        stream.write(b"\x03\x00\x00")  # truncated next record header
    before = wal.read_bytes()
    result = _run(cli, "put", db, "cc", "dd")
    if result.returncode == 0 or result.stdout.startswith("OK"):
        raise ValueError("torn WAL accepted a new write")
    if wal.read_bytes() != before:
        raise ValueError("failed write changed torn WAL")
    _expect(cli, "get", db, "aa", output="VALUE bb\n")
    return {"torn_tail_write": "REFUSED", "old_value": True, "passed": True}


def qualify_readonly(cli, db):
    if os.geteuid() == 0:
        raise ValueError("non-root runner required for permission-denial qualification")
    _expect(cli, "put", db, "aa", "bb", output="OK\n")
    wal = _single_live_wal(db)
    original_mode = wal.stat().st_mode & 0o777
    try:
        wal.chmod(0o400)
        result = _run(cli, "put", db, "cc", "dd")
        if result.returncode == 0 or result.stdout.startswith("OK"):
            raise ValueError("read-only WAL accepted a write")
    finally:
        wal.chmod(original_mode)
    _expect(cli, "get", db, "aa", output="VALUE bb\n")
    _expect(cli, "get", db, "cc", output="NOT_FOUND\n")
    return {"write_permission_denied": True, "acknowledged_value": True, "passed": True}


def qualify(cli, worker, scratch, sha):
    if len(sha) != 40 or any(c not in "0123456789abcdef" for c in sha):
        raise ValueError("invalid candidate SHA")
    cli = cli.resolve(strict=True)
    worker = worker.resolve(strict=True)
    if not cli.is_file() or not worker.is_file():
        raise ValueError("candidate binaries absent")
    if scratch.exists():
        raise ValueError("scratch must be a fresh directory")
    scratch.mkdir(parents=True)
    scenarios = [
        ("process_kill", qualify_process_kill, (cli, worker, scratch / "kill-db")),
        ("corrupt_crc", qualify_corruption, (cli, scratch / "crc-db")),
        ("torn_tail", qualify_torn_tail, (cli, scratch / "torn-db")),
        ("write_permission", qualify_readonly, (cli, scratch / "readonly-db")),
    ]
    outputs = {}
    for label, fn, args in scenarios:
        outputs[label] = fn(*args)
    return {"schema": 1, "candidate_sha": sha,
            "binary_sha256": hashlib.sha256(cli.read_bytes()).hexdigest(),
            "worker_sha256": hashlib.sha256(worker.read_bytes()).hexdigest(),
            "scenarios": outputs,
            "decision": "HOLD", "publish_authorized": False}


def main():
    parser = argparse.ArgumentParser(description="Fail-closed downloaded Linux alpha qualification")
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--worker", type=Path, required=True)
    parser.add_argument("--scratch", type=Path, required=True)
    parser.add_argument("--sha", required=True)
    args = parser.parse_args()
    try:
        result = qualify(args.cli, args.worker, args.scratch, args.sha)
    except (OSError, ValueError, subprocess.SubprocessError) as err:
        print(json.dumps({"decision": "HOLD", "publish_authorized": False,
                          "passed": False, "error": str(err)}, sort_keys=True))
        return 2
    print(json.dumps(result, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
