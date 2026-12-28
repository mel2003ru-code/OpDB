"""Reopen against a plain model after changes outside the store."""
import sqlite3
import tempfile
import unittest
from pathlib import Path

from opdb.numeric import NumericTruthStore
from opdb.persistent import PersistentTruthStore


class ExternalReopen(unittest.TestCase):
    def test_external_change_and_legacy_metadata(self):
        for store in (NumericTruthStore, PersistentTruthStore):
            for case in ("clean", "insert", "update", "delete", "legacy", "null"):
                with self.subTest(store=store.__name__, case=case), tempfile.TemporaryDirectory() as work:
                    self.check_case(Path(work) / "store.sqlite", store, case)

    def check_case(self, path, store, case):
        numeric = store is NumericTruthStore

        def encode(n):
            return n.to_bytes(8, "big", signed=True) if numeric else b"x" * abs(n)

        model = {"grp/1": 4, "grp/2": 11, "other/3": 3}
        original = store(path)
        try:
            original.apply([("put", k, encode(v)) for k, v in model.items()])
        finally:
            original.close()
        table = "opdb_nlens_meta" if numeric else "opdb_lens_meta"
        db = sqlite3.connect(path)
        try:
            with db:
                if case == "insert":
                    model["grp/4"] = 50
                    db.execute("INSERT INTO opdb_source_kv(k,v) VALUES('grp/4', ?)", (encode(50),))
                elif case == "update":
                    model["grp/2"] = -7
                    db.execute("UPDATE opdb_source_kv SET v=? WHERE k='grp/2'", (encode(-7),))
                elif case == "delete":
                    del model["grp/1"]
                    db.execute("DELETE FROM opdb_source_kv WHERE k='grp/1'")
                elif case == "legacy":
                    db.execute(f"ALTER TABLE {table} DROP COLUMN lens_gen")
                elif case == "null":
                    db.execute(f"UPDATE {table} SET lens_gen=NULL")
        finally:
            db.close()
        for attempt in range(2):
            current = store(path)
            try:
                if attempt == 0 and case != "clean":
                    self.assertEqual(current.open_mode, "REBUILT")
                    self.assertIn("stale generation", current.open_reason)
                else:
                    self.assertEqual(current.open_mode, "PERSISTED")
                    self.assertFalse(current.open_reason)
                for group in ("grp", "other", "empty"):
                    vals = [v for k, v in model.items() if k.startswith(group + "/")]
                    if numeric:
                        r = current.numeric_stats(group)
                        self.assertEqual((r.count, r.total, r.minimum, r.maximum),
                                         (len(vals), sum(vals), min(vals, default=None), max(vals, default=None)))
                    else:
                        r = current.group_stats(group)
                        self.assertEqual((r.row_count, r.value_bytes), (len(vals), sum(map(abs, vals))))
            finally:
                current.close()
