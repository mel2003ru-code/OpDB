"""TASK-097 M2 comparable batch-write baseline benchmark.

Measures Lens vs Source batch-write overhead across 30 seeded batches
per scenario (inserts, overwrites, deletes, repeated-keys) on fresh files.
Uses separate subprocesses with verified module paths and Git SHAs.
Records raw samples, medians, variability, machine and version data.
Checks Source rows and Lens aggregates against a separate Python model.
"""
from __future__ import annotations
import argparse
import json
import os
import platform
import random
import sqlite3
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path
EXPECTED_M1_SHA = 'e599dd4d3f303756a3d83523fc65aacd2e67d31f'
SCENARIOS = ['inserts', 'overwrites', 'deletes', 'repeated_keys']
BATCHES_PER_SCENARIO = 30
OPS_PER_BATCH = 1000
INITIAL_ROWS = 1000
INITIAL_VALUE = b'X' * 10
INITIAL_SEED = 97
WORKLOAD_DESCRIPTION = 'Each scenario runs 30 batches of 1000 operations against a fresh local SQLite file seeded with 1000 identical initial rows (g0/init_0..999, 10-byte values). Scenarios: inserts (new g1 keys), overwrites (existing g0 keys), deletes (existing g0 keys), repeated_keys (10 hot g0 keys). Lens enabled and disabled are measured separately for M1 and current. Setup, rebuild and cleanup are outside timed intervals.'
LIMITATIONS = 'Single machine, single process, local filesystem; SQLite WAL with synchronous=FULL; timings include Python validation and SQLite commit cost; no concurrency, no crash injection, no network filesystem; results are indicative only and do not establish the one-third target.'

def get_sha(path: Path) -> str:
    """Return the Git SHA of the checkout at *path*."""
    return subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=str(path)).decode().strip()

def _module_path(repo_path: Path) -> Path:
    """Return the opdb/core.py path inside *repo_path*."""
    return (Path(repo_path) / 'opdb' / 'core.py').resolve()

def _verify_module_path(repo_path: Path, module_file: str) -> None:
    """Ensure the imported opdb.core comes from *repo_path*."""
    expected = _module_path(repo_path)
    actual = Path(module_file).resolve()
    if actual != expected:
        raise RuntimeError('module path mismatch: expected %s, got %s' % (expected, actual))

def initialise_store(path: Path, lens: bool):
    """Create a TruthStore with identical initial rows (1000 puts)."""
    from opdb.core import TruthStore
    store = TruthStore(str(path), lens=lens)
    rng = random.Random(INITIAL_SEED)
    for idx in range(INITIAL_ROWS):
        key = 'g0/init_%d' % idx
        value = INITIAL_VALUE
        store.put(key, value)
    return store

def generate_ops(scenario: str, rng: random.Random) -> list[tuple]:
    """Generate OPS_PER_BATCH operations for *scenario* using *rng*."""
    ops: list[tuple] = []
    if scenario == 'inserts':
        for _ in range(OPS_PER_BATCH):
            key = 'g1/new_%d' % rng.randint(0, 1000000)
            value = b'Y' * rng.randint(1, 100)
            ops.append(('put', key, value))
    elif scenario == 'overwrites':
        for _ in range(OPS_PER_BATCH):
            key = 'g0/init_%d' % rng.randint(0, INITIAL_ROWS - 1)
            value = b'Z' * rng.randint(1, 100)
            ops.append(('put', key, value))
    elif scenario == 'deletes':
        for _ in range(OPS_PER_BATCH):
            key = 'g0/init_%d' % rng.randint(0, INITIAL_ROWS - 1)
            ops.append(('delete', key))
    elif scenario == 'repeated_keys':
        for _ in range(OPS_PER_BATCH):
            key = 'g0/init_%d' % rng.randint(0, 10)
            value = b'W' * rng.randint(1, 100)
            ops.append(('put', key, value))
    else:
        raise ValueError('unknown scenario %r' % (scenario,))
    return ops

def apply_model(model: dict[str, bytes], ops: list[tuple]) -> None:
    """Apply *ops* to the separate Python model."""
    for item in ops:
        if item[0] == 'put':
            model[item[1]] = item[2]
        elif item[0] == 'delete':
            model.pop(item[1], None)
        else:
            raise ValueError('invalid operation')

