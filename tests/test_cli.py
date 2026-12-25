"""Tests of the command line. They run the Python version, or the program named in the environment
variable BITWEAVE_PROGRAM, such as the Rust version: both must behave the same.
"""

import contextlib
import hashlib
import io
import os
import random
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from unittest import mock

from bitweave import archive as A
from bitweave import __version__, cli, engine

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PROGRAM = os.environ.get("BITWEAVE_PROGRAM")
if PROGRAM:
    PROGRAM = os.path.abspath(PROGRAM)
python_only = unittest.skipIf(PROGRAM, "tests something only the Python version has")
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
        if PROGRAM:
            r = subprocess.run([PROGRAM, *argv], capture_output=True, encoding="utf-8", timeout=60)
            return r.returncode, r.stdout, r.stderr
        return self.run_python(*argv)

    def run_python(self, *argv):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            try:
                code = cli.main(list(argv))
            except SystemExit as e:  # argparse
                code = e.code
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
            command = [PROGRAM] if PROGRAM else [sys.executable, "-m", "bitweave"]
            r = subprocess.run([*command, *argv], cwd=ROOT, capture_output=True, timeout=60)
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

    @unittest.skipUnless(PROGRAM, "compares another program with the Python version")
    def test_same_as_python(self):
        for name, data in {"empty": b"", "text": TEXT * 20, "zeros": bytes(300_000),
                           "random": random.Random(6).randbytes(5000)}.items():
            src = self.write(name, data)
            for flags in ([], ["--report", "--block-size", "4096"], ["--report", "--all-codecs"]):
                with self.subTest(name, flags=flags):
                    results = []
                    for run in (self.run_python, self.run_cli):
                        results.append([run("compress", src, self.path("a"), "--overwrite", *flags),
                                        self.read("a"), run("inspect", self.path("a")),
                                        run("decompress", self.path("a"), self.path("b"), "--overwrite")])
                    self.assertEqual(*results)

    @python_only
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

    def test_archive_size_must_fit_its_header(self):
        arc = engine.compress(TEXT, 1024)[0]
        for wrong in (arc[:60], arc + bytes(20000), arc[:10], b""):
            code, _, err = self.run_cli("inspect", self.write("a.bwv", wrong))
            self.assertEqual(code, 3)
            self.assertIn("bad archive: ", err)

    @unittest.skipUnless(PROGRAM, "the Python version refuses files over 64 MiB")
    def test_file_over_the_python_limit(self):
        src, arc, out = self.path("big"), self.path("big.bwv"), self.path("back")
        with open(src, "wb") as f:
            f.truncate(A.MAX_ORIGINAL)
            f.seek(0, os.SEEK_END)
            f.write(b"end")
        self.assertEqual(self.run_cli("compress", src, arc)[0], 0)
        self.assertEqual(self.run_cli("decompress", arc, out)[0], 0)
        with open(src, "rb") as a, open(out, "rb") as b:
            self.assertTrue(a.read() == b.read())
        with self.assertRaises(A.SizeLimitError):
            A.read_archive_file(arc)

    @python_only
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

    @python_only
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
        for argv in (("compress", src, src), ("decompress", arc, arc),
                     ("compress", src, os.path.join(self.dir, ".", "in"))):
            for flags in ((), ("--overwrite",)):
                with self.subTest(argv + flags):
                    code, _, err = self.run_cli(*argv, *flags)
                    self.assertEqual(code, 1)
                    self.assertIn("same file", err)
        self.assertEqual(self.read("in"), TEXT)

    def test_hard_link_to_the_input_never_harms_it(self):
        src = self.write("in", TEXT)
        os.link(src, self.path("link"))  # the same file under a second name
        self.assertEqual(self.run_cli("compress", src, self.path("link"))[0], 1)
        code, _, err = self.run_cli("compress", src, self.path("link"), "--overwrite")
        if not PROGRAM:  # the Rust version may replace the link, which leaves the input alone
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

    @python_only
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

    @unittest.skipIf(os.name == "nt", "Windows cannot limit how much a program writes")
    def test_failed_write_partway(self):
        """As on a full disk, but with a limit on the size of written files."""
        import resource
        src = self.write("in", random.Random(8).randbytes(3 << 20))
        self.assertEqual(self.run_cli("compress", src, self.path("arc"))[0], 0)
        self.write("out", b"keep me")
        program = [PROGRAM] if PROGRAM else [sys.executable, "-m", "bitweave"]
        for command in (["compress", src], ["decompress", self.path("arc")]):
            r = subprocess.run(
                [*program, *command, self.path("out"), "--overwrite"], cwd=ROOT,
                capture_output=True, encoding="utf-8", timeout=60,
                restore_signals=False,  # keep ignoring the signal, so that writing gives an error
                preexec_fn=lambda: resource.setrlimit(resource.RLIMIT_FSIZE, (1 << 20, 1 << 20)))
            self.assertEqual((r.returncode, r.stdout), (1, ""), r.stderr)
            self.assertIn("arge", r.stderr)  # "File too large"
            self.assertEqual(sorted(os.listdir(self.dir)), ["arc", "in", "out"])
            self.assertEqual(self.read("out"), b"keep me")

    @unittest.skipUnless(PROGRAM, "the Python version is tested with a simulated Ctrl+C")
    def test_ctrl_c_leaves_nothing_behind(self):
        src = self.write("in", random.Random(7).randbytes(32 << 20))
        windows = os.name == "nt"
        stopped = 0
        for attempt in range(12):
            self.write("out", b"keep me")
            p = subprocess.Popen(
                [PROGRAM, "compress", src, self.path("out"), "--overwrite"],
                stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
                creationflags=subprocess.CREATE_NEW_PROCESS_GROUP if windows else 0)
            time.sleep(0.1)  # let it start
            if attempt % 3:  # mostly stop it while it writes the output
                while p.poll() is None and len(os.listdir(self.dir)) == 2:
                    pass
            if p.poll() is None:
                # Windows can send only Ctrl+Break to one program; both are handled the same way
                p.send_signal(signal.CTRL_BREAK_EVENT if windows else signal.SIGINT)
            err = p.communicate(timeout=60)[1]
            self.assertIn(p.returncode, (0, 130))
            self.assertEqual(sorted(os.listdir(self.dir)), ["in", "out"])
            if p.returncode == 130:
                stopped += 1
                self.assertEqual(err.strip(), b"bitweave: stopped")
            size = os.path.getsize(self.path("out"))
            self.assertTrue(size == 7 or size > 32 << 20, size)  # the old output or all of the new
        self.assertGreater(stopped, 0)

    def test_version(self):
        code, out, _ = self.run_cli("--version")
        self.assertEqual(code, 0)
        self.assertRegex(out, r"^bitweave \d+\.\d+\.\d+\S*\n$")
        if not PROGRAM:
            self.assertEqual(out, f"bitweave {__version__}\n")

    def test_usage_errors_exit_2(self):
        for argv in ([], ["compress", "a"], ["compress", "a", "b", "--block-size", "1023"],
                     ["compress", "a", "b", "--block-size", "64K"]):
            with self.subTest(argv):
                self.assertEqual(self.run_cli(*argv)[0], 2)


if __name__ == "__main__":
    unittest.main()
