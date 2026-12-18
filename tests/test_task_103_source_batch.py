import os
import sqlite3
import tempfile
import unittest

from opdb import TruthStore


def _oracle_rows(path):
    conn = sqlite3.connect(path)
    try:
        return dict(conn.execute("SELECT k, v FROM opdb_source_kv").fetchall())
    finally:
        conn.close()


def _oracle_seq(path):
    conn = sqlite3.connect(path)
    try:
        return conn.execute(
            "SELECT commit_seq FROM opdb_meta WHERE singleton=1"
        ).fetchone()[0]
    finally:
        conn.close()


def _apply_oracle(model, ops):
    for op in ops:
        if op[0] == "put":
            model[op[1]] = op[2]
        else:
            model.pop(op[1], None)


class SourceBatchTest(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.path = os.path.join(self._tmp.name, "source.db")
        self.store = TruthStore(self.path)
        self.model = {}

    def tearDown(self):
        self.store.close()
        self._tmp.cleanup()

    def _check(self, store=None):
        store = store or self.store
        self.assertEqual(_oracle_rows(self.path), self.model)
        self.assertEqual(dict(store.scan(limit=1000)), self.model)

    def _run(self, ops):
        self.store.apply(ops)
        _apply_oracle(self.model, ops)
        self._check()

    def test_put_batch_unicode_empty_and_duplicates(self):
        self._run([
            ("put", "g/ключ", b""),
            ("put", "g/ключ", b"second"),
            ("put", "g/ключ", b"third"),
            ("put", "g/emoji-\U0001f600", b"\x00\xff"),
            ("put", "g/emoji-\U0001f600", b""),
        ])

    def test_delete_batch_absent_and_duplicates(self):
        self._run([("put", "g/a", b"1"), ("put", "g/b", b"22")])
        self._run([
            ("delete", "g/a"),
            ("delete", "g/missing"),
            ("delete", "g/a"),
            ("delete", "g/b"),
            ("delete", "g/missing"),
        ])

    def test_mixed_empty_and_single_operations(self):
        self._run([])
        self._run([("put", "g/one", b"x")])
        self._run([("delete", "g/one")])
        self._run([
            ("put", "g/a", b"1"),
            ("put", "g/b", b"2"),
            ("delete", "g/a"),
            ("put", "g/a", b"3"),
            ("delete", "g/absent"),
            ("put", "g/c", b""),
        ])

    def test_lens_group_counts_and_bytes_after_reopen(self):
        lens_path = os.path.join(self._tmp.name, "lens.db")
        with TruthStore(lens_path, lens=True) as lens:
            lens.apply([
                ("put", "g/a", b"123"),
                ("put", "g/a", b"1"),
                ("put", "g/b", b""),
                ("put", "h/x", b"abcd"),
                ("delete", "g/absent"),
            ])
            self.assertEqual(lens.group_stats("g").row_count, 2)
            self.assertEqual(lens.group_stats("g").value_bytes, 1)
            self.assertEqual(lens.group_stats("h").row_count, 1)
            self.assertEqual(lens.group_stats("h").value_bytes, 4)
            lens.apply([("delete", "g/a"), ("delete", "g/b")])
            self.assertEqual(lens.group_stats("g").row_count, 0)
            self.assertEqual(lens.group_stats("g").value_bytes, 0)
        with TruthStore(lens_path, lens=True) as lens:
            self.assertEqual(lens.group_stats("g").row_count, 0)
            self.assertEqual(lens.group_stats("h").row_count, 1)
            self.assertEqual(lens.group_stats("h").value_bytes, 4)

    def test_invalid_final_operation_leaves_rows_and_seq(self):
        self._run([("put", "g/a", b"1"), ("put", "g/b", b"2")])
        seq = _oracle_seq(self.path)
        with self.assertRaises(ValueError):
            self.store.apply([
                ("put", "g/a", b"changed"),
                ("put", "g/c", b"new"),
                ("put", "g/d", 123),
            ])
        self.assertEqual(_oracle_rows(self.path), self.model)
        self.assertEqual(_oracle_seq(self.path), seq)
        self._run([("put", "g/a", b"changed"), ("put", "g/c", b"new")])

    def test_abort_midway_through_executemany_rolls_back(self):
        self._run([("put", "g/a", b"1"), ("put", "g/b", b"2")])
        seq = _oracle_seq(self.path)
        real = self.store._db

        class AbortAfterFirst:
            def __init__(self, inner):
                self._inner = inner
                self._calls = 0

            def executemany(self, sql, params):
                self._calls += 1
                if self._calls == 1:
                    it = iter(params)
                    first = next(it)
                    self._inner.execute(sql, first)
                    raise sqlite3.OperationalError("injected abort")
                return self._inner.executemany(sql, params)

            def __getattr__(self, name):
                return getattr(self._inner, name)

        self.store._db = AbortAfterFirst(real)
        try:
            with self.assertRaises(sqlite3.OperationalError):
                self.store.apply([
                    ("put", "g/a", b"changed"),
                    ("put", "g/c", b"new"),
                    ("put", "g/d", b"newer"),
                ])
        finally:
            self.store._db = real
        self.assertEqual(_oracle_rows(self.path), self.model)
        self.assertEqual(_oracle_seq(self.path), seq)
        self._run([
            ("put", "g/a", b"changed"),
            ("put", "g/c", b"new"),
            ("put", "g/d", b"newer"),
        ])


if __name__ == "__main__":
    unittest.main()
