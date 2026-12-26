"""TASK-153: durable Source generation counter and SQLite triggers.

Expected counter values come from a plain SQL/Python model of the
opdb_source_kv writes, never from the implementation under test.
"""
import sqlite3
import tempfile
import unittest
from pathlib import Path

from opdb.core import TruthStore
from opdb.numeric import NumericTruthStore


def _raw_generation(path):
    """Read the counter with a plain sqlite3 connection; None if absent."""
    db = sqlite3.connect(str(path))
    try:
        try:
            row = db.execute(
                "SELECT generation FROM opdb_source_gen WHERE singleton=1"
            ).fetchone()
        except sqlite3.OperationalError:
            return None
        return None if row is None else row[0]
    finally:
        db.close()


def _raw_rows(path):
    db = sqlite3.connect(str(path))
    try:
        return db.execute(
            "SELECT k,v FROM opdb_source_kv ORDER BY k COLLATE BINARY"
        ).fetchall()
    finally:
        db.close()


def _raw_exec(path, sql, params=()):
    db = sqlite3.connect(str(path))
    try:
        db.execute(sql, params)
        db.commit()
    finally:
        db.close()


def _trigger_names(path):
    db = sqlite3.connect(str(path))
    try:
        return sorted(
            r[0] for r in db.execute(
                "SELECT name FROM sqlite_master WHERE type='trigger' "
                "AND tbl_name='opdb_source_kv'"
            )
        )
    finally:
        db.close()


class SourceGenerationTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.path = Path(self._tmp.name) / "store.db"

    def test_truth_store_put_and_delete_advance_counter(self):
        expected = 0
        with TruthStore(self.path) as store:
            store.put("a", b"1")
            expected += 1
            self.assertEqual(_raw_generation(self.path), expected)
            store.put("a", b"2")
            expected += 1
            self.assertEqual(_raw_generation(self.path), expected)
            store.delete("a")
            expected += 1
            self.assertEqual(_raw_generation(self.path), expected)
            store.delete("missing")
            self.assertEqual(_raw_generation(self.path), expected)
        self.assertEqual(_raw_rows(self.path), [])

    def test_numeric_store_put_and_delete_advance_counter(self):
        expected = 0
        with NumericTruthStore(self.path) as store:
            store.put("g1", (7).to_bytes(8, "big", signed=True))
            expected += 1
            self.assertEqual(_raw_generation(self.path), expected)
            store.delete("g1")
            expected += 1
            self.assertEqual(_raw_generation(self.path), expected)
        self.assertEqual(_raw_rows(self.path), [])

    def test_external_writes_while_closed_advance_counter(self):
        with TruthStore(self.path) as store:
            store.put("k", b"v0")
        expected = 1
        self.assertEqual(_raw_generation(self.path), expected)
        _raw_exec(self.path, "INSERT INTO opdb_source_kv(k,v) VALUES (?,?)",
                  ("ext", b"x"))
        expected += 1
        self.assertEqual(_raw_generation(self.path), expected)
        _raw_exec(self.path, "UPDATE opdb_source_kv SET v=? WHERE k=?",
                  (b"x2", "ext"))
        expected += 1
        self.assertEqual(_raw_generation(self.path), expected)
        _raw_exec(self.path, "DELETE FROM opdb_source_kv WHERE k=?", ("ext",))
        expected += 1
        self.assertEqual(_raw_generation(self.path), expected)
        self.assertEqual(_raw_rows(self.path), [("k", b"v0")])

    def test_legacy_file_gets_counter_and_triggers_without_data_loss(self):
        db = sqlite3.connect(str(self.path))
        try:
            db.execute(
                "CREATE TABLE opdb_source_kv "
                "(k TEXT PRIMARY KEY COLLATE BINARY NOT NULL, v BLOB NOT NULL)"
            )
            db.execute(
                "CREATE TABLE opdb_meta "
                "(singleton INTEGER PRIMARY KEY CHECK(singleton=1), "
                "commit_seq INTEGER NOT NULL)"
            )
            db.execute("INSERT INTO opdb_meta VALUES(1,3)")
            db.execute("INSERT INTO opdb_source_kv VALUES('legacy',?)", (b"old",))
            db.commit()
        finally:
            db.close()
        self.assertIsNone(_raw_generation(self.path))
        self.assertEqual(_trigger_names(self.path), [])
        with TruthStore(self.path) as store:
            self.assertEqual(store.get("legacy"), b"old")
        self.assertEqual(_raw_generation(self.path), 0)
        self.assertEqual(len(_trigger_names(self.path)), 3)
        self.assertEqual(_raw_rows(self.path), [("legacy", b"old")])
        _raw_exec(self.path, "INSERT INTO opdb_source_kv(k,v) VALUES (?,?)",
                  ("new", b"n"))
        _raw_exec(self.path, "UPDATE opdb_source_kv SET v=? WHERE k=?",
                  (b"n2", "new"))
        _raw_exec(self.path, "DELETE FROM opdb_source_kv WHERE k=?", ("new",))
        self.assertEqual(_raw_generation(self.path), 3)
        self.assertEqual(_raw_rows(self.path), [("legacy", b"old")])

    def test_reopen_preserves_generation_and_does_not_duplicate_triggers(self):
        with TruthStore(self.path) as store:
            store.put("a", b"1")
            store.put("b", b"2")
        self.assertEqual(_raw_generation(self.path), 2)
        names = _trigger_names(self.path)
        self.assertEqual(len(names), 3)
        for _ in range(2):
            with TruthStore(self.path) as store:
                self.assertEqual(store.get("a"), b"1")
            self.assertEqual(_raw_generation(self.path), 2)
            self.assertEqual(_trigger_names(self.path), names)
        with NumericTruthStore(self.path) as store:
            store.put("c", (1).to_bytes(8, "big", signed=True))
        self.assertEqual(_raw_generation(self.path), 3)
        self.assertEqual(_trigger_names(self.path), names)

    def test_reads_do_not_advance_counter(self):
        with TruthStore(self.path) as store:
            store.put("a", b"1")
        self.assertEqual(_raw_generation(self.path), 1)
        with TruthStore(self.path) as store:
            self.assertEqual(store.get("a"), b"1")
            self.assertEqual(store.scan(""), (("a", b"1"),))
            self.assertEqual(store.snapshot().row_count, 1)
        self.assertEqual(_raw_generation(self.path), 1)


if __name__ == "__main__":
    unittest.main()
