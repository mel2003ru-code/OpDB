"""Independent negative tests: reproducibility, corruption, unsafe members."""
import hashlib
import io
import json
import tarfile
import tempfile
import unittest
from pathlib import Path

from tools.alpha_candidate import inspect_archive, write_archive, verify

SHA = "1" * 40


class DryRunArtifactTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.path = self.root / ("opdb-dryrun-" + SHA[:12] + ".tar.gz")
        self.manifest = self.root / "manifest.json"
        self.members = [
            ("source/LICENSE", b"sample license", False),
            ("source/README.md", b"sample readme", False),
            ("source/rust/opdb-core/Cargo.toml", b"[package]\n", False),
            ("source/rust/opdb-core/src/lib.rs", b"pub fn foo() {}", False),
            ("bin/lsm_bulk", b"\x7fELFmock", True),
            ("bin/alpha_cli", b"\x7fELFcli", True),
            ("bin/alpha_kill_worker", b"\x7fELFworker", True),
            ("source/rust/opdb-core/examples/alpha_kill_worker.rs", b"fn main() {}", False),
            ("source/rust/opdb-core/examples/alpha_cli.rs", b"fn main() {}", False),
            ("source/rust/opdb-core/src/alpha_cli.rs", b"pub fn run() {}", False),
        ]

    def stage(self):
        write_archive(self.path, self.members)
        record = {"schema": 1, "candidate_sha": SHA, "platform": "linux-x86_64",
                  "artifact": self.path.name,
                  "sha256": hashlib.sha256(self.path.read_bytes()).hexdigest(),
                  "size": self.path.stat().st_size, "member_count": 10,
                  "kind": "DRY_RUN_ONLY", "publish_authorized": False,
                  "components": ["alpha_cli", "alpha_kill_worker", "lsm_bulk"]}
        self.manifest.write_text(json.dumps(record), encoding="utf-8")
        return record

    def test_reproducibility_and_hold_only(self):
        self.stage()
        initial = self.path.read_bytes()
        self.stage()
        self.assertEqual(self.path.read_bytes(), initial)
        result = verify(self.manifest, SHA)
        self.assertEqual(result["decision"], "HOLD")
        self.assertFalse(result["publish_authorized"])
        self.assertTrue(result["artifact_verified"])

    def test_stale_sha_and_modified_archive_block(self):
        self.stage()
        with self.assertRaises(ValueError):
            verify(self.manifest, "2" * 40)
        self.path.write_bytes(self.path.read_bytes() + b"bad")
        with self.assertRaises(ValueError):
            verify(self.manifest, SHA)

    def test_mutated_manifest_cannot_authorize(self):
        record = self.stage()
        record["publish_authorized"] = True
        self.manifest.write_text(json.dumps(record))
        with self.assertRaises(ValueError):
            verify(self.manifest, SHA)
        record["publish_authorized"] = False
        record["schema"] = 2
        self.manifest.write_text(json.dumps(record))
        with self.assertRaises(ValueError):
            verify(self.manifest, SHA)

    def test_missing_and_linked_archive_block(self):
        self.stage()
        self.path.unlink()
        with self.assertRaises(ValueError):
            verify(self.manifest, SHA)
        target = self.root / "elsewhere.tgz"
        target.write_bytes(b"bad")
        self.path.symlink_to(target)
        with self.assertRaises(ValueError):
            verify(self.manifest, SHA)

    def test_missing_binary_duplicates_and_traversal_block(self):
        write_archive(self.path, self.members[:-1])
        with self.assertRaises(ValueError):
            inspect_archive(self.path)
        with self.assertRaises(ValueError):
            write_archive(self.path, [("../escape", b"bad", False)])
        with self.assertRaises(ValueError):
            write_archive(self.path, [("bin/lsm_bulk", b"a", True),
                                      ("bin/lsm_bulk", b"b", True)])

    def test_missing_alpha_cli_and_source_are_rejected(self):
        for name in ("bin/alpha_cli", "bin/alpha_kill_worker",
                     "source/rust/opdb-core/examples/alpha_kill_worker.rs",
                     "source/rust/opdb-core/examples/alpha_cli.rs",
                     "source/rust/opdb-core/src/alpha_cli.rs"):
            with self.subTest(name=name):
                write_archive(self.path, [m for m in self.members if m[0] != name])
                with self.assertRaises(ValueError):
                    inspect_archive(self.path)

    def test_manifest_missing_component_blocks(self):
        record = self.stage()
        record["components"] = ["lsm_bulk"]
        self.manifest.write_text(json.dumps(record), encoding="utf-8")
        with self.assertRaises(ValueError):
            verify(self.manifest, SHA)

    def test_tar_symlink_and_duplicate_entries_block(self):
        with tarfile.open(self.path, mode="w:gz") as tar:
            link = tarfile.TarInfo("source/LICENSE")
            link.type = tarfile.SYMTYPE
            link.linkname = "/etc/passwd"
            tar.addfile(link)
        with self.assertRaises(ValueError):
            inspect_archive(self.path)
        with tarfile.open(self.path, mode="w:gz") as tar:
            for _ in range(2):
                info = tarfile.TarInfo("source/LICENSE")
                info.size = 1
                tar.addfile(info, io.BytesIO(b"x"))
        with self.assertRaises(ValueError):
            inspect_archive(self.path)


if __name__ == "__main__":
    unittest.main()
