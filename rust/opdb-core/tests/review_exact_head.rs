//! Independent Stage C2 adversarial immutable version and tag-collision check.
use std::path::Path;
use std::process::Command;

#[test]
fn alpha_publisher_refuses_bogus_tags_including_future_release() {
    let snippet = r#"
from tools.alpha_release_publish import next_tag
from datetime import datetime, timezone
now = datetime(2026, 12, 1, 21, 0, tzinfo=timezone.utc)
sha = "a"*40
r = {"tag_name": "v0.1.0-alpha.9", "draft": False, "prerelease": True,
     "target_commitish": "b"*40, "published_at": "2026-12-01T22:00:00Z"}
for releases, tags in [
    ([r], [{"name": "v0.1.0-alpha.9"}]),
    ([], [{"name": "v0.1.0-alpha.99"}]),
    ([dict(r, draft=True)], [{"name": "v0.1.0-alpha.9"}]),
]:
    try: next_tag(releases, tags, sha, now)
    except ValueError: pass
    else: raise AssertionError("an untrusted alpha tag or future publication bypassed gate")
print("INDEPENDENT_C2_TAG_COLLISION_PASS")
"#;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let r = Command::new("python").args(["-c", snippet]).current_dir(root)
        .output().expect("python 3 in CI");
    assert!(r.status.success(), "stdout={} stderr={}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr));
    assert!(String::from_utf8_lossy(&r.stdout).contains("INDEPENDENT_C2_TAG_COLLISION_PASS"));
}
