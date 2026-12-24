"""Compare BitWeave with ZIP and gzip on the benchmark dataset.  Run: py -m bench.compare

Method: docs/benchmarks/methodology.md. ZIP and gzip come from the Python standard library and
are used here only as a reference. The bitweave package itself must never import them.
"""

import gzip
import io
import os
import platform
import statistics
import zipfile
import zlib
from functools import partial

from bench.make_dataset import DATA_DIR
from bench.run_bench import timed
from bitweave import engine


def zip_pack(data, level):
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, compresslevel=level) as z:
        z.writestr(zipfile.ZipInfo("data"), data, zipfile.ZIP_DEFLATED, level)
    return out.getvalue()


def zip_unpack(archive):
    with zipfile.ZipFile(io.BytesIO(archive)) as z:
        return z.read("data")


TOOLS = {  # name: (compress, decompress)
    "BitWeave 64 KiB": (lambda d: engine.compress(d, 65536)[0], engine.decompress),
    "BitWeave 256 KiB": (lambda d: engine.compress(d, 262144)[0], engine.decompress),
    "gzip -6": (partial(gzip.compress, compresslevel=6, mtime=0), gzip.decompress),
    "gzip -9": (partial(gzip.compress, compresslevel=9, mtime=0), gzip.decompress),
    "ZIP -6": (partial(zip_pack, level=6), zip_unpack),
    "ZIP -9": (partial(zip_pack, level=9), zip_unpack),
}


def measure(data, runs):
    """{tool: (archive size, median compress seconds, median decompress seconds)}"""
    result = {}
    for tool, (pack, unpack) in TOOLS.items():
        encode, decode = [], []
        for _ in range(runs):
            t, archive = timed(pack, data)
            encode.append(t)
            t, restored = timed(unpack, archive)
            decode.append(t)
            if restored != data:
                raise AssertionError(f"round trip failed: {tool}")
        result[tool] = len(archive), statistics.median(encode), statistics.median(decode)
    return result


def report(files):
    """files: {name: (n, measure(...))}. Totals leave out empty files; ratio is sum(n) / sum(A)."""
    lines = ["| File | n | " + " | ".join(TOOLS) + " |", "|---" * (len(TOOLS) + 2) + "|"]
    lines += [f"| {name} | {n} | " + " | ".join(str(m[t][0]) for t in TOOLS) + " |"
              for name, (n, m) in files.items()]
    lines += ["", "| Tool | Total size | Ratio | Compress MB/s | Decompress MB/s |", "|---" * 5 + "|"]
    full = [(n, m) for n, m in files.values() if n]
    total = sum(n for n, _ in full)
    for t in TOOLS:
        size, encode, decode = (sum(m[t][i] for _, m in full) for i in range(3))
        lines.append(f"| {t} | {size} | {total / size:.3f} | {total / 1e6 / encode:.1f} "
                     f"| {total / 1e6 / decode:.1f} |")
    return "\n".join(lines)


def main(data_dir=DATA_DIR, runs=5):
    if not os.path.isdir(data_dir):
        raise SystemExit("no dataset: run  py -m bench.make_dataset  first")
    files = {}
    for category in sorted(os.listdir(data_dir)):
        for name in sorted(os.listdir(os.path.join(data_dir, category))):
            with open(os.path.join(data_dir, category, name), "rb") as f:
                data = f.read()
            files[name] = len(data), measure(data, runs)
    print(report(files))
    print(f"\nPython {platform.python_version()}, zlib {zlib.ZLIB_RUNTIME_VERSION}, "
          f"{platform.platform()}, median of {runs} runs")


if __name__ == "__main__":
    main()
