import ast
import contextlib
import csv
import gzip
import hashlib
import io
import os
import tempfile
import unittest

from bench import compare, make_dataset, run_bench
from bitweave import engine


class TestBench(unittest.TestCase):
    def test_generated_files_are_reproducible(self):
        files = make_dataset.generated_files()
        self.assertEqual(files, make_dataset.generated_files())
        for (category, name), data in files.items():
            want = 0 if category == "empty" else make_dataset.SIZE
            self.assertLessEqual(want - len(data), 2, name)  # mixed: three equal parts, rounded down
            self.assertLessEqual(len(data), want, name)

    def test_results_and_summary(self):
        files = {("text", "a.txt"): b"to be or not to be " * 400, ("text", "b.txt"): b"abc" * 500,
                 ("empty", "e.bin"): b""}
        with tempfile.TemporaryDirectory() as tmp:
            data_dir, results = os.path.join(tmp, "data"), os.path.join(tmp, "results")
            for (category, name), data in files.items():
                os.makedirs(os.path.join(data_dir, category), exist_ok=True)
                with open(os.path.join(data_dir, category, name), "wb") as f:
                    f.write(data)
            with contextlib.redirect_stdout(io.StringIO()) as out:
                run_bench.main(data_dir, results, runs=1)
            with open(os.path.join(results, "results.csv"), newline="", encoding="utf-8") as f:
                rows = list(csv.DictReader(f))
            self.assertEqual(sorted(os.listdir(results)),
                             ["environment.txt", "results.csv", "summary.md"])

        self.assertEqual(len(rows), 3 * 4 * 5)  # files x block sizes x modes
        self.assertEqual(tuple(rows[0]), run_bench.FIELDS)
        for r in rows:
            data = files[r["category"], r["file"]]
            self.assertEqual(r["sha256"], hashlib.sha256(data).hexdigest())
            self.assertEqual(int(r["blocks"]), -(-len(data) // int(r["B"])))
            self.assertEqual(int(r["blocks"]),
                             sum(int(r[f"{c}_blocks"]) for c in run_bench.CODECS))
            if not data:
                self.assertEqual((r["A"], r["R"], r["S"]), ("53", "n/a", "n/a"))

        # the group ratio is sum(n) / sum(A), not the mean of the two files' ratios
        sizes = [int(r["A"]) for r in rows
                 if (r["category"], r["B"], r["mode"]) == ("text", "4096", "adaptive")]
        ratio = f"{(7600 + 1500) / sum(sizes):.3f}"
        self.assertIn(f"| text | adaptive | {ratio} |", out.getvalue())
        self.assertNotIn("| empty |", out.getvalue())

    def test_compare_tools(self):
        data = b"to be or not to be " * 400
        files = {"a.txt": (len(data), compare.measure(data, 1)), "e.bin": (0, compare.measure(b"", 1))}
        size = files["a.txt"][1]["gzip -9"][0]
        self.assertEqual(size, len(gzip.compress(data, 9, mtime=0)))
        text = compare.report(files)
        self.assertIn(f"| gzip -9 | {size} | {len(data) / size:.3f} |", text)  # empty file left out

    def test_package_uses_no_compression_library(self):
        folder = os.path.dirname(engine.__file__)
        used = set()
        for name in os.listdir(folder):
            if name.endswith(".py"):
                with open(os.path.join(folder, name), encoding="utf-8") as f:
                    for node in ast.walk(ast.parse(f.read())):
                        if isinstance(node, ast.Import):
                            used |= {a.name.split(".")[0] for a in node.names}
                        elif isinstance(node, ast.ImportFrom):
                            used.add((node.module or "").split(".")[0])
        self.assertIn("hashlib", used)
        self.assertFalse(used & {"zlib", "gzip", "bz2", "lzma", "zipfile", "tarfile", "compression"})


if __name__ == "__main__":
    unittest.main()
