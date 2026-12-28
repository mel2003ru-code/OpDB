#!/usr/bin/env python3
"""Stage C2: guarded, immutable GitHub-only alpha prerelease, never stable or prod."""
import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import re
import urllib.error
import urllib.parse
import urllib.request

from tools.alpha_release_decision import Github, REPO, assess

VERSION = re.compile(r"v0\.1\.0-alpha\.([1-9][0-9]*)\Z")
LIMIT = 100 * 1024 * 1024
CADENCE_KEY = "max_alpha_per_utc_day"
DEFAULT_MAX_ALPHA_PER_UTC_DAY = 1  # owner decision 2026-12-22: at most one alpha per UTC day


def cadence_hold(releases, now, policy):
    """Return a HOLD reason if the daily alpha cadence is reached, else None.

    Owner decision of 2026-12-22: no more than `max_alpha_per_utc_day` alpha
    prereleases may be published per UTC calendar day. Fail closed on an
    invalid policy value or malformed release stamp.
    """
    if not isinstance(releases, list):
        return "invalid release listing"
    limit = policy.get(CADENCE_KEY, DEFAULT_MAX_ALPHA_PER_UTC_DAY) if isinstance(policy, dict) else None
    if type(limit) is not int or isinstance(limit, bool) or limit < 1:
        return "invalid cadence policy: %s" % CADENCE_KEY
    today = now.date()
    published_today = 0
    for item in releases:
        if not isinstance(item, dict):
            return "invalid release listing"
        if not VERSION.fullmatch(item.get("tag_name", "")):
            continue
        stamp = item.get("published_at")
        if not isinstance(stamp, str) or not stamp:
            continue
        try:
            when = datetime.fromisoformat(stamp.replace("Z", "+00:00"))
        except ValueError:
            return "invalid release publication timestamp: %r" % stamp
        if when.date() == today:
            published_today += 1
    if published_today >= limit:
        return ("daily alpha cadence limit reached: %d alpha release(s) already published on %s, "
                "maximum %d" % (published_today, today.isoformat(), limit))
    return None


def next_tag(releases, tags, sha, now):
    if not isinstance(releases, list) or not isinstance(tags, list):
        raise ValueError("unable to list existing versions")
    if len(releases) >= 100 or len(tags) >= 100:
        raise ValueError("ambiguous release pagination, fail closed")
    alpha_releases = []
    for item in releases:
        if not isinstance(item, dict):
            raise ValueError("invalid release listing")
        version = item.get("tag_name", "")
        if VERSION.fullmatch(version):
            if item.get("draft") is True:
                raise ValueError("unresolved draft alpha release")
            if item.get("prerelease") is not True:
                raise ValueError("alpha tag marked stable")
            alpha_releases.append(item)
    released_tags = {x["tag_name"] for x in alpha_releases}
    alpha_tags = {x.get("name") for x in tags
                  if isinstance(x, dict) and VERSION.fullmatch(x.get("name", ""))}
    if alpha_tags != released_tags:
        raise ValueError("orphan alpha tag or missing Git ref")
    for item in alpha_releases:
        if item.get("target_commitish") == sha:
            return ("ALREADY_RELEASED", item["tag_name"])
    if alpha_releases:
        last = max((x.get("published_at") for x in alpha_releases if x.get("published_at")), default=None)
        if not last:
            raise ValueError("alpha publication date unavailable")
        timestamp = datetime.fromisoformat(last.replace("Z", "+00:00"))
        if timestamp > now:
            raise ValueError("alpha publication date is in the future")
    number = max((int(VERSION.fullmatch(t).group(1)) for t in alpha_tags), default=0) + 1
    return ("NEW", f"v0.1.0-alpha.{number}")


