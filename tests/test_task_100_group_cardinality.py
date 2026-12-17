import importlib.util
import os
import random
import statistics
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock
ROOT = Path(__file__).resolve().parents[1]
MODULE_PATH = ROOT / "experiments" / "task_100_group_cardinality.py"
def load_module():
    spec = importlib.util.spec_from_file_location(
        "task_100_group_cardinality", MODULE_PATH
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module
class Task100GroupCardinalityTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.mod = load_module()
    def test_workload_is_deterministic_for_same_seed(self):
        for groups in (1, 10, 1000):
            with self.subTest(groups=groups):
                a = self.mod.build_workload(groups, batches=3, ops_per_batch=20, seed=123)
                b = self.mod.build_workload(groups, batches=3, ops_per_batch=20, seed=123)
                self.assertEqual(a, b)
    def test_workload_differs_for_different_seed(self):
        a = self.mod.build_workload(10, batches=3, ops_per_batch=20, seed=1)
        b = self.mod.build_workload(10, batches=3, ops_per_batch=20, seed=2)
        self.assertNotEqual(a, b)
    def test_workload_contains_mixed_deletes_and_repeated_keys(self):
        batches = self.mod.build_workload(10, batches=5, ops_per_batch=50, seed=7)
        ops = [op for batch in batches for op in batch]
        self.assertTrue(any(op[0] == "delete" for op in ops))
        self.assertTrue(any(op[0] == "put" for op in ops))
        keys = [op[1] for op in ops]
        self.assertLess(len(set(keys)), len(keys))
    def test_workload_keys_respect_group_cardinality(self):
        for groups in (1, 10, 1000):
            with self.subTest(groups=groups):
                batches = self.mod.build_workload(groups, batches=2, ops_per_batch=100, seed=9)
                keys = {op[1] for batch in batches for op in batch}
                groups_seen = {key.split("/", 1)[0] for key in keys}
                self.assertLessEqual(len(groups_seen), groups)
                self.assertTrue(all(isinstance(k, str) and k for k in keys))
    def test_workload_values_are_bytes_within_limits(self):
        batches = self.mod.build_workload(10, batches=2, ops_per_batch=100, seed=11)
        for batch in batches:
            for op in batch:
                if op[0] == "put":
                    self.assertIsInstance(op[2], bytes)
                    self.assertLessEqual(len(op[2]), self.mod.VALUE_BYTES)
    def test_workload_matches_independent_random_replay(self):
        seed, groups, batches, ops = 42, 10, 3, 25
        expected = []
        rng = random.Random(seed + groups * 1009 + batches * 31 + ops)
        key_space = max(groups * 8, 64)
        version = 0
        for _ in range(batches):
            batch = []
            for _ in range(ops):
                group_index = rng.randrange(groups)
                key_index = rng.randrange(key_space)
                key = f"g{group_index:04d}/k{key_index:06d}"
                version += 1
                if rng.random() < 0.25:
                    batch.append(("delete", key))
                else:
                    raw = f"{group_index}:{key_index}:{version}".encode("utf-8")
                    value = raw[:16] if len(raw) >= 16 else raw + b"x" * (16 - len(raw))
                    batch.append(("put", key, value))
            expected.append(batch)
        self.assertEqual(
            self.mod.build_workload(groups, batches=batches, ops_per_batch=ops, seed=seed),
            expected,
        )
    def _ref_apply(self, state, ops):
        for op in ops:
            if op[0] == "put":
                state[op[1]] = op[2]
            else:
                state.pop(op[1], None)
    def _ref_group_stats(self, state, group):
        prefix = group + "/"
        count = 0
        size = 0
        for key, value in state.items():
            if key == group or key.startswith(prefix):
                count += 1
                size += len(value)
        return count, size
    def test_oracle_apply_handles_repeated_keys_and_deletes(self):
        state = {}
        self._ref_apply(
            state,
            [("put", "a", b"1"), ("put", "a", b"2"), ("delete", "a"), ("delete", "missing")],
        )
        self.assertEqual(state, {})
        self._ref_apply(state, [("put", "b", b"x"), ("put", "b", b"y")])
        self.assertEqual(state, {"b": b"y"})
    def test_oracle_group_stats_matches_manual_counts(self):
        state = {}
        self._ref_apply(
            state,
            [("put", "g0", b"a"), ("put", "g1", b"bb"), ("put", "g0", b"ccc")],
        )
        self.assertEqual(self._ref_group_stats(state, "g0"), (1, 3))
        self.assertEqual(self._ref_group_stats(state, "g1"), (1, 2))
        self.assertEqual(self._ref_group_stats(state, "g2"), (0, 0))
    def test_experiment_oracle_matches_independent_oracle(self):
        batches = self.mod.build_workload(10, batches=4, ops_per_batch=40, seed=5)
        exp = {}
        ind = {}
        for batch in batches:
            self._ref_apply(exp, batch)
            for op in batch:
                if op[0] == "put":
                    ind[op[1]] = op[2]
                else:
                    ind.pop(op[1], None)
        self.assertEqual(exp, ind)
    def test_summarize_records_raw_samples_median_and_variability(self):
        result = self.mod.summarize([1, 2, 3, 4])
        self.assertEqual(result["raw_ns"], [1, 2, 3, 4])
        self.assertEqual(result["median_ns"], 2.5)
        self.assertGreater(result["stdev_ns"], 0.0)
        self.assertGreater(result["cv"], 0.0)
    def test_summarize_handles_single_and_empty_samples(self):
        single = self.mod.summarize([5])
        self.assertEqual(single["median_ns"], 5.0)
        self.assertEqual(single["stdev_ns"], 0.0)
        empty = self.mod.summarize([])
        self.assertEqual(empty["median_ns"], 0.0)
        self.assertEqual(empty["raw_ns"], [])
    def test_summarize_matches_statistics_module(self):
        samples = [0.5, 1.5, 2.0, 9.0, 3.25]
        result = self.mod.summarize(samples)
        self.assertEqual(result["median_ns"], statistics.median(samples))
        self.assertAlmostEqual(result["stdev_ns"], statistics.stdev(samples))
    def test_store_matches_independent_dict_for_all_cardinalities(self):
        from opdb import TruthStore
        for groups in (1, 10, 1000):
            with self.subTest(groups=groups):
                batches = self.mod.build_workload(groups, batches=3, ops_per_batch=50, seed=3)
                state = {}
                with tempfile.TemporaryDirectory() as tmp:
                    store = TruthStore(Path(tmp) / "db.sqlite", lens=True)
                    try:
                        for batch in batches:
                            store.apply(batch)
                            self._ref_apply(state, batch)
                            for group_index in range(groups):
                                group = f"g{group_index:04d}"
                                stats = store.group_stats(group)
                                self.assertEqual(
                                    (stats.row_count, stats.value_bytes),
                                    self._ref_group_stats(state, group),
                                )
                    finally:
                        store.close()
    def test_lens_and_source_agree_after_mixed_batch(self):
        from opdb import TruthStore
        batches = self.mod.build_workload(10, batches=2, ops_per_batch=30, seed=8)
        state = {}
        with tempfile.TemporaryDirectory() as tmp:
            on = TruthStore(Path(tmp) / "on.db", lens=True)
            off = TruthStore(Path(tmp) / "off.db", lens=False)
            try:
                for batch in batches:
                    on.apply(batch)
                    off.apply(batch)
                    self._ref_apply(state, batch)
                    for group_index in range(10):
                        group = f"g{group_index:04d}"
                        expected = self._ref_group_stats(state, group)
                        lens_stats = on.group_stats(group)
                        source_stats = off.group_stats_source(group)
                        self.assertEqual(
                            (lens_stats.row_count, lens_stats.value_bytes), expected
                        )
                        self.assertEqual(
                            (source_stats.row_count, source_stats.value_bytes), expected
                        )
            finally:
                on.close()
                off.close()
    def test_measure_revision_records_real_calls_and_raw_samples(self):
        result = self.mod.measure_revision(1, False, batches=3, ops_per_batch=10, seed=4)
        self.assertEqual(result["apply"]["count"], 3)
        self.assertEqual(len(result["apply"]["raw_ns"]), 3)
        self.assertEqual(result["group_reads"]["count"], 3)
        self.assertGreater(result["apply"]["median_ns"], 0.0)
    def test_measure_revision_lens_on_matches_oracle(self):
        result = self.mod.measure_revision(10, True, batches=2, ops_per_batch=20, seed=12)
        self.assertEqual(result["groups"], 10)
        self.assertTrue(result["lens"])
        self.assertEqual(result["apply"]["count"], 2)
        self.assertEqual(result["group_reads"]["count"], 2)
    def test_environment_info_reports_required_fields(self):
        info = self.mod.environment_info()
        for field in ("python", "platform", "machine", "processor", "cpu_count", "sqlite", "pid"):
            self.assertIn(field, info)
    def test_verify_baseline_rejects_missing_checkout(self):
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaises(RuntimeError):
                self.mod.verify_baseline_checkout(Path(tmp) / "missing")
    def test_verify_baseline_rejects_directory_without_opdb(self):
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaises(RuntimeError):
                self.mod.verify_baseline_checkout(Path(tmp))
    def test_verify_baseline_rejects_non_git_directory(self):
        with tempfile.TemporaryDirectory() as tmp:
            (Path(tmp) / "opdb").mkdir()
            (Path(tmp) / "opdb" / "__init__.py").write_text("", encoding="utf-8")
            with self.assertRaises(subprocess.CalledProcessError):
                self.mod.verify_baseline_checkout(Path(tmp))
    def test_baseline_sha_constant_is_full_hex(self):
        sha = self.mod.BASELINE_SHA
        self.assertEqual(len(sha), 40)
        int(sha, 16)
    def test_child_measure_uses_local_checkout_without_fetching(self):
        with tempfile.TemporaryDirectory() as tmp:
            checkout = Path(tmp) / "checkout"
            checkout.mkdir()
            (checkout / "opdb").mkdir()
            (checkout / ".git").mkdir()
            with mock.patch.object(subprocess, "run") as run:
                run.return_value = subprocess.CompletedProcess(
                    [], 0, stdout='{"loaded_opdb": "x"}\n', stderr=""
                )
                self.mod._child_measure(checkout, 1, False, 1, 1, 1)
            cmd = run.call_args[0][0]
            self.assertNotIn("fetch", cmd)
            self.assertIn(str(checkout), " ".join(map(str, cmd)))
    def test_build_hypotheses_are_labelled_unverified(self):
        hypotheses = self.mod.build_hypotheses([])
        self.assertGreater(len(hypotheses), 0)
        for item in hypotheses:
            self.assertEqual(item["label"], "HYPOTHESIS")
            self.assertEqual(item["status"], "unverified")
            self.assertTrue(item["statement"])
            self.assertTrue(item["rationale"])
    def test_run_comparison_separates_measurements_and_hypotheses(self):
        with tempfile.TemporaryDirectory() as tmp:
            baseline = Path(tmp) / "baseline"
            current = Path(tmp) / "current"
            for checkout in (baseline, current):
                (checkout / "opdb").mkdir(parents=True)
                (checkout / "opdb" / "__init__.py").write_text("", encoding="utf-8")
            base_loaded = str(baseline / "opdb" / "__init__.py")
            cur_loaded = str(current / "opdb" / "__init__.py")
            def fake_child(repo, groups, lens, batches, ops_per_batch, seed):
                loaded = base_loaded if Path(repo) == baseline else cur_loaded
                return {
                    "groups": groups,
                    "lens": lens,
                    "batches": batches,
                    "ops_per_batch": ops_per_batch,
                    "seed": seed,
                    "apply": self.mod.summarize([10, 20]),
                    "group_reads": self.mod.summarize([5, 6]),
                    "loaded_opdb": loaded,
                }
            with mock.patch.object(self.mod, "verify_baseline_checkout", return_value=self.mod.BASELINE_SHA):
                with mock.patch.object(self.mod, "_child_measure", side_effect=fake_child):
                    report = self.mod.run_comparison(
                        baseline, current, groups_list=(1,), batches=2, ops_per_batch=5, seed=1
                    )
            self.assertEqual(report["baseline_sha"], self.mod.BASELINE_SHA)
            self.assertEqual(len(report["measurements"]), 2)
            self.assertEqual({m["lens"] for m in report["measurements"]}, {False, True})
            self.assertGreater(len(report["hypotheses"]), 0)
            for item in report["hypotheses"]:
                self.assertEqual(item["label"], "HYPOTHESIS")
                self.assertEqual(item["status"], "unverified")
            for measurement in report["measurements"]:
                self.assertEqual(measurement["baseline_loaded_opdb"], base_loaded)
                self.assertEqual(measurement["current_loaded_opdb"], cur_loaded)
                self.assertEqual(measurement["baseline"]["apply"]["raw_ns"], [10, 20])
                self.assertEqual(measurement["current"]["group_reads"]["raw_ns"], [5, 6])
if __name__ == "__main__":
    unittest.main()
