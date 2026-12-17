from __future__ import annotations

import statistics
import tempfile
import unittest
from pathlib import Path

from experiments.task_102_batch_amortization import (
    CHUNK_SIZES,
    LENS_MODES,
    OPS_PER_ROUND,
    ROUNDS,
    SEED,
    VALUE_SIZE,
    _chunks,
    _expected_state,
    _hypotheses,
    _seeded_operations,
)
from opdb import TruthStore


def _group_expectations(state: dict[str, bytes]) -> dict[str, tuple[int, int]]:
    groups: dict[str, tuple[int, int]] = {}
    for key, value in state.items():
        group = key.split("/", 1)[0]
        count, size = groups.get(group, (0, 0))
        groups[group] = (count + 1, size + len(value))
    return groups


class TestTask102BatchAmortization(unittest.TestCase):
    def test_rounds(self):
        """Each scenario has exactly ROUNDS=30 samples."""
        self.assertEqual(ROUNDS, 30)
        self.assertEqual(len(CHUNK_SIZES), 3)
        self.assertEqual(len(LENS_MODES), 2)
        self.assertEqual(len(CHUNK_SIZES) * len(LENS_MODES), 6)

    def test_scenario_counts(self):
        ops = _seeded_operations(SEED, OPS_PER_ROUND)
        self.assertEqual(len(ops), OPS_PER_ROUND)
        for chunk_size in CHUNK_SIZES:
            batches = _chunks(ops, chunk_size)
            self.assertEqual(sum(len(batch) for batch in batches), OPS_PER_ROUND)
            self.assertTrue(all(len(batch) <= chunk_size for batch in batches))
            self.assertEqual(len(batches), -(-OPS_PER_ROUND // chunk_size))

    def test_source_consistency(self):
        """After each round the applied state matches the independent dict."""
        for lens in LENS_MODES:
            for chunk_size in CHUNK_SIZES:
                ops = _seeded_operations(SEED, OPS_PER_ROUND)
                expected = _expected_state(ops)
                batches = _chunks(ops, chunk_size)
                with tempfile.TemporaryDirectory() as tmp:
                    db_path = Path(tmp) / "task102.sqlite"
                    with TruthStore(db_path, lens=lens) as store:
                        for batch in batches:
                            store.apply(batch)
                        snapshot = store.snapshot()
                        actual = dict(snapshot.rows)
                        self.assertEqual(actual, expected)
                        self.assertEqual(snapshot.row_count, len(expected))

    def test_lens_consistency(self):
        """Lens group stats match independent dict when Lens is enabled."""
        for chunk_size in CHUNK_SIZES:
            ops = _seeded_operations(SEED, OPS_PER_ROUND)
            expected = _expected_state(ops)
            batches = _chunks(ops, chunk_size)
            with tempfile.TemporaryDirectory() as tmp:
                db_path = Path(tmp) / "task102.sqlite"
                with TruthStore(db_path, lens=True) as store:
                    for batch in batches:
                        store.apply(batch)
                    self.assertTrue(store.lens_enabled)
                    for group, (want_count, want_bytes) in sorted(
                        _group_expectations(expected).items()
                    ):
                        stats = store.group_stats(group)
                        self.assertEqual(stats.row_count, want_count)
                        self.assertEqual(stats.value_bytes, want_bytes)

    def test_hypotheses(self):
        """Hypotheses are present and labelled; no measurement claims made here."""
        hyps = _hypotheses()
        self.assertTrue(hyps)
        for hyp in hyps:
            self.assertEqual(hyp["label"], "HYPOTHESIS")
            self.assertTrue(hyp["statement"])
            self.assertTrue(hyp["rationale"])

    def test_environment_fields(self):
        ops = _seeded_operations(SEED, OPS_PER_ROUND)
        self.assertEqual(len(ops), OPS_PER_ROUND)
        puts = [op for op in ops if op[0] == "put"]
        deletes = [op for op in ops if op[0] == "delete"]
        self.assertTrue(puts)
        self.assertTrue(deletes)
        for op in puts:
            self.assertEqual(len(op), 3)
            self.assertEqual(op[0], "put")
            self.assertIsInstance(op[1], str)
            self.assertIsInstance(op[2], bytes)
            self.assertEqual(len(op[2]), VALUE_SIZE)
        for op in deletes:
            self.assertEqual(len(op), 2)
            self.assertEqual(op[0], "delete")
            self.assertIsInstance(op[1], str)
        expected = _expected_state(ops)
        self.assertIsInstance(expected, dict)
        self.assertTrue(all(isinstance(k, str) for k in expected))
        self.assertTrue(all(isinstance(v, bytes) for v in expected.values()))
        self.assertEqual(statistics.median([1, 2, 3]), 2)
        self.assertEqual(statistics.median([1, 2, 3, 4]), 2.5)


if __name__ == "__main__":
    unittest.main()