class ReleaseAPI(Github):
    def send(self, method, endpoint, data, media_type="application/vnd.github+json"):
        if isinstance(data, dict):
            payload = json.dumps(data, sort_keys=True).encode("utf-8")
        elif isinstance(data, bytes):
            payload = data
        else:
            raise ValueError("invalid GitHub write body")
        if endpoint.startswith("/"):
            url = "https://api.github.com" + endpoint
        elif endpoint.startswith("https://uploads.github.com/repos/" + REPO + "/releases/"):
            url = endpoint
        else:
            raise ValueError("refusing non-GitHub upload endpoint")
        req = urllib.request.Request(url, data=payload, method=method, headers={
            "Accept": "application/vnd.github+json",
            "Authorization": "Bearer " + self.token,
            "X-GitHub-Api-Version": "2022-11-28",
            "Content-Type": media_type,
        })
        with urllib.request.urlopen(req, timeout=30) as resp:
            body = resp.read(2 * 1024 * 1024 + 1)
        if len(body) > 2 * 1024 * 1024:
            raise ValueError("GitHub write response too large")
        return json.loads(body)

    def ref_absent(self, name):
        try:
            self.get(f"/repos/{REPO}/git/ref/tags/{name}")
        except urllib.error.HTTPError as err:
            if err.code == 404:
                return True
            raise
        return False


def _hash(data):
    return hashlib.sha256(data).hexdigest()


