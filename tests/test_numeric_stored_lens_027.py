"""TASK-027: persisted numeric Lens corruption/recovery vs a Python dict oracle.

Every scenario writes a fresh file, closes it, corrupts only derived Lens
storage through a separate SQLite connection, and then checks two reopens.
"""
import os
import random
import sqlite3
import tempfile
import unittest

from opdb import NumericTruthStore


GROUPS = ("alpha", "beta", "gamma", "delta")
MISSING = "not-a-group"
DAMAGE = (
    ("negative_count",
     "UPDATE opdb_nlens_group SET n=-1 WHERE g=?", ("alpha",),
     "corrupt Lens row"),
    ("count_disagreement",
     "UPDATE opdb_nlens_group SET n=n+1 WHERE g=?", ("alpha",),
     "Lens rows disagree with stored totals"),
    ("missing_metadata",
     "DELETE FROM opdb_nlens_meta", (),
     "missing metadata"),
    ("unknown_version",
     "UPDATE opdb_nlens_meta SET schema_version=99", (),
     "incompatible schema version"),
    ("stale_generation",
     "UPDATE opdb_nlens_meta SET lens_seq=lens_seq+5", (),
     "stale generation"),
    ("changed_grouping",
     "UPDATE opdb_nlens_meta SET grouping='other'", (),
     "grouping function changed"),
)


def encode(number):
    return number.to_bytes(8, "big", signed=True)


def reference(model, group):
    # Independent reference: does not read OpDB's aggregates or group index.
    values = [value for key, value in model.items()
              if key.split("/", 1)[0] == group]
    return (len(values), sum(values), min(values, default=None),
            max(values, default=None))


class StoredNumericLensDamage027(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)

    def fresh_file(self, label, seed):
        path = os.path.join(self.temp.name, label + ".db")
        rng = random.Random(seed)
        model = {}
        # 72 distinct keys, four real groups, signed values and repeated
        # values. Keep all sums inside signed int64 so the Lens is supported.
        for group in GROUPS:
            for index in range(18):
                key = f"{group}/name{index:03d}"
                model[key] = rng.randint(-100_000, 100_000)
        ops = [("put", key, encode(value)) for key, value in model.items()]
        rng.shuffle(ops)
        store = NumericTruthStore(path)
        try:
            store.apply(ops)
            self.assertTrue(store.lens_enabled)
            self.assert_stats(store, model, require_lens=True)
        finally:
            store.close()
        return path, model

    def assert_stats(self, store, model, require_lens):
        for group in (*GROUPS, MISSING):
            want = reference(model, group)
            actual = store.numeric_stats(group)
            source = store.numeric_stats_source(group)
            self.assertEqual(
                (actual.count, actual.total, actual.minimum, actual.maximum),
                want, f"Lens mismatch for {group!r}"
            )
            self.assertEqual(
                (source.count, source.total, source.minimum, source.maximum),
                want, f"Source mismatch for {group!r}"
            )
            self.assertEqual(source.served_from, "SOURCE")
            if require_lens:
                self.assertEqual(actual.served_from, "LENS", group)

    def damage(self, path, sql, parameters=()):
        db = sqlite3.connect(path)
        try:
            with db:
                changed = db.execute(sql, parameters).rowcount
            self.assertGreater(changed, 0, "test must actually corrupt a row")
        finally:
            db.close()

    def test_undamaged_reopen_uses_saved_lens_without_rebuild(self):
        path, model = self.fresh_file("clean", 27001)
        store = NumericTruthStore(path)
        try:
            self.assertEqual(store.open_mode, "PERSISTED")
            self.assertEqual(store.open_reason, "")
            self.assert_stats(store, model, require_lens=True)
        finally:
            store.close()

    def test_six_independent_corruptions_rebuild_from_source(self):
        for index, (name, sql, args, expected_reason) in enumerate(DAMAGE):
            with self.subTest(damage=name):
                path, model = self.fresh_file(name, 27010 + index)
                self.damage(path, sql, args)
                reopened = NumericTruthStore(path)
                try:
                    self.assertEqual(reopened.open_mode, "REBUILT", name)
                    self.assertEqual(reopened.open_reason, expected_reason, name)
                    self.assert_stats(reopened, model, require_lens=True)
                finally:
                    reopened.close()

                again = NumericTruthStore(path)
                try:
                    self.assertEqual(again.open_mode, "PERSISTED", name)
                    self.assertEqual(again.open_reason, "", name)
                    self.assert_stats(again, model, require_lens=True)
                finally:
                    again.close()

    def test_damaged_value_index_is_not_validated_during_open(self):
        path, model = self.fresh_file("index-only", 27099)
        # Alter the extreme index row. Opening must still be PERSISTED;
        # numeric_stats must cross-check Source before serving its answer.
        key = max(
            (key for key in model if key.startswith("alpha/")),
            key=model.__getitem__,
        )
        self.damage(
            path,
            "UPDATE opdb_nlens_val SET x=x+1000 WHERE k=?",
            (key,),
        )
        store = NumericTruthStore(path)
        try:
            self.assertEqual(store.open_mode, "PERSISTED")
            self.assertEqual(store.open_reason, "")
            # The first lookup may use SOURCE, then a later one may use
            # rebuilt LENS. Both must match the independent Python model.
            self.assert_stats(store, model, require_lens=False)
            self.assert_stats(store, model, require_lens=False)
        finally:
            store.close()


if __name__ == "__main__":
    unittest.main()
