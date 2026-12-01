#!/usr/bin/env python3
"""Issue #226: deterministic, untrusted alpha dry-run artifacts. No release API."""
import argparse
import gzip
import hashlib
import io
import json
import platform
import re
import subprocess
import tarfile
from pathlib import Path, PurePosixPath

SHA_RE = re.compile(r"[0-9a-f]{40}\Z")
DIGEST_RE = re.compile(r"[0-9a-f]{64}\Z")
MAX_BYTES = 100 * 1024 * 1024
REQUIRED = {"source/LICENSE", "source/README.md",
            "source/rust/opdb-core/Cargo.toml", "bin/lsm_bulk",
            "bin/alpha_cli", "bin/alpha_kill_worker",
            "source/rust/opdb-core/examples/alpha_cli.rs",
            "source/rust/opdb-core/examples/alpha_kill_worker.rs",
            "source/rust/opdb-core/src/alpha_cli.rs"}


def digest(path):
    h = hashlib.sha256()
    with Path(path).open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def write_archive(path, members):
    """Fixed order, uid/gid, modes and gzip timestamp; no links."""
    with Path(path).open("wb") as target:
        with gzip.GzipFile(fileobj=target, mode="wb", filename="", mtime=0) as zipped:
            with tarfile.open(fileobj=zipped, mode="w", format=tarfile.USTAR_FORMAT) as tar:
                seen = set()
                for name, data, executable in sorted(members, key=lambda x: x[0]):
                    posix = PurePosixPath(name)
                    if (name in seen or name.startswith("/") or
                            any(x in (".", "..") for x in posix.parts) or
                            not isinstance(data, bytes) or len(data) > MAX_BYTES):
                        raise ValueError("unsafe archive member")
                    seen.add(name)
                    entry = tarfile.TarInfo(name)
                    entry.size = len(data)
                    entry.mode = 0o755 if executable else 0o644
                    entry.uid = entry.gid = entry.mtime = 0
                    entry.uname = entry.gname = ""
                    tar.addfile(entry, io.BytesIO(data))


def inspect_archive(path):
    found, total = set(), 0
    if Path(path).stat().st_size > MAX_BYTES:
        raise ValueError("oversized compressed archive")
    with tarfile.open(path, "r:gz") as tar:
        for member in tar:
            name = member.name
            parts = PurePosixPath(name).parts
            if (not member.isfile() or name in found or name.startswith("/") or
                    any(x in ("..", ".") for x in parts) or
                    not (name.startswith("source/") or name in ("bin/lsm_bulk", "bin/alpha_cli", "bin/alpha_kill_worker")) or
                    member.size > MAX_BYTES or member.mtime != 0 or
                    member.uid != 0 or member.gid != 0):
                raise ValueError("unsafe archive structure")
            found.add(name)
            total += member.size
            if total > MAX_BYTES:
                raise ValueError("oversized archive contents")
            data = tar.extractfile(member)
            if data is None or len(data.read()) != member.size:
                raise ValueError("incomplete archive member")
    if not REQUIRED.issubset(found):
        raise ValueError("missing required file")
    return len(found)


def source_members(root):
    paths = [Path("LICENSE"), Path("README.md"),
             Path("rust/opdb-core/Cargo.toml"),
             Path("rust/opdb-core/examples/lsm_bulk.rs"),
             Path("rust/opdb-core/examples/alpha_cli.rs"),
             Path("rust/opdb-core/examples/alpha_kill_worker.rs")]
    source_dir = root / "rust/opdb-core/src"
    if not source_dir.is_dir():
        raise ValueError("missing Rust source tree")
    paths.extend(sorted((p.relative_to(root) for p in source_dir.rglob("*.rs")),
                        key=lambda p: p.as_posix()))
    if len(paths) < 5:
        raise ValueError("no Rust source files")
    members = []
    for rel in paths:
        current = root
        for part in rel.parts:
            current = current / part
            if current.is_symlink():
                raise ValueError("symlink in repository source")
        if not current.is_file():
            raise ValueError("missing source: " + rel.as_posix())
        members.append(("source/" + rel.as_posix(), current.read_bytes(), False))
    binary = root / "rust/opdb-core/target/release/examples/lsm_bulk"
    if binary.is_symlink() or not binary.is_file():
        raise ValueError("missing compiled Rust example")
    members.append(("bin/lsm_bulk", binary.read_bytes(), True))
    alpha = root / "rust/opdb-core/target/release/examples/alpha_cli"
    if alpha.is_symlink() or not alpha.is_file():
        raise ValueError("missing compiled alpha CLI")
    members.append(("bin/alpha_cli", alpha.read_bytes(), True))
    worker = root / "rust/opdb-core/target/release/examples/alpha_kill_worker"
    if worker.is_symlink() or not worker.is_file():
        raise ValueError("missing compiled crash-qualification worker")
    members.append(("bin/alpha_kill_worker", worker.read_bytes(), True))
    return members


