"""Benchmark every dataset file x block size x mode.  Run: py -m bench.run_bench

Method: docs/benchmarks/methodology.md. Writes results.csv, summary.md and environment.txt to
bench/results/, replacing the previous run.
"""

import csv
import hashlib
import os
import platform
import statistics
import time
from collections import defaultdict

from bench.make_dataset import DATA_DIR
from bitweave import engine
from bitweave.archive import CODEC_HUFFMAN, CODEC_LZ77, CODEC_LZW, CODEC_RAW

RESULTS_DIR = os.path.join(os.path.dirname(DATA_DIR), "results")
BLOCK_SIZES = (4096, 16384, 65536, 262144)
CODECS = {"raw": CODEC_RAW, "huffman": CODEC_HUFFMAN, "lzw": CODEC_LZW, "lz77": CODEC_LZ77}
MODES = {"adaptive": None, **CODECS}
FIELDS = ("file", "category", "sha256", "n", "B", "mode", "A", "R", "S", "blocks",
          *(f"{c}_blocks" for c in CODECS), "encode_median_s", "decode_median_s")


def timed(func, *args):
    start = time.perf_counter()
    result = func(*args)
    return time.perf_counter() - start, result


def measure(data, block_size, force, runs):
    encode, decode = [], []
    for _ in range(runs):
        t, (archive, infos) = timed(engine.compress, data, block_size, force)
        encode.append(t)
        t, restored = timed(engine.decompress, archive)
        decode.append(t)
        if restored != data:
            raise AssertionError("round trip failed")
    n, a = len(data), len(archive)
    won = {f"{name}_blocks": sum(i.codec == c for i in infos) for name, c in CODECS.items()}
    return {"n": n, "B": block_size, "A": a,
            "R": f"{n / a:.4f}" if n else "n/a", "S": f"{100 * (1 - a / n):.2f}" if n else "n/a",
            "blocks": len(infos), **won, "encode_median_s": statistics.median(encode),
            "decode_median_s": statistics.median(decode)}


def run(data_dir, runs):
    rows = []
    for category in sorted(os.listdir(data_dir)):
        for name in sorted(os.listdir(os.path.join(data_dir, category))):
            with open(os.path.join(data_dir, category, name), "rb") as f:
                data = f.read()
            info = {"file": name, "category": category, "sha256": hashlib.sha256(data).hexdigest()}
            for block_size in BLOCK_SIZES:
                group = [{**info, "mode": mode, **measure(data, block_size, force, runs)}
                         for mode, force in MODES.items()]
                tried = [r["A"] for r in group if MODES[r["mode"]] in engine.DEFAULT_CODECS]
                if group[0]["A"] > min(tried):
                    raise AssertionError(f"adaptive is not smallest: {name}, B={block_size}")
                rows += group
    return rows


def summary(rows):
    """Markdown tables for Q1-Q3. Empty files are left out; ratios are sum(n) / sum(A)."""
    rows = [r for r in rows if r["n"]]
    kib = [f"{b // 1024} KiB" for b in BLOCK_SIZES]
    by = defaultdict(list)
    for r in rows:
        for scope in (r["category"], "all files"):
            by[scope, r["B"], r["mode"]].append(r)
    scopes = [*sorted({r["category"] for r in rows}), "all files"]

    def total(scope, b, mode, field):
        return sum(r[field] for r in by[scope, b, mode])

    def table(head, lines):
        return ["| " + " | ".join(head) + " |", "|---" * len(head) + "|",
                *("| " + " | ".join(map(str, line)) + " |" for line in lines), ""]

    out = ["### Q1: blocks won by raw / Huffman / LZW / LZ77 (adaptive)", ""]
    out += table(["Category", *kib], [[s, *(" / ".join(
        str(total(s, b, "adaptive", f"{c}_blocks")) for c in CODECS)
        for b in BLOCK_SIZES)] for s in scopes])
    out += ["### Q2: compression ratio n / A (higher is better)", ""]
    out += table(["Category", "Mode", *kib], [[s, m, *(
        f"{total(s, b, m, 'n') / total(s, b, m, 'A'):.3f}" for b in BLOCK_SIZES)]
        for s in scopes for m in MODES])
    out += ["### Q3: speed over all files, MB/s (compress / decompress)", ""]
    out += table(["Mode", *kib], [[m, *(" / ".join(
        f"{total('all files', b, m, 'n') / 1e6 / total('all files', b, m, f'{d}_median_s'):.1f}"
        for d in ("encode", "decode")) for b in BLOCK_SIZES)] for m in MODES])
    return "\n".join(out)


def main(data_dir=DATA_DIR, results_dir=RESULTS_DIR, runs=5):
    if not os.path.isdir(data_dir):
        raise SystemExit("no dataset: run  py -m bench.make_dataset  first")
    rows = run(data_dir, runs)
    os.makedirs(results_dir, exist_ok=True)
    with open(os.path.join(results_dir, "results.csv"), "w", newline="", encoding="utf-8") as f:
        writer = csv.DictWriter(f, FIELDS)
        writer.writeheader()
        writer.writerows(rows)
    text = summary(rows)
    with open(os.path.join(results_dir, "summary.md"), "w", encoding="utf-8") as f:
        f.write(text)
    with open(os.path.join(results_dir, "environment.txt"), "w", encoding="utf-8") as f:
        f.write(f"date: {time.strftime('%Y-%m-%d')}\nos: {platform.platform()}\n"
                f"cpu: {platform.processor()} ({os.cpu_count()} logical)\n"
                f"python: {platform.python_implementation()} {platform.python_version()}\n"
                f"runs per measurement: {runs}\n")
    print(text)


if __name__ == "__main__":
    main()
