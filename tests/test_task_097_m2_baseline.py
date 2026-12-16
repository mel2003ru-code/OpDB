"""Tests for TASK-097 M2 comparable batch-write baseline benchmark."""
from __future__ import annotations
import importlib.util
import json
import os
import random
import sqlite3
import statistics
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
REPO_ROOT = Path(__file__).resolve().parents[1]
BENCHMARK_PATH = REPO_ROOT / 'experiments' / 'task_097_m2_baseline.py'
EXPECTED_M1_SHA = 'e599dd4d3f303756a3d83523fc65aacd2e67d31f'

def _load_benchmark():
    spec = importlib.util.spec_from_file_location('task_097_m2_baseline', str(BENCHMARK_PATH))
    if spec is None or spec.loader is None:
        raise RuntimeError('cannot load benchmark module')
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module
bench = _load_benchmark()

def get_sha(path: Path) -> str:
    """Return the Git SHA of the checkout at *path*."""
    return subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=str(path)).decode().strip()

def run_benchmark_process(repo_path: Path, db_path: Path, lens: bool, scenario: str, seed: int, batches: int) -> dict:
    """Run the benchmark child process for one scenario and return its JSON."""
    cmd = [sys.executable, str(BENCHMARK_PATH), '--child', '--repo', str(repo_path), '--db', str(db_path), '--lens', 'on' if lens else 'off', '--scenario', scenario, '--seed', str(seed), '--batches', str(batches)]
    env = dict(os.environ)
    env.pop('PYTHONPATH', None)
    proc = subprocess.run(cmd, capture_output=True, text=True, env=env, check=False)
    if proc.returncode != 0:
        raise RuntimeError('child failed (%d): %s' % (proc.returncode, proc.stderr.strip()))
    return json.loads(proc.stdout)

class TestWorkloadGeneration(unittest.TestCase):

    def test_deterministic_for_same_seed(self):
        for scenario in bench.SCENARIOS:
            first = bench.generate_ops(scenario, random.Random(1234))
            second = bench.generate_ops(scenario, random.Random(1234))
            self.assertEqual(first, second)
            self.assertEqual(len(first), bench.OPS_PER_BATCH)

    def test_different_seeds_differ(self):
        first = bench.generate_ops('inserts', random.Random(1))
        second = bench.generate_ops('inserts', random.Random(2))
        self.assertNotEqual(first, second)

    def test_scenario_shapes(self):
        inserts = bench.generate_ops('inserts', random.Random(7))
        self.assertTrue(all((op[0] == 'put' for op in inserts)))
        self.assertTrue(all((op[1].startswith('g1/') for op in inserts)))
        overwrites = bench.generate_ops('overwrites', random.Random(7))
        self.assertTrue(all((op[0] == 'put' for op in overwrites)))
        self.assertTrue(all((op[1].startswith('g0/init_') for op in overwrites)))
        deletes = bench.generate_ops('deletes', random.Random(7))
        self.assertTrue(all((op[0] == 'delete' for op in deletes)))
        self.assertTrue(all((op[1].startswith('g0/init_') for op in deletes)))
        repeated = bench.generate_ops('repeated_keys', random.Random(7))
        self.assertTrue(all((op[0] == 'put' for op in repeated)))
        keys = {op[1] for op in repeated}
        self.assertLessEqual(len(keys), 11)
        self.assertTrue(all((op[1].startswith('g0/init_') for op in repeated)))

    def test_unknown_scenario_rejected(self):
        with self.assertRaises(ValueError):
            bench.generate_ops('nope', random.Random(1))