def pack(root, output, sha):
    root = root.resolve(strict=True)
    if not SHA_RE.fullmatch(sha):
        raise ValueError("invalid candidate SHA")
    actual = subprocess.check_output(
        ["git", "-C", str(root), "rev-parse", "HEAD"], text=True).strip()
    if actual != sha:
        raise ValueError("candidate SHA differs from checkout")
    if subprocess.check_output(
            ["git", "-C", str(root), "status", "--porcelain", "--untracked-files=no"],
            text=True).strip():
        raise ValueError("dirty tracked checkout")
    if platform.system() != "Linux" or platform.machine() != "x86_64":
        raise ValueError("only Linux x86_64 dry runs are supported")
    output.mkdir(parents=True, exist_ok=True)
    archive = output / ("opdb-dryrun-" + sha[:12] + ".tar.gz")
    write_archive(archive, source_members(root))
    count = inspect_archive(archive)
    manifest = {
        "schema": 1, "candidate_sha": sha, "platform": "linux-x86_64",
        "artifact": archive.name, "sha256": digest(archive),
        "size": archive.stat().st_size, "member_count": count,
        "rustc": subprocess.check_output(["rustc", "--version"], text=True).strip(),
        "kind": "DRY_RUN_ONLY", "publish_authorized": False,
        "components": ["alpha_cli", "alpha_kill_worker", "lsm_bulk"],
    }
    (output / "manifest.json").write_text(
        json.dumps(manifest, sort_keys=True, indent=2) + "\n", encoding="utf-8")
    return manifest


def verify(path, sha):
    path = path.resolve(strict=True)
    record = json.loads(path.read_text(encoding="utf-8"))
    if (not isinstance(record, dict) or record.get("schema") != 1 or
            not isinstance(sha, str) or not SHA_RE.fullmatch(sha) or
            record.get("candidate_sha") != sha or
            record.get("platform") != "linux-x86_64" or
            record.get("kind") != "DRY_RUN_ONLY" or
            record.get("publish_authorized") is not False or
            record.get("components") != ["alpha_cli", "alpha_kill_worker", "lsm_bulk"]):
        raise ValueError("invalid or unpinned dry-run manifest")
    filename = "opdb-dryrun-" + sha[:12] + ".tar.gz"
    if (record.get("artifact") != filename or
            not isinstance(record.get("sha256"), str) or
            not DIGEST_RE.fullmatch(record["sha256"])):
        raise ValueError("invalid artifact manifest")
    archive = path.parent / filename
    if archive.is_symlink() or not archive.is_file():
        raise ValueError("missing or symlinked archive")
    if digest(archive) != record["sha256"] or archive.stat().st_size != record.get("size"):
        raise ValueError("archive checksum/length mismatch")
    if inspect_archive(archive) != record.get("member_count"):
        raise ValueError("archive content mismatch")
    return {"decision": "HOLD", "artifact_verified": True,
            "publish_authorized": False, "candidate_sha": sha}


def main():
    parser = argparse.ArgumentParser(description="OpDB dry-run archive; no release command")
    commands = parser.add_subparsers(dest="action", required=True)
    build = commands.add_parser("pack")
    build.add_argument("--root", type=Path, default=Path("."))
    build.add_argument("--out", type=Path, required=True)
    build.add_argument("--sha", required=True)
    check = commands.add_parser("verify")
    check.add_argument("--manifest", type=Path, required=True)
    check.add_argument("--sha", required=True)
    args = parser.parse_args()
    try:
        result = (pack(args.root, args.out, args.sha) if args.action == "pack"
                  else verify(args.manifest, args.sha))
    except (OSError, ValueError, subprocess.CalledProcessError, tarfile.TarError) as err:
        print(json.dumps({"decision": "HOLD", "publish_authorized": False,
                          "error": str(err)}, sort_keys=True))
        return 2
    print(json.dumps(result, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
