import importlib.util
import os
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXPERIMENT = ROOT / "experiments" / "task_101_mixed_batch.py"


def load_experiment():
    spec = importlib.util.spec_from_file_location("task_101_mixed_batch", EXPERIMENT)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


exp = load_experiment()
from opdb import TruthStore


def reference_apply(operations):
    """Independent plain-dict model of put/delete semantics."""
    rows = {}
    for op in operations:
        if op[0] == "put":
            rows[op[1]] = op[2]
        elif op[0] == "delete":
            rows.pop(op[1], None)
        else:
            raise ValueError(f"unknown operation: {op!r}")
    return rows


def reference_group_stats(rows):
    """Independent group aggregation: group is text before the first '/'."""
    totals = {}
    for key, value in rows.items():
        group = key.split("/", 1)[0]
        count, size = totals.get(group, (0, 0))
        totals[group] = (count + 1, size + len(value))
    return totals


def run_workload(ordering, lens_mode, batches=exp.DEFAULT_BATCHES):
    operations = exp.build_workload(ordering)
    chunks = exp.split_batches(operations, batches)
    with tempfile.TemporaryDirectory(prefix="opdb-task101-test-") as tmp:
        store = TruthStore(os.path.join(tmp, "store.sqlite"), lens=lens_mode == "lens")
        try:
            for chunk in chunks:
                store.apply(chunk)
            snapshot = store.snapshot()
            actual = dict(snapshot.rows)
            row_count = snapshot.row_count
            groups = {}
            for group in sorted({k.split("/", 1)[0] for k in actual}):
                stats = store.group_stats(group)
                groups[group] = (stats.row_count, stats.value_bytes)
            empty = store.group_stats("no-such-group")
            empty_pair = (empty.row_count, empty.value_bytes)
        finally:
            store.close()
    return operations, actual, row_count, groups, empty_pair


class Task101MixedBatchTest(unittest.TestCase):
    def assert_workload_matches_model(self, ordering, lens_mode):
        operations, actual, row_count, groups, empty_pair = run_workload(ordering, lens_mode)
        expected = reference_apply(operations)
        expected_groups = reference_group_stats(expected)
        self.assertEqual(len(operations), exp.OPERATIONS_PER_WORKLOAD)
        self.assertEqual(actual, expected)
        self.assertEqual(row_count, len(expected))
        self.assertEqual(groups, expected_groups)
        self.assertEqual(empty_pair, (0, 0))

    def test_contiguous_source_only(self):
        self.assert_workload_matches_model("contiguous", "source_only")

    def test_contiguous_lens(self):
        self.assert_workload_matches_model("contiguous", "lens")

    def test_mixed_source_only(self):
        self.assert_workload_matches_model("mixed", "source_only")

    def test_mixed_lens(self):
        self.assert_workload_matches_model("mixed", "lens")

    def test_deterministic_workload_same_multiset(self):
        cases = [
            ("contiguous", "mixed"),
            ("mixed", "contiguous"),
        ]
        for first, second in cases:
            with self.subTest(first=first, second=second):
                a = exp.build_workload(first)
                b = exp.build_workload(second)
                self.assertEqual(len(a), exp.OPERATIONS_PER_WORKLOAD)
                self.assertEqual(len(b), exp.OPERATIONS_PER_WORKLOAD)
                self.assertEqual(sorted(a, key=repr), sorted(b, key=repr))
                self.assertEqual(a, exp.build_workload(first))
                self.assertEqual(b, exp.build_workload(second))
                # The two orderings share the same multiset of operations but
                # apply them in different orders, so their final states (and
                # therefore group stats) may legitimately differ. Each ordering
                # must still match the independent model of its own sequence.
                self.assertEqual(
                    reference_group_stats(reference_apply(a)),
                    reference_group_stats(reference_apply(exp.build_workload(first))),
                )
                self.assertEqual(
                    reference_group_stats(reference_apply(b)),
                    reference_group_stats(reference_apply(exp.build_workload(second))),
                )

    def test_group_stats_independence(self):
        operations = [
            ("put", "g0/a", b"x"),
            ("put", "g0/b", b"yy"),
            ("put", "g1/c", b"zzz"),
            ("delete", "g0/a"),
            ("delete", "g0/missing"),
            ("put", "g0/b", b"w"),
            ("put", "g2/d", b""),
        ]
        state = reference_apply(operations)
        self.assertEqual(state, {"g0/b": b"w", "g1/c": b"zzz", "g2/d": b""})
        self.assertEqual(
            reference_group_stats(state),
            {"g0": (1, 1), "g1": (1, 3), "g2": (1, 0)},
        )
        with tempfile.TemporaryDirectory(prefix="opdb-task101-test-") as tmp:
            store = TruthStore(os.path.join(tmp, "store.sqlite"), lens=True)
            try:
                store.apply(operations)
                for group, (count, size) in reference_group_stats(state).items():
                    stats = store.group_stats(group)
                    self.assertEqual((stats.row_count, stats.value_bytes), (count, size))
                empty = store.group_stats("absent")
                self.assertEqual((empty.row_count, empty.value_bytes), (0, 0))
            finally:
                store.close()


if __name__ == "__main__":
    unittest.main()
