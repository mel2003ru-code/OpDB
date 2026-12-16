import gc
import os
import tempfile
import unittest
import weakref

from opdb import core


def _ref_validate_key(key):
    if not isinstance(key, str):
        raise ValueError("key must be str")
    if key == "" or "\x00" in key:
        raise ValueError("invalid key")
    try:
        encoded = key.encode("utf-8")
    except UnicodeEncodeError as exc:
        raise ValueError("invalid unicode") from exc
    if len(encoded) > core.MAX_KEY_UTF8:
        raise ValueError("key too large")
    return encoded


def _ref_validate_value(value):
    if type(value) is not bytes:
        raise ValueError("value must be bytes")
    if len(value) > core.MAX_VALUE_BYTES:
        raise ValueError("value too large")
    return value


def _ref_payload_size(key, value):
    key_bytes = _ref_validate_key(key)
    _ref_validate_value(value)
    return len(key_bytes) + len(value)


def _ref_apply(ops, source=None):
    if source is None:
        source = {}
    total = 0
    for op in ops:
        if not isinstance(op, tuple) or not op:
            raise ValueError("invalid operation")
        if len(op) == 3 and op[0] == "put":
            key, value = op[1], op[2]
            total += _ref_payload_size(key, value)
            if total > core.MAX_BATCH_BYTES:
                raise ValueError("payload limit exceeded")
            source[key] = value
        elif len(op) == 2 and op[0] == "delete":
            key = op[1]
            total += len(_ref_validate_key(key))
            if total > core.MAX_BATCH_BYTES:
                raise ValueError("payload limit exceeded")
            source.pop(key, None)
        else:
            raise ValueError("invalid operation")
    return source


def _make_ops(keys, value=b"v"):
    return [("put", key, value) for key in keys]


