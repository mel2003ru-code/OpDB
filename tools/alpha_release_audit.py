#!/usr/bin/env python3
"""Independent read-only verification of the publicly downloaded GitHub alpha."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tarfile
import tempfile
import urllib.error
import urllib.request

from tools.alpha_candidate import inspect_archive
from tools.alpha_release_decision import Github, REPO
from tools.alpha_release_publish import VERSION

MAX = 100 * 1024 * 1024


def get_asset(asset, tag):
    url = asset.get("browser_download_url", "")
    prefix = f"https://github.com/{REPO}/releases/download/{tag}/"
    if not isinstance(url, str) or not url.startswith(prefix) or url.count("?") > 1:
        raise ValueError("untrusted release asset download URL")
    with urllib.request.urlopen(urllib.request.Request(url, headers={
        "Accept": "application/octet-stream"}), timeout=45) as response:
        payload = response.read(MAX + 1)
    if len(payload) > MAX or asset.get("digest") != "sha256:" + hashlib.sha256(payload).hexdigest():
        raise ValueError("downloaded published asset hash mismatch")
    return payload


def audit(tag, sha, api):
    if not VERSION.fullmatch(tag) or not re.fullmatch(r"[0-9a-f]{40}", sha):
        raise ValueError("not a supported immutable alpha tag/SHA")
    rel = api.get(f"/repos/{REPO}/releases/tags/{tag}")
    if rel.get("tag_name") != tag or rel.get("draft") is not False or rel.get("prerelease") is not True:
        raise ValueError("release is absent, draft or not a prerelease")
    if rel.get("target_commitish") != sha:
        raise ValueError("published release is not pinned to checked source SHA")
    ref = api.get(f"/repos/{REPO}/git/ref/tags/{tag}")
    if ref.get("object", {}).get("type") != "commit" or ref["object"]["sha"] != sha:
        raise ValueError("tag does not directly reference immutable source SHA")
    entries = rel.get("assets", [])
    required = {f"opdb-alpha-linux-x86_64-{sha[:12]}.tar.gz",
                "release-manifest.json", "SHA256SUMS", "qualification.json"}
    by_name = {e.get("name"): e for e in entries if isinstance(e, dict)}
    if set(by_name) != required or len(entries) != len(required):
        raise ValueError("unexpected published assets")
    files = {name: get_asset(by_name[name], tag) for name in sorted(required)}
    manifest = json.loads(files["release-manifest.json"])
    archive = manifest.get("archive")
    if (manifest.get("tag") != tag or manifest.get("source_sha") != sha or
            manifest.get("engine") != "experimental-rust-lsm" or
            manifest.get("production_supported") is not False or
            manifest.get("power_loss_qualified") is not False or
            archive not in required or
            manifest.get("archive_sha256") != hashlib.sha256(files[archive]).hexdigest()):
        raise ValueError("public release manifest does not match archive")
    if files["SHA256SUMS"] != (manifest["archive_sha256"] + "  " + archive + "\n").encode():
        raise ValueError("public SHA256SUMS mismatch")
    qualification = json.loads(files["qualification.json"])
    if qualification.get("candidate_sha") != sha or qualification.get("publish_authorized") is not False:
        raise ValueError("candidate qualification SHA mismatch")
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        archive_path = root / "candidate.tar.gz"
        archive_path.write_bytes(files[archive])
        inspect_archive(archive_path)
        with tarfile.open(archive_path, "r:gz") as tar:
            binary = tar.extractfile("bin/alpha_cli").read()
        if hashlib.sha256(binary).hexdigest() != qualification.get("binary_sha256"):
            raise ValueError("published alpha CLI differs from qualified binary")
        cli = root / "alpha_cli"
        cli.write_bytes(binary)
        cli.chmod(0o755)
        db = root / "db"

        def run(*args, output):
            proc = subprocess.run([str(cli), *args], text=True, capture_output=True, timeout=15)
            if proc.returncode or proc.stdout != output:
                raise ValueError("publicly downloaded CLI failed reopen smoke: " + proc.stderr)

        run("init", str(db), output="OK\n")
        run("put", str(db), "616263", "00ff", output="OK\n")
        run("get", str(db), "616263", output="VALUE 00ff\n")
        run("scan", str(db), "61", output="ENTRY 616263 00ff\nEND\n")
        run("delete", str(db), "616263", output="OK\n")
        run("get", str(db), "616263", output="NOT_FOUND\n")
    return {"tag": tag, "source_sha": sha, "public_archive_sha256": manifest["archive_sha256"],
            "downloaded_cli_reopen": "PASS", "independent_public_audit": "PASS"}


def main():
    p = argparse.ArgumentParser(description="Read-only independent GitHub alpha download auditor")
    p.add_argument("--tag", required=True)
    p.add_argument("--sha", required=True)
    args = p.parse_args()
    try:
        result = audit(args.tag, args.sha, Github(os.getenv("GITHUB_TOKEN")))
    except (OSError, ValueError, KeyError, urllib.error.URLError, subprocess.SubprocessError) as err:
        print(json.dumps({"status": "FAILED", "reason": str(err)}, sort_keys=True))
        return 2
    print(json.dumps(result, sort_keys=True))
    summary = os.getenv("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as file:
            file.write(f"OpDB alpha public audit PASS: tag={args.tag}; commit={args.sha}; "
                       f"SHA256={result['public_archive_sha256']}; CLI reopen PASS.\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
