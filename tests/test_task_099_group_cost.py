import importlib.util
import os
from pathlib import Path
import sqlite3
import statistics
import sys
import tempfile
import time
import types
import unittest

REPO_ROOT = Path(__file__).resolve().parents[1]
CORE_PATH = REPO_ROOT / "opdb" / "core.py"
LENS_PATH = REPO_ROOT / "opdb" / "lens.py"
BENCH_PATH = REPO_ROOT / "experiments" / "task_099_group_cost.py"


def _load_package():
    """Load the real opdb package from this checkout without relying on sys.path."""
    name = "opdb"
    if name in sys.modules:
        return sys.modules[name]
    pkg = types.ModuleType(name)
    pkg.__path__ = [str(REPO_ROOT / "opdb")]
    pkg.__package__ = name
    sys.modules[name] = pkg
    for mod in ("core", "lens"):
        full = f"{name}.{mod}"
        if full in sys.modules:
            continue
        spec = importlib.util.spec_from_file_location(
            full, REPO_ROOT / "opdb" / f"{mod}.py"
        )
        module = importlib.util.module_from_spec(spec)
        sys.modules[full] = module
        spec.loader.exec_module(module)
    return pkg


_load_package()
from opdb.core import TruthStore  # noqa: E402
from opdb.lens import group_of, source_stats  # noqa: E402


def _oracle_group(key: str) -> str:
    """Independent group derivation: first segment before the first slash."""
    index = key.find("/")
    return key if index < 0 else key[:index]


def _oracle_stats(model: dict, group: str):
    count = 0
    total = 0
    for key, value in model.items():
        if _oracle_group(key) == group:
            count += 1
            total += len(value)
    return count, total


def _direct_source_stats(db: sqlite3.Connection, group: str):
    """Independent direct Source query, not using lens.source_stats."""
    rows = db.execute(
        "SELECT k, typeof(v), length(v) FROM opdb_source_kv"
    ).fetchall()
    count = 0
    total = 0
    for key, storage, size in rows:
        if storage != "blob":
            raise AssertionError("unexpected storage type")
        if _oracle_group(key) == group:
            count += 1
            total += size
    return count, total


def _apply_model(model: dict, batch):
    for op in batch:
        if op[0] == "put":
            model[op[1]] = op[2]
        else:
            model.pop(op[1], None)


class _StrSubclass(str):
    pass


class GroupCostTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.db_path = Path(self._tmp.name) / "task099.sqlite"

    def _open(self, lens=True):
        store = TruthStore(self.db_path, lens=lens)
        self.addCleanup(store.close)
        return store

    def _check_all_groups(self, store, model, groups):
        for group in groups:
            expected = _oracle_stats(model, group)
            lens_stats = store.group_stats(group)
            self.assertEqual((lens_stats.row_count, lens_stats.value_bytes), expected)
            self.assertEqual(lens_stats.served_from, "LENS")
            source = store.group_stats_source(group)
            self.assertEqual((source.row_count, source.value_bytes), expected)
            self.assertEqual(source.served_from, "SOURCE")
            direct = _direct_source_stats(store._db, group)
            self.assertEqual(direct, expected)

    def test_mixed_puts_deletes_repeated_keys(self):
        store = self._open()
        model = {}
        groups = ["alpha", "beta", "gamma"]
        batches = [
            [
                ("put", "alpha/a", b"1"),
                ("put", "alpha/a", b"22"),
                ("put", "beta/b", b"333"),
                ("delete", "alpha/a"),
                ("put", "alpha/a", b"4444"),
                ("delete", "missing/x"),
                ("put", "gamma/c", b""),
            ],
            [
                ("delete", "beta/b"),
                ("put", "beta/b", b"5"),
                ("put", "beta/b", b"66"),
                ("delete", "beta/b"),
                ("put", "alpha/z", b"777777"),
            ],
            [
                ("delete", "alpha/z"),
                ("delete", "alpha/z"),
                ("put", "gamma/c", b"8"),
                ("put", "gamma/c", b"99"),
            ],
        ]
        for batch in batches:
            store.apply(batch)
            _apply_model(model, batch)
            self._check_all_groups(store, model, groups)

    def test_unicode_and_missing_keys(self):
        store = self._open()
        model = {}
        groups = ["grüppe", "日本語", "emoji😀", "missing", ""]
        batch = [
            ("put", "grüppe/ключ", "значение".encode("utf-8")),
            ("put", "grüppe/ключ", b"x"),
            ("put", "日本語/キー", "値".encode("utf-8")),
            ("put", "emoji😀/k", b"12345"),
            ("delete", "日本語/absent"),
            ("delete", "grüppe/ключ"),
            ("put", "grüppe/other", b"abc"),
        ]
        store.apply(batch)
        _apply_model(model, batch)
        self._check_all_groups(store, model, groups)

    def test_rollback_preserves_lens_and_source(self):
        store = self._open()
        model = {}
        groups = ["alpha", "beta"]
        first = [
            ("put", "alpha/a", b"1"),
            ("put", "beta/b", b"22"),
            ("put", "alpha/a", b"333"),
        ]
        store.apply(first)
        _apply_model(model, first)
        self._check_all_groups(store, model, groups)

        bad = [
            ("put", "alpha/a", b"changed"),
            ("delete", "beta/b"),
            ("put", "alpha/bad", 123),
        ]
        with self.assertRaises(ValueError):
            store.apply(bad)
        self._check_all_groups(store, model, groups)

        bad_key = [
            ("put", "alpha/a", b"changed"),
            ("put", "alpha/\x00bad", b"x"),
        ]
        with self.assertRaises(ValueError):
            store.apply(bad_key)
        self._check_all_groups(store, model, groups)

        snapshot = store.snapshot()
        self.assertEqual(dict(snapshot.rows), model)

    def test_second_connection_invalidates_lens(self):
        store = self._open()
        model = {}
        groups = ["alpha", "beta"]
        store.apply([("put", "alpha/a", b"1"), ("put", "beta/b", b"22")])
        _apply_model(model, [("put", "alpha/a", b"1"), ("put", "beta/b", b"22")])
        self._check_all_groups(store, model, groups)

        other = TruthStore(self.db_path, lens=False)
        self.addCleanup(other.close)
        other.apply([("put", "alpha/a", b"999"), ("put", "beta/c", b"3")])
        _apply_model(model, [("put", "alpha/a", b"999"), ("put", "beta/c", b"3")])

        for group in groups:
            expected = _oracle_stats(model, group)
            stats = store.group_stats(group)
            self.assertEqual((stats.row_count, stats.value_bytes), expected)
            self.assertEqual(_direct_source_stats(store._db, group), expected)

        store.apply([("delete", "beta/c")])
        _apply_model(model, [("delete", "beta/c")])
        self._check_all_groups(store, model, groups)

    def test_string_subclass_keys_preserve_behavior(self):
        store = self._open()
        model = {}
        groups = ["alpha", "beta"]
        key = _StrSubclass("alpha/sub")
        batch = [
            ("put", key, b"1"),
            ("put", key, b"22"),
            ("delete", key),
            ("put", _StrSubclass("beta/x"), b"333"),
        ]
        store.apply(batch)
        _apply_model(model, batch)
        self._check_all_groups(store, model, groups)

    def test_group_of_matches_independent_oracle(self):
        samples = [
            "alpha/a",
            "alpha",
            "a/b/c",
            "/leading",
            "grüppe/ключ",
            "日本語/キー",
            "emoji😀/k",
            "x//y",
        ]
        for key in samples:
            self.assertEqual(group_of(key), _oracle_group(key))

    def test_source_stats_matches_direct_query(self):
        store = self._open()
        batch = [
            ("put", "alpha/a", b"1"),
            ("put", "alpha/b", b"22"),
            ("put", "beta/c", b"333"),
            ("put", "alpha", b"4"),
        ]
        store.apply(batch)
        for group in ("alpha", "beta", "missing"):
            stats = source_stats(store._db, group)
            self.assertEqual(
                (stats.row_count, stats.value_bytes),
                _direct_source_stats(store._db, group),
            )


class BenchmarkContractTests(unittest.TestCase):
    def _load_bench(self):
        spec = importlib.util.spec_from_file_location(
            "task_099_group_cost_bench", BENCH_PATH
        )
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        return module

    def test_benchmark_accepts_local_baseline_and_records_samples(self):
        bench = self._load_bench()
        self.assertTrue(hasattr(bench, "main"))
        self.assertGreaterEqual(getattr(bench, "BATCHES", 0), 30)
        self.assertEqual(getattr(bench, "OPS_PER_BATCH", 0), 1000)
        self.assertIn("--baseline", BENCH_PATH.read_text(encoding="utf-8"))

    def test_summarize_reports_median_and_variability(self):
        bench = self._load_bench()
        samples = [5.0, 1.0, 3.0, 2.0, 4.0]
        summary = bench._summarize(samples)
        self.assertEqual(summary["count"], 5)
        self.assertEqual(summary["median_ms"], statistics.median(samples))
        self.assertEqual(summary["raw_ms"], samples)
        self.assertGreaterEqual(summary["iqr_ms"], 0.0)
        self.assertGreaterEqual(summary["stdev_ms"], 0.0)

    def test_workload_is_deterministic_and_has_expected_shape(self):
        bench = self._load_bench()
        first = bench._make_workload("repeated", 2, 10, 123)
        second = bench._make_workload("repeated", 2, 10, 123)
        self.assertEqual(first, second)
        self.assertEqual(len(first), 2)
        self.assertTrue(all(len(batch) == 10 for batch in first))
        distinct = bench._make_workload("distinct", 2, 10, 123)
        self.assertEqual(len(distinct), 2)
        self.assertTrue(all(len(batch) == 10 for batch in distinct))

    def test_worker_measures_real_apply_calls(self):
        bench = self._load_bench()
        payload = bench._run_worker(REPO_ROOT, "repeated", 2, 5, 7)
        self.assertEqual(len(payload["samples_ms"]), 2)
        self.assertTrue(all(value >= 0.0 for value in payload["samples_ms"]))
        for path in payload["loaded"].values():
            self.assertTrue(Path(path).resolve().is_relative_to(REPO_ROOT.resolve()))


if __name__ == "__main__":
    unittest.main()