class Task098KeyValidationTest(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.path = os.path.join(self._tmp.name, "task098.sqlite3")
        self.store = core.TruthStore(self.path)
        self.addCleanup(self.store.close)
        self.expected = {}

    def _assert_batch_matches_reference(self, ops):
        expected = _ref_apply(ops, dict(self.expected))
        self.store.apply(ops)
        self.expected = expected
        self.assertEqual(self.store.snapshot().rows, tuple(sorted(expected.items())))
        self.assertEqual(self.store.scan(), tuple(sorted(expected.items())))

    def test_repeated_keys_match_reference(self):
        cases = [
            _make_ops(["a"] * 50),
            _make_ops(["a", "b", "a", "b"] * 10),
            [("put", k, str(i).encode("utf-8"))
             for i, k in enumerate(["x", "x", "y", "x"])],
        ]
        for ops in cases:
            with self.subTest(ops=ops[:4]):
                self._assert_batch_matches_reference(ops)

    def test_distinct_keys_match_reference(self):
        ops = _make_ops([f"k{i}" for i in range(100)])
        self._assert_batch_matches_reference(ops)

    def test_unicode_keys_match_reference(self):
        keys = ["é", "日本", "😀", "a\u0301", "é", "日本"]
        self._assert_batch_matches_reference(_make_ops(keys, "ü".encode("utf-8")))

    def test_invalid_unicode_rejected(self):
        bad_keys = ["\ud800", "a\udfff", "\udc00b"]
        for key in bad_keys:
            with self.subTest(key=repr(key)):
                with self.assertRaises(ValueError):
                    self.store.apply([("put", key, b"v")])
                self.assertEqual(self.store.snapshot().rows, ())

    def test_nul_and_empty_keys_rejected(self):
        for key in ["", "a\x00b", "\x00"]:
            with self.subTest(key=repr(key)):
                with self.assertRaises(ValueError):
                    self.store.apply([("put", key, b"v")])
                self.assertEqual(self.store.snapshot().rows, ())

    def test_oversized_key_rejected(self):
        limit = core.MAX_KEY_UTF8
        ok = "a" * limit
        too_big = "a" * (limit + 1)
        self._assert_batch_matches_reference([("put", ok, b"v")])
        with self.assertRaises(ValueError):
            self.store.apply([("put", too_big, b"v")])
        self.assertEqual(self.store.snapshot().rows, ((ok, b"v"),))

    def test_str_subclass_preserved(self):
        class MyStr(str):
            pass

        key = MyStr("sub")
        value = b"val"
        self.store.apply([("put", key, value)])
        rows = self.store.snapshot().rows
        self.assertEqual(rows, (("sub", b"val"),))
        self.assertIs(type(rows[0][0]), str)
        self.assertEqual(self.store.scan(), (("sub", b"val"),))

    def test_invalid_values_rejected(self):
        bad_values = [object(), [1], {"a": 1}, "text", bytearray(b"x")]
        for value in bad_values:
            with self.subTest(value=repr(value)):
                with self.assertRaises(ValueError):
                    self.store.apply([("put", "k", value)])
                self.assertEqual(self.store.snapshot().rows, ())

    def test_invalid_operation_shapes(self):
        bad_ops = [
            [("k",)],
            [("k", "v", "extra")],
            [["k", "v"]],
            ["kv"],
            [None],
            [("put", "k")],
            [("put", "k", b"v", b"extra")],
            [("delete", "k", b"v")],
            [("unknown", "k", b"v")],
        ]
        for ops in bad_ops:
            with self.subTest(ops=repr(ops)):
                with self.assertRaises(ValueError):
                    self.store.apply(ops)
                self.assertEqual(self.store.snapshot().rows, ())

    def test_batch_limits(self):
        limit = core.MAX_BATCH
        ops = [("put", "k", b"v")] * limit
        self._assert_batch_matches_reference(ops)
        with self.assertRaises(ValueError):
            self.store.apply([("put", "k", b"v")] * (limit + 1))

    def test_total_payload_limit(self):
        key = "k"
        value = b"v" * 1024
        per_op = _ref_payload_size(key, value)
        count = core.MAX_BATCH_BYTES // per_op
        self.assertLess(count, core.MAX_BATCH)
        ops = [("put", key, value)] * count
        self._assert_batch_matches_reference(ops)
        with self.assertRaises(ValueError):
            self.store.apply(ops + [("put", key, value)])

    def test_repeated_key_payload_counts_each_op(self):
        key = "k"
        value = b"v" * 1024
        per_op = _ref_payload_size(key, value)
        count = core.MAX_BATCH_BYTES // per_op + 1
        self.assertLess(count, core.MAX_BATCH)
        with self.assertRaises(ValueError):
            self.store.apply([("put", key, value)] * count)
        self.assertEqual(self.store.snapshot().rows, ())

    def test_cache_is_bounded_to_single_batch(self):
        ops = [("put", f"k{i}", b"v") for i in range(200)]
        self._assert_batch_matches_reference(ops)
        cache = getattr(core, "_KEY_VALIDATION_CACHE", None)
        if cache is not None:
            self.assertLessEqual(len(cache), core.MAX_BATCH)

    def test_repeated_batches_do_not_share_cache_state(self):
        first = [("put", "a", b"v")] * 10
        second = [("put", "b", b"v")] * 10
        expected = _ref_apply(first)
        self.store.apply(first)
        self.assertEqual(self.store.snapshot().rows,
                         tuple(sorted(expected.items())))
        expected = _ref_apply(second, expected)
        self.store.apply(second)
        self.assertEqual(self.store.snapshot().rows,
                         tuple(sorted(expected.items())))
        self.assertEqual(self.store.snapshot().rows,
                         (("a", b"v"), ("b", b"v")))

    def test_cache_does_not_retain_key_objects(self):
        class MyStr(str):
            pass

        key = MyStr("retain-check")
        ref = weakref.ref(key)
        self.store.apply([("put", key, b"v")])
        del key
        gc.collect()
        self.assertIsNone(ref())

    def test_repeated_batch_matches_reference_source_and_lens(self):
        ops = [("put", "dup", b"value"), ("put", "dup", b"value"),
               ("put", "other", b"value"), ("put", "dup", b"value")]
        expected = _ref_apply(ops)
        self.store.apply(ops)
        self.assertEqual(self.store.snapshot().rows, tuple(sorted(expected.items())))
        self.assertEqual(self.store.group_stats("dup"),
                         core.GroupStats(1, 5, "SOURCE"))
        self.assertEqual(self.store.group_stats("other"),
                         core.GroupStats(1, 5, "SOURCE"))

    def test_unicode_batch_matches_reference(self):
        ops = _make_ops(["é", "日本", "😀", "é"], "ü".encode("utf-8"))
        self._assert_batch_matches_reference(ops)

    def test_invalid_batch_rolls_back(self):
        self.store.apply([("put", "keep", b"1")])
        bad = [("put", "new", b"2"), ("put", "\ud800", b"3")]
        with self.assertRaises(ValueError):
            self.store.apply(bad)
        self.assertEqual(self.store.snapshot().rows, (("keep", b"1"),))

    def test_boundary_key_and_value_accepted(self):
        key = "a" * core.MAX_KEY_UTF8
        value = b"v" * core.MAX_VALUE_BYTES
        self._assert_batch_matches_reference([("put", key, value)])

    def test_source_integrity_error_on_bad_row(self):
        self.store.apply([("put", "ok", b"1")])
        with self.assertRaises(ValueError):
            self.store.apply([("put", "bad", object())])
        self.assertEqual(self.store.snapshot().rows, (("ok", b"1"),))