def _expected_group(model: dict[str, bytes], group: str) -> tuple[int, int]:
    count = 0
    total = 0
    for key, value in model.items():
        if key.startswith(group):
            count += 1
            total += len(value)
    return (count, total)

def _read_source_rows(db_path: Path) -> dict[str, bytes]:
    """Read Source rows through a separate SQLite connection."""
    conn = sqlite3.connect(str(db_path))
    try:
        rows = conn.execute('SELECT k, v FROM opdb_source_kv ORDER BY k COLLATE BINARY').fetchall()
    finally:
        conn.close()
    result: dict[str, bytes] = {}
    for key, value in rows:
        if type(key) is not str or type(value) is not bytes:
            raise ValueError('invalid Source row types')
        result[key] = value
    return result

def check_oracle(scenario: str, model: dict[str, bytes], store, db_path: Path | None=None) -> None:
    """Verify Source rows and Lens aggregates against the Python model."""
    if db_path is not None:
        source_rows = _read_source_rows(db_path)
        if source_rows != model:
            raise ValueError('Source row mismatch for %s: model=%d rows, source=%d rows' % (scenario, len(model), len(source_rows)))
    groups = ('g0', 'g1')
    for group in groups:
        expected_count, expected_bytes = _expected_group(model, group)
        stats = store.group_stats(group)
        if stats.row_count != expected_count or stats.value_bytes != expected_bytes:
            raise ValueError('Lens aggregate mismatch for %s group %s: model(%d, %d) vs store(%d, %d)' % (scenario, group, expected_count, expected_bytes, stats.row_count, stats.value_bytes))

def run_timed_batches(repo_path: Path, db_path: Path, lens: bool, scenario: str, seed: int, batches: int=BATCHES_PER_SCENARIO) -> list[int]:
    """Run *batches* batches; return list of elapsed ns per batch.

    Setup (initial 1000 rows) and cleanup are outside the timed interval.
    """
    repo_path = Path(repo_path).resolve()
    if str(repo_path) not in sys.path:
        sys.path.insert(0, str(repo_path))
    import opdb.core as core_module
    _verify_module_path(repo_path, core_module.__file__)
    rng = random.Random(seed)
    store = initialise_store(db_path, lens)
    model: dict[str, bytes] = {'g0/init_%d' % idx: INITIAL_VALUE for idx in range(INITIAL_ROWS)}
    batch_times: list[int] = []
    try:
        for _ in range(batches):
            ops = generate_ops(scenario, rng)
            apply_model(model, ops)
            start = time.perf_counter_ns()
            store.apply(ops)
            end = time.perf_counter_ns()
            batch_times.append(end - start)
            check_oracle(scenario, model, store, db_path)
    finally:
        store.close()
    return batch_times

def _child_main(args: argparse.Namespace) -> None:
    repo_path = Path(args.repo).resolve()
    db_path = Path(args.db).resolve()
    if str(repo_path) not in sys.path:
        sys.path.insert(0, str(repo_path))
    import opdb.core as core_module
    _verify_module_path(repo_path, core_module.__file__)
    sha = get_sha(repo_path)
    samples = run_timed_batches(repo_path, db_path, args.lens, args.scenario, args.seed, args.batches)
    payload = {'sha': sha, 'module_file': str(Path(core_module.__file__).resolve()), 'samples_ns': samples}
    print(json.dumps(payload))

def _run_child(repo_path: Path, db_path: Path, lens: bool, scenario: str, seed: int, batches: int) -> dict:
    cmd = [sys.executable, str(Path(__file__).resolve()), '--child', '--repo', str(repo_path), '--db', str(db_path), '--lens', 'on' if lens else 'off', '--scenario', scenario, '--seed', str(seed), '--batches', str(batches)]
    env = dict(os.environ)
    env.pop('PYTHONPATH', None)
    proc = subprocess.run(cmd, capture_output=True, text=True, env=env, check=False)
    if proc.returncode != 0:
        raise RuntimeError('child failed (%d): %s' % (proc.returncode, proc.stderr.strip()))
    return json.loads(proc.stdout)