class TestOracle(unittest.TestCase):

    def test_model_apply_and_group_expectations(self):
        model: dict[str, bytes] = {}
        bench.apply_model(model, [('put', 'g0/a', b'123'), ('put', 'g1/b', b'45')])
        bench.apply_model(model, [('put', 'g0/a', b'1'), ('delete', 'g1/b')])
        self.assertEqual(model, {'g0/a': b'1'})
        self.assertEqual(bench._expected_group(model, 'g0'), (1, 1))
        self.assertEqual(bench._expected_group(model, 'g1'), (0, 0))

    def test_oracle_checks_source_rows_and_lens(self):
        from opdb.core import TruthStore
        with tempfile.TemporaryDirectory() as tmp:
            db_path = Path(tmp) / 'oracle.db'
            store = TruthStore(str(db_path), lens=True)
            try:
                model: dict[str, bytes] = {}
                ops = [('put', 'g0/init_0', b'X' * 10), ('put', 'g0/init_1', b'X' * 10), ('put', 'g1/new_0', b'Y' * 5)]
                store.apply(ops)
                bench.apply_model(model, ops)
                bench.check_oracle('inserts', model, store, db_path)
                bad = dict(model)
                bad['g0/init_0'] = b'Z' * 10
                with self.assertRaises(ValueError):
                    bench.check_oracle('inserts', bad, store, db_path)
                bad_group = dict(model)
                bad_group['g1/new_0'] = b'Y' * 6
                with self.assertRaises(ValueError):
                    bench.check_oracle('inserts', bad_group, store, db_path)
            finally:
                store.close()

    def test_source_rows_read_from_separate_connection(self):
        from opdb.core import TruthStore
        with tempfile.TemporaryDirectory() as tmp:
            db_path = Path(tmp) / 'source.db'
            store = TruthStore(str(db_path), lens=False)
            try:
                store.apply([('put', 'g0/a', b'abc'), ('put', 'g1/b', b'de')])
                rows = bench._read_source_rows(db_path)
                self.assertEqual(rows, {'g0/a': b'abc', 'g1/b': b'de'})
            finally:
                store.close()

class TestTimingSummary(unittest.TestCase):

    def test_summarise_median_variability_and_raw(self):
        samples = [10, 20, 30, 40, 50]
        summary = bench.summarise(samples)
        self.assertEqual(summary['count'], 5)
        self.assertEqual(summary['median_ns'], 30)
        self.assertEqual(summary['min_ns'], 10)
        self.assertEqual(summary['max_ns'], 50)
        self.assertEqual(summary['samples_ns'], samples)
        self.assertAlmostEqual(summary['stdev_ns'], statistics.stdev(samples))

    def test_summarise_rejects_empty(self):
        with self.assertRaises(ValueError):
            bench.summarise([])

    def test_overhead_and_change_percentages(self):
        self.assertEqual(bench._overhead_pct(100.0, 150.0), 50.0)
        self.assertEqual(bench._overhead_pct(100.0, 50.0), -50.0)
        self.assertEqual(bench._overhead_pct(0.0, 50.0), 0.0)
        self.assertEqual(bench._change_pct(100.0, 75.0), 25.0)
        self.assertEqual(bench._change_pct(100.0, 125.0), -25.0)
        self.assertEqual(bench._change_pct(0.0, 125.0), 0.0)

class TestSubprocessIsolation(unittest.TestCase):

    def test_child_uses_verified_module_path_and_sha(self):
        with tempfile.TemporaryDirectory() as tmp:
            db_path = Path(tmp) / 'child.db'
            result = run_benchmark_process(REPO_ROOT, db_path, False, 'inserts', 97, 2)
            self.assertEqual(result['sha'], get_sha(REPO_ROOT))
            self.assertEqual(Path(result['module_file']).resolve(), (REPO_ROOT / 'opdb' / 'core.py').resolve())
            self.assertEqual(len(result['samples_ns']), 2)
            self.assertTrue(all((isinstance(x, int) and x >= 0 for x in result['samples_ns'])))

    def test_child_rejects_wrong_module_path(self):
        with tempfile.TemporaryDirectory() as tmp:
            db_path = Path(tmp) / 'wrong.db'
            with self.assertRaises(RuntimeError):
                run_benchmark_process(Path(tmp), db_path, False, 'inserts', 97, 1)

    def test_expected_m1_sha_pinned(self):
        self.assertEqual(bench.EXPECTED_M1_SHA, EXPECTED_M1_SHA)
        self.assertEqual(EXPECTED_M1_SHA, 'e599dd4d3f303756a3d83523fc65aacd2e67d31f')

class TestRunTimedBatches(unittest.TestCase):

    def test_small_run_returns_samples_and_checks_oracle(self):
        with tempfile.TemporaryDirectory() as tmp:
            db_path = Path(tmp) / 'timed.db'
            samples = bench.run_timed_batches(REPO_ROOT, db_path, True, 'repeated_keys', 97, 2)
            self.assertEqual(len(samples), 2)
            self.assertTrue(all((isinstance(x, int) and x >= 0 for x in samples)))
            conn = sqlite3.connect(str(db_path))
            try:
                count = conn.execute('SELECT COUNT(*) FROM opdb_source_kv').fetchone()[0]
            finally:
                conn.close()
            self.assertGreater(count, 0)
if __name__ == '__main__':
    unittest.main()
