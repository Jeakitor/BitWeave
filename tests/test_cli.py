import contextlib
import hashlib
import io
import os
import random
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

from bitweave import archive as A
from bitweave import __version__, cli, engine

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TEXT = b"The quick brown fox jumps over the lazy dog. " * 60  # 2700 bytes


class CliCase(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = tmp.name

    def path(self, name):
        return os.path.join(self.dir, name)

    def write(self, name, data):
        with open(self.path(name), "wb") as f:
            f.write(data)
        return self.path(name)

    def read(self, name):
        with open(self.path(name), "rb") as f:
            return f.read()

    def run_cli(self, *argv):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = cli.main(list(argv))
        return code, out.getvalue(), err.getvalue()


class TestCompressDecompress(CliCase):
    def test_cli01_round_trip(self):
        rng = random.Random(5)
        for name, data in {"empty": b"", "one": b"x", "text": TEXT,
                           "random": rng.randbytes(3000)}.items():
            with self.subTest(name):
                src = self.write(name, data)
                code, out, err = self.run_cli("compress", src, src + ".bwv", "--block-size", "1024")
                self.assertEqual((code, err), (0, ""))
                size = len(self.read(name + ".bwv"))
                self.assertTrue(out.startswith(f"{len(data)} -> {size} bytes"), out)
                code, _, err = self.run_cli("decompress", src + ".bwv", src + ".out")
                self.assertEqual((code, err), (0, ""))
                self.assertEqual(self.read(name + ".out"), data)
                self.assertEqual(self.read(name), data)  # input untouched
        self.assertFalse([f for f in os.listdir(self.dir) if f.endswith(".tmp")])

    def test_module_entry_point(self):
        src = self.write("naïve 文.txt", TEXT)  # non-ASCII name, stdout redirected
        for argv, code in ((["compress", src, src + ".bwv"], 0),
                           (["decompress", src + ".bwv", src + ".out"], 0),
                           (["decompress", src, src + ".bad"], 3)):
            r = subprocess.run([sys.executable, "-m", "bitweave", *argv], cwd=ROOT,
                               capture_output=True, timeout=60)
            self.assertEqual(r.returncode, code, r.stderr)
            self.assertNotIn(b"Traceback", r.stderr)
        self.assertEqual(self.read("naïve 文.txt.out"), TEXT)

    def test_cli05_report(self):
        src = self.write("in", TEXT)
        argv = ("compress", src, self.path("a"), "--block-size", "1024", "--report")
        code, out, _ = self.run_cli(*argv)
        self.assertEqual(code, 0)
        self.assertEqual(out.split("\n")[0].split(), ["block", "original", "raw", "lz77", "chosen"])
        code, out, _ = self.run_cli(*argv, "--all-codecs", "--overwrite")
        self.assertEqual(code, 0)
        rows = [line.split() for line in out.splitlines()]
        self.assertEqual(rows[0], ["block", "original", "raw", "huffman", "lzw", "lz77", "chosen"])
        _, infos = engine.compress(TEXT, 1024, all_codecs=True)
        want = [[str(i), str(b.orig_len), *(str(b.sizes[c]) for c in A.VALID_CODECS),
                 ("raw", "huffman", "lzw", "lz77")[b.codec]] for i, b in enumerate(infos)]
        self.assertEqual(rows[1:-1], want)

    def test_size_summary(self):
        self.assertEqual(cli.size_summary(0, 53), "0 -> 53 bytes, ratio n/a, saved n/a")
        self.assertEqual(cli.size_summary(200, 100), "200 -> 100 bytes, ratio 2.000, saved 50.00%")
        self.assertEqual(cli.size_summary(100, 158), "100 -> 158 bytes, ratio 0.633, saved -58.00%")


class TestInspect(CliCase):
    def test_cli04_inspect(self):
        arc, infos = engine.compress(TEXT, 1024)
        code, out, _ = self.run_cli("inspect", self.write("a.bwv", arc))
        self.assertEqual(code, 0)
        self.assertIn(hashlib.sha256(TEXT).hexdigest(), out)
        self.assertIn(f"{len(TEXT)} -> {len(arc)} bytes", out)
        rows = [line.split() for line in out.splitlines()]
        start = rows.index(["block", "original", "stored", "codec"]) + 1
        want = [[str(i), str(b.orig_len), str(b.sizes[b.codec]), ("raw", "huffman", "lzw", "lz77")[b.codec]]
                for i, b in enumerate(infos)]
        self.assertEqual(rows[start:start + len(infos)], want)

    def test_does_not_claim_contents_are_valid(self):
        arc = bytearray(engine.compress(TEXT, 1024)[0])
        arc[-1] ^= 0xFF
        path = self.write("a.bwv", arc)
        code, out, _ = self.run_cli("inspect", path)
        self.assertEqual(code, 0)
        self.assertIn("not decoded or checked", out)
        self.assertEqual(self.run_cli("decompress", path, self.path("out"))[0], 3)

    def test_empty_and_malformed(self):
        code, out, _ = self.run_cli("inspect", self.write("e.bwv", engine.compress(b"")[0]))
        self.assertEqual(code, 0)
        self.assertIn("ratio n/a", out)
        self.assertEqual(self.run_cli("inspect", self.write("bad", b"hello"))[0], 3)


class TestFailures(CliCase):
    def test_cli02_corrupted_archive(self):
        arc = bytearray(engine.compress(TEXT, 1024)[0])
        arc[30] ^= 1  # stored digest
        path = self.write("a.bwv", arc)
        self.write("old", b"keep me")
        for target in ("new", "old"):
            code, out, err = self.run_cli("decompress", path, self.path(target), "--overwrite")
            self.assertEqual((code, out), (3, ""))
            self.assertIn("bad archive", err)
        self.assertEqual(sorted(os.listdir(self.dir)), ["a.bwv", "old"])
        self.assertEqual(self.read("old"), b"keep me")

    def test_cli03_input_over_limit(self):
        with open(self.path("big"), "wb") as f:
            f.truncate(A.MAX_ORIGINAL + 1)
        code, _, err = self.run_cli("compress", self.path("big"), self.path("out"))
        self.assertEqual(code, 4)
        self.assertIn("size limit", err)
        self.assertEqual(os.listdir(self.dir), ["big"])

    def test_existing_output_needs_overwrite(self):
        src = self.write("in", TEXT)
        arc = self.write("a.bwv", engine.compress(TEXT)[0])
        for argv, want in ((("compress", src), engine.compress(TEXT)[0]),
                           (("decompress", arc), TEXT)):
            self.write("out", b"keep me")
            code, _, err = self.run_cli(*argv, self.path("out"))
            self.assertEqual(code, 1)
            self.assertIn("--overwrite", err)
            self.assertEqual(self.read("out"), b"keep me")
            self.assertEqual(self.run_cli(*argv, self.path("out"), "--overwrite")[0], 0)
            self.assertEqual(self.read("out"), want)

    def test_new_archive_is_checked_before_writing(self):
        src = self.write("in", TEXT)
        self.write("out", b"keep me")
        damaged = bytearray(engine.compress(TEXT)[0])
        damaged[-1] ^= 0xFF
        for wrong in (bytes(damaged), engine.compress(b"other data")[0]):
            with mock.patch("bitweave.cli.engine.compress", return_value=(wrong, [])):
                code, out, err = self.run_cli("compress", src, self.path("out"), "--overwrite")
            self.assertEqual((code, out), (5, ""))
            self.assertIn("internal error", err)
        self.assertEqual(sorted(os.listdir(self.dir)), ["in", "out"])
        self.assertEqual(self.read("out"), b"keep me")

    def test_input_and_output_must_differ(self):
        src = self.write("in", TEXT)
        arc = self.write("a.bwv", engine.compress(TEXT)[0])
        os.link(src, self.path("link"))  # the same file under a second name
        for argv in (("compress", src, src), ("decompress", arc, arc),
                     ("compress", src, os.path.join(self.dir, ".", "in")),
                     ("compress", src, self.path("link"))):
            for flags in ((), ("--overwrite",)):
                with self.subTest(argv + flags):
                    code, _, err = self.run_cli(*argv, *flags)
                    self.assertEqual(code, 1)
                    self.assertIn("same file", err)
        self.assertEqual(self.read("in"), TEXT)

    def test_bad_paths(self):
        src = self.write("in", TEXT)
        os.mkdir(self.path("folder"))
        for argv in (("compress", self.path("missing"), self.path("out")),
                     ("compress", src, self.path("folder"), "--overwrite"),
                     ("compress", src, os.path.join(self.dir, "nowhere", "out")),
                     ("compress", self.path("folder"), self.path("out")),
                     ("inspect", self.path("missing"))):
            with self.subTest(argv):
                code, _, err = self.run_cli(*argv)
                self.assertEqual(code, 1)
                self.assertTrue(err.startswith("bitweave: "), err)
        self.assertEqual(sorted(os.listdir(self.dir)), ["folder", "in"])

    def test_failed_or_interrupted_write_leaves_no_partial_output(self):
        src = self.write("in", TEXT)
        self.write("out", b"keep me")
        argv = ("compress", src, self.path("out"), "--overwrite")
        with mock.patch("bitweave.cli.os.replace", side_effect=OSError("disk trouble")):
            code, out, err = self.run_cli(*argv)
        self.assertEqual((code, out), (1, ""))
        self.assertIn("disk trouble", err)
        with mock.patch("bitweave.cli.os.replace", side_effect=KeyboardInterrupt):
            self.assertEqual(self.run_cli(*argv), (130, "", "bitweave: stopped\n"))
        self.assertEqual(sorted(os.listdir(self.dir)), ["in", "out"])
        self.assertEqual(self.read("out"), b"keep me")

    def test_version(self):
        out = io.StringIO()
        with contextlib.redirect_stdout(out), self.assertRaises(SystemExit) as cm:
            cli.main(["--version"])
        self.assertEqual((cm.exception.code, out.getvalue()), (0, f"bitweave {__version__}\n"))

    def test_usage_errors_exit_2(self):
        for argv in ([], ["compress", "a"], ["compress", "a", "b", "--block-size", "1023"],
                     ["compress", "a", "b", "--block-size", "64K"]):
            with self.subTest(argv), self.assertRaises(SystemExit) as cm:
                self.run_cli(*argv)
            self.assertEqual(cm.exception.code, 2)


if __name__ == "__main__":
    unittest.main()