def summarise(samples: list[int]) -> dict:
    """Return median, variability and raw samples for *samples*."""
    if not samples:
        raise ValueError('no samples')
    median = statistics.median(samples)
    stdev = statistics.stdev(samples) if len(samples) > 1 else 0.0
    return {'count': len(samples), 'median_ns': median, 'stdev_ns': stdev, 'min_ns': min(samples), 'max_ns': max(samples), 'samples_ns': list(samples)}

def _overhead_pct(base_median: float, other_median: float) -> float:
    if base_median <= 0:
        return 0.0
    return round(100.0 * (other_median - base_median) / base_median, 2)

def _change_pct(m1_median: float, current_median: float) -> float:
    if m1_median <= 0:
        return 0.0
    return round(100.0 * (m1_median - current_median) / m1_median, 2)

def main() -> None:
    parser = argparse.ArgumentParser(description='TASK-097 M2 comparable batch-write baseline')
    parser.add_argument('--baseline', type=str, help='Path to M1 checkout (expected SHA: %s)' % EXPECTED_M1_SHA)
    parser.add_argument('--seed', type=int, default=97, help='RNG seed for workload generation')
    parser.add_argument('--batches', type=int, default=BATCHES_PER_SCENARIO, help='Batches per scenario (default 30)')
    parser.add_argument('--child', action='store_true', help=argparse.SUPPRESS)
    parser.add_argument('--repo', type=str, help=argparse.SUPPRESS)
    parser.add_argument('--db', type=str, help=argparse.SUPPRESS)
    parser.add_argument('--lens', choices=['on', 'off'], help=argparse.SUPPRESS)
    parser.add_argument('--scenario', type=str, help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.child:
        args.lens = args.lens == 'on'
        _child_main(args)
        return
    if not args.baseline:
        parser.error('--baseline is required')
    baseline_path = Path(args.baseline).resolve()
    repo_root = Path(__file__).resolve().parents[1].resolve()
    baseline_sha = get_sha(baseline_path)
    if baseline_sha != EXPECTED_M1_SHA:
        raise SystemExit('baseline SHA mismatch: expected %s, got %s' % (EXPECTED_M1_SHA, baseline_sha))
    current_sha = get_sha(repo_root)
    report: dict = {'baseline_sha': baseline_sha, 'current_sha': current_sha, 'expected_m1_sha': EXPECTED_M1_SHA, 'machine': platform.platform(), 'python': platform.python_version(), 'sqlite': sqlite3.sqlite_version, 'workload': WORKLOAD_DESCRIPTION, 'limitations': LIMITATIONS, 'batches_per_scenario': args.batches, 'ops_per_batch': OPS_PER_BATCH, 'seed': args.seed, 'scenarios': {}}
    for scenario in SCENARIOS:
        scenario_data: dict = {}
        for lens in (False, True):
            lens_key = 'lens_on' if lens else 'lens_off'
            for label, repo in (('m1', baseline_path), ('current', repo_root)):
                with tempfile.TemporaryDirectory() as tmpdir:
                    db_path = Path(tmpdir) / 'bench.db'
                    result = _run_child(repo, db_path, lens, scenario, args.seed, args.batches)
                    if result['sha'] != get_sha(repo):
                        raise RuntimeError('child SHA mismatch for %s' % label)
                    _verify_module_path(repo, result['module_file'])
                    scenario_data['%s_%s' % (label, lens_key)] = summarise(result['samples_ns'])
        m1_off = scenario_data['m1_lens_off']['median_ns']
        m1_on = scenario_data['m1_lens_on']['median_ns']
        cur_off = scenario_data['current_lens_off']['median_ns']
        cur_on = scenario_data['current_lens_on']['median_ns']
        scenario_data['overhead'] = {'m1_lens_on_vs_off_pct': _overhead_pct(m1_off, m1_on), 'current_lens_on_vs_off_pct': _overhead_pct(cur_off, cur_on), 'm1_lens_off_vs_current_lens_off_pct': _change_pct(m1_off, cur_off), 'm1_lens_on_vs_current_lens_on_pct': _change_pct(m1_on, cur_on)}
        report['scenarios'][scenario] = scenario_data
    print(json.dumps(report, indent=2))
if __name__ == '__main__':
    main()
