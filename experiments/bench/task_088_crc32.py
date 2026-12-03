"""Paired real page-codec benchmark; requires two clean exact-SHA checkouts."""
import argparse
import hashlib
import json
import platform
import statistics
import subprocess
import sys
import tempfile
from pathlib import Path

DRIVER = r'''
LOCK_DECL
#[path = "CODEC"] mod disk;
use disk::{DiskPage, encode, decode};
use std::{hint::black_box, time::Instant};
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let fixed = DiskPage { id: 7, generation: 3,
        entries: vec![(b"k".to_vec(), b"v".to_vec())], children: vec![] };
    if args[1] == "fixture" {
        std::fs::write(&args[2], encode(&fixed).unwrap()).unwrap(); return;
    }
    let pages = [fixed,
        DiskPage { id: 99, generation: 17,
            entries: vec![(vec![], vec![0,255,1]),(vec![0,255],vec![117; 3000])],
            children: vec![1,2,3] }];
    let encoded: Vec<_> = pages.iter().map(|p| encode(p).unwrap()).collect();
    for (p,b) in pages.iter().zip(&encoded) { assert_eq!(decode(b).unwrap(), *p); }
    let n: usize = args[2].parse().unwrap();
    let start = Instant::now();
    for i in 0..n { black_box(encode(black_box(&pages[i%2])).unwrap()); }
    let enc = start.elapsed().as_nanos();
    let start = Instant::now();
    for i in 0..n { black_box(decode(black_box(&encoded[i%2])).unwrap()); }
    println!("{} {}",enc,start.elapsed().as_nanos());
}
'''


def command(args, cwd=None):
    return subprocess.check_output(args, cwd=cwd, text=True, timeout=120).strip()


def run(old, new, pairs, iterations, fixture):
    report = {"task": "TASK-088", "pairs": pairs, "iterations_per_sample": iterations,
              "page_bytes": 4096, "fixtures": ["single-entry leaf", "binary branch, 3000-byte value"],
              "profile": "rustc -C opt-level=3 -C debuginfo=0 --edition=2021",
              "machine": {"os": platform.platform(), "rustc": command(["rustc", "--version"]),
                          "cpu": next((line.split(":", 1)[1].strip() for line in
                                       Path("/proc/cpuinfo").read_text().splitlines()
                                       if line.startswith("model name")), "unknown")},
              "sources": {}, "samples": [], "invocation": sys.argv,
              "driver_template_sha256": hashlib.sha256(DRIVER.encode()).hexdigest(),
              "script_sha256": hashlib.sha256(Path(__file__).read_bytes()).hexdigest(),
              "compile_commands": [], "sample_commands": []}
    with tempfile.TemporaryDirectory(prefix="opdb-crc088-") as temp:
        bins = {}
        for label, root in (("old", old), ("new", new)):
            assert not command(["git", "status", "--porcelain", "--untracked-files=no"], root), "Clean checkout required"
            codec = root / "rust/opdb-core/src/btree_disk.rs"
            report["sources"][label] = {"sha": command(["git", "rev-parse", "HEAD"], root),
                                        "codec_sha256": hashlib.sha256(codec.read_bytes()).hexdigest()}
            driver = Path(temp, label + ".rs")
            lock = root / "rust/opdb-core/src/btree_lock.rs"
            declaration = '#[path = "' + lock.as_posix() + '"] mod btree_lock;' if lock.exists() else ''
            driver.write_text(DRIVER.replace("LOCK_DECL", declaration).replace("CODEC", codec.as_posix()))
            binary = Path(temp, label)
            args = ["rustc", "--edition=2021", "-C", "opt-level=3", "-C",
                    "debuginfo=0", "-A", "dead_code", str(driver), "-o", str(binary)]
            report["compile_commands"].append(args)
            subprocess.run(args, check=True, timeout=120)
            bins[label] = str(binary)
            subprocess.run([str(binary), "fixture", str(Path(temp, label + ".bin"))], check=True)
        old_bytes, new_bytes = (Path(temp, x + ".bin").read_bytes() for x in ("old", "new"))
        assert old_bytes == new_bytes
        import zlib
        assert int.from_bytes(old_bytes[-4:], "little") == zlib.crc32(old_bytes[:-4])
        report["golden_sha256"] = hashlib.sha256(old_bytes).hexdigest()
        fixture.write_bytes(old_bytes)
        for pair in range(pairs):
            order = ["old", "new"] if pair % 2 == 0 else ["new", "old"]
            sample = {"pair": pair, "order": order}
            for label in order:
                args = [bins[label], "bench", str(iterations)]
                report["sample_commands"].append(args)
                ns = list(map(int, command(args).split()))
                assert len(ns) == 2 and min(ns) > 0
                sample[label] = dict(zip(("encode_ns", "decode_ns"), ns))
            report["samples"].append(sample)
    report["median_ns"] = {label: {op: statistics.median(s[label][op] for s in report["samples"])
                                   for op in ("encode_ns", "decode_ns")} for label in ("old", "new")}
    return report


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--old", type=Path, required=True)
    p.add_argument("--new", type=Path, required=True)
    p.add_argument("--pairs", type=int, default=15)
    p.add_argument("--iterations", type=int, default=2000)
    p.add_argument("--fixture", type=Path, required=True)
    p.add_argument("--output", type=Path, required=True)
    a = p.parse_args()
    assert 15 <= a.pairs <= 100 and 1 <= a.iterations <= 100_000
    result = run(a.old.resolve(), a.new.resolve(), a.pairs, a.iterations, a.fixture)
    a.output.write_text(json.dumps(result, sort_keys=True) + "\n")
    print(json.dumps({"median_ns": result["median_ns"], "golden_sha256": result["golden_sha256"]}))