def publish(sha, run_id, path, policy_file, api):
    status = assess(sha, run_id, path, policy_file, api)  # LIVE revalidation under write token
    if status["decision"] != "READY_FOR_PRERELEASE":
        raise ValueError("release policy/CI gate HOLD: " + json.dumps(status["reasons"]))
    releases = api.get(f"/repos/{REPO}/releases?per_page=100")
    tags = api.get(f"/repos/{REPO}/tags?per_page=100")
    now = datetime.now(timezone.utc)
    action, tag = next_tag(releases, tags, sha, now)
    if action == "ALREADY_RELEASED":
        return {"action": action, "tag": tag, "sha": sha, "published": True}
    policy = json.loads(Path(policy_file).read_text(encoding="utf-8"))
    cadence = cadence_hold(releases, now, policy)
    if cadence and not cadence.startswith("daily alpha cadence limit reached:"):
        raise ValueError(cadence)
    if not api.ref_absent(tag):
        raise ValueError("ref collision; no tag overwrites")
    path = Path(path).resolve(strict=True)
    original_manifest = json.loads((path / "manifest.json").read_text())
    archive_bytes = (path / original_manifest["artifact"]).read_bytes()
    if len(archive_bytes) > LIMIT or _hash(archive_bytes) != status["archive_sha256"]:
        raise ValueError("archive changed after eligibility check")
    previous = [r for r in releases if VERSION.fullmatch(r.get("tag_name", ""))]
    if previous:
        latest = max(previous, key=lambda r: int(VERSION.fullmatch(r["tag_name"])[1]))
        assets = latest.get("assets")
        if not isinstance(assets, list) or not all(isinstance(a, dict) for a in assets):
            raise ValueError("invalid previous release assets")
        archives = [a for a in assets if str(a.get("name")).endswith(".tar.gz")]
        digest = archives[0].get("digest") if len(archives) == 1 else None
        if not isinstance(digest, str) or not re.fullmatch("sha256:[0-9a-f]{64}", digest):
            raise ValueError("missing or ambiguous previous archive digest")
        if cadence:
            return {"action": "SKIP_DAILY_LIMIT", "published": False, "reason": cadence}
        if digest == "sha256:" + status["archive_sha256"]:
            return {"action": "SKIP_UNCHANGED", "published": False,
                    "same_as": latest["tag_name"]}
    asset_name = f"opdb-alpha-linux-x86_64-{sha[:12]}.tar.gz"
    descriptor = {
        "schema": 1, "tag": tag, "source_sha": sha, "run_id": run_id,
        "archive": asset_name, "archive_sha256": _hash(archive_bytes),
        "engine": "experimental-rust-lsm", "platform": "linux-x86_64",
        "power_loss_qualified": False, "sql_supported": False,
        "production_supported": False, "rustc": original_manifest["rustc"],
        "license": "Apache-2.0",
    }
    checksum = f"{descriptor['archive_sha256']}  {asset_name}\n".encode()
    releases_assets = [
        (asset_name, archive_bytes, "application/gzip"),
        ("SHA256SUMS", checksum, "text/plain"),
        ("release-manifest.json", (json.dumps(descriptor, sort_keys=True, indent=2) + "\n").encode(), "application/json"),
        ("qualification.json", (path / "qualification.json").read_bytes(), "application/json"),
    ]
    notes = (
        f"OpDB {tag} — EXPERIMENTAL Rust LSM only (Linux x86_64).\n\n"
        f"Source commit: {sha}. Exact GitHub Actions run: #{run_id}.\n\n"
        "CLI has experimental init, put, get, delete, scan with hex keys/values. "
        "Extract the tar.gz on Linux and run bin/alpha_cli init DIR, "
        "bin/alpha_cli put DIR 616263 00ff then bin/alpha_cli get DIR 616263.\n\n"
        "NOT PRODUCTION-READY. No stable SQL API, on-disk compatibility, cross-platform "
        "support or power-loss durability guarantee. No migrations, deployment or installation.\n\n"
        "Attached: verified archive, SHA256SUMS, build/commit manifest, and bounded "
        "SIGKILL/corruption/failure-injection qualification evidence. "
        "Performance comparisons are not promised."
    )
    draft = api.send("POST", f"/repos/{REPO}/releases", {
        "tag_name": tag, "target_commitish": sha, "name": f"OpDB {tag} — experimental",
        "body": notes, "draft": True, "prerelease": True,
        "make_latest": "false", "generate_release_notes": False,
    })
    release_id = draft.get("id")
    if (type(release_id) is not int or release_id <= 0 or
            draft.get("draft") is not True or draft.get("prerelease") is not True or
            draft.get("tag_name") != tag or draft.get("target_commitish") != sha):
        raise ValueError("draft response invalid; HOLD")
    for name, content, mime in releases_assets:
        if len(content) > LIMIT:
            raise ValueError("oversized release asset")
        url = (f"https://uploads.github.com/repos/{REPO}/releases/{release_id}/assets?"
               "name=" + urllib.parse.quote(name, safe=""))
        uploaded = api.send("POST", url, content, media_type=mime)
        if (uploaded.get("name") != name or uploaded.get("size") != len(content) or
                uploaded.get("digest") != "sha256:" + _hash(content)):
            raise ValueError("uploaded asset digest mismatch: left as DRAFT")
    # Tag is never recreated/overwritten: unique tag checked above, run serialized.
    live = api.send("PATCH", f"/repos/{REPO}/releases/{release_id}", {
        "draft": False, "prerelease": True, "make_latest": "false",
    })
    if (live.get("id") != release_id or live.get("draft") is not False or
            live.get("prerelease") is not True or live.get("tag_name") != tag):
        raise ValueError("publication response inconsistent")
    return {"action": "PUBLISHED", "tag": tag, "sha": sha, "published": True,
            "release_url": live.get("html_url"), "sha256": _hash(archive_bytes)}


def main():
    parser = argparse.ArgumentParser(description="Publish only after a live GitHub release gate")
    parser.add_argument("--sha", required=True)
    parser.add_argument("--run-id", type=int, required=True)
    parser.add_argument("--downloaded", required=True, type=Path)
    parser.add_argument("--policy", type=Path, default=Path("docs/release/ALPHA_POLICY.json"))
    args = parser.parse_args()
    try:
        result = publish(args.sha, args.run_id, args.downloaded, args.policy,
                         ReleaseAPI(os.getenv("GITHUB_TOKEN")))
    except (OSError, ValueError, KeyError, urllib.error.URLError, json.JSONDecodeError) as err:
        print(json.dumps({"decision": "HOLD", "published": False, "reason": str(err)}, sort_keys=True))
        return 2
    print(json.dumps(result, sort_keys=True))
    output = os.getenv("GITHUB_OUTPUT")
    if output and result.get("published") is True:
        with open(output, "a", encoding="utf-8") as file:
            file.write(f"tag={result['tag']}\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
