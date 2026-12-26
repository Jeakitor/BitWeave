"""Tests of the command line. They run the Python version, or the program named in the environment
variable BITWEAVE_PROGRAM, such as the Rust version: both must behave the same.
"""

import contextlib
import hashlib
import io
import os
import random
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import time
import unittest
from unittest import mock

from bitweave import archive as A
from bitweave import __version__, cli, engine
from bitweave import folder as F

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
            writing = len(os.listdir(self.dir)) > 2
            if p.poll() is None:
                # Windows can send only Ctrl+Break to one program; both are handled the same way
                p.send_signal(signal.CTRL_BREAK_EVENT if windows else signal.SIGINT)
            err = p.communicate(timeout=60)[1]
            if writing:  # before that, the system itself may end it, with another exit code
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


def tree(path):
    """Everything below a folder: contents of files, None for folders."""
    found = {}
    for base, folders, names in os.walk(path):
        for name in folders + names:
            full = os.path.join(base, name)
            key = os.path.relpath(full, path).replace(os.sep, "/")
            found[key] = None
            if name in names:
                with open(full, "rb") as f:
                    found[key] = f.read()
    return found


def forged(*names):
    """An archive of empty files with a correct checksum, whatever the names are."""
    listing = struct.pack(F.COUNTS_FORMAT, 0, len(names))
    for name in names:
        listing += struct.pack(F.ENTRY_FORMAT, F.FILE, 0, 0, len(name)) + name
    return F.seal(1024, b"", listing, F.join_blocks([(0, listing)]))


class FolderCase(CliCase):
    def make(self, contents, base="in"):
        """Create files, and folders where the content is None."""
        os.mkdir(self.path(base))
        for name, data in contents.items():
            path = os.path.join(self.dir, base, name)
            os.makedirs(path if data is None else os.path.dirname(path), exist_ok=True)
            if data is not None:
                with open(path, "wb") as f:
                    f.write(data)
        return self.path(base)

    def make_link(self, target, path):
        if os.name == "nt":  # a junction, since links need special rights on Windows
            subprocess.run(["cmd", "/c", "mklink", "/J", path, target], check=True,
                           stdout=subprocess.DEVNULL)
        else:
            os.symlink(target, path)

    def fails(self, code, message, *argv):
        """The command fails and changes nothing."""
        before = tree(self.dir)
        result, out, err = self.run_cli(*argv)
        self.assertEqual((result, out), (code, ""), err)
        self.assertIn(message, err)
        self.assertTrue(err.startswith("bitweave: "), err)
        self.assertEqual(tree(self.dir), before)
        return err


class TestFolders(FolderCase):
    CONTENTS = {"a.txt": TEXT, "sub/b.bin": bytes(range(256)) * 20, "sub/deep/er/c": b"",
                "sub-2/\u00fc \u6587.txt": b"x", "empty": None, "sub/also empty": None}

    def test_round_trip(self):
        src = self.make(self.CONTENTS)
        before = tree(src)
        dates = {"a.txt": 1_600_000_000_123_456_700, "sub/b.bin": 10**18, "sub/deep/er/c": 10**17}
        for name, ns in dates.items():
            os.utime(os.path.join(src, name), ns=(ns, ns))
        code, out, err = self.run_cli("compress", src, self.path("a"), "--block-size", "1024")
        self.assertEqual((code, err), (0, ""))
        size = sum(len(data) for data in before.values() if data)
        self.assertEqual(out[:50], f"4 files and 2 empty folders: {size} -> "
                                   f"{os.path.getsize(self.path('a'))} bytes, ratio "[:50])
        for target in ("out", "out2" + os.sep):  # with and without a "/" at the end
            code, out, err = self.run_cli("decompress", self.path("a"), self.path(target))
            self.assertEqual((code, err), (0, ""))
            self.assertEqual(out, f"4 files and 2 empty folders: {size} bytes restored, "
                                  "all checksums match\n")
            self.assertEqual(tree(self.path(target)), before)
            for name, ns in dates.items():
                info = os.stat(os.path.join(self.dir, target, name))
                self.assertLess(abs(info.st_mtime_ns - ns), 2000)  # macOS keeps microseconds
        self.assertEqual(tree(src), before)
        self.assertEqual(sorted(os.listdir(self.dir)), ["a", "in", "out", "out2"])

    def test_several_inputs(self):
        self.make({"x": b"1", "y/z": b"2"})
        self.write("file", b"3")
        code, _, err = self.run_cli("compress", self.path("in"), self.path("file"), self.path("a"))
        self.assertEqual((code, err), (0, ""))
        self.assertEqual(self.run_cli("decompress", self.path("a"), self.path("out"))[0], 0)
        self.assertEqual(tree(self.path("out")),
                         {"in": None, "in/x": b"1", "in/y": None, "in/y/z": b"2", "file": b"3"})

    def test_empty_folder_and_overwriting_an_archive(self):
        src = self.make({})
        for flags in ([], ["--overwrite"]):
            code, out, err = self.run_cli("compress", src, self.path("a"), *flags)
            self.assertEqual((code, err), (0, ""))
            self.assertTrue(out.startswith("0 files: 0 -> "), out)
        self.assertEqual(self.run_cli("decompress", self.path("a"), self.path("out"))[0], 0)
        self.assertEqual(os.listdir(self.path("out")), [])

    def test_inspect(self):
        src = self.make({"b": TEXT, "a": b"", "c": None})
        os.utime(os.path.join(src, "b"), (951_782_400, 951_782_400))
        self.assertEqual(self.run_cli("compress", src, self.path("a"))[0], 0)
        code, out, _ = self.run_cli("inspect", self.path("a"))
        self.assertEqual(code, 0)
        self.assertIn("content     2 files and 1 empty folder\n", out)
        self.assertIn("\n         2700  2000-02-29 00:00:00  file     b\n", out)
        self.assertIn("not decoded or checked", out)
        self.write("evil", F.compress([F.Entry("\x1b[2J\u202ex", F.FILE, -1)])[0])
        code, out, _ = self.run_cli("inspect", self.path("evil"))
        self.assertIn("1969-12-31 23:59:59  file     \\u{1b}[2J\\u{202e}x\n", out)

    @unittest.skipUnless(PROGRAM, "compares another program with the Python version")
    def test_same_as_python(self):
        src = self.make({**self.CONTENTS, "r": random.Random(9).randbytes(9000), "z": TEXT * 200})
        for inputs in ([src], [src, self.write("one", b"1")]):
            for flags in ([], ["--report", "--block-size", "4096"], ["--report", "--all-codecs"]):
                results = []
                for name, run in (("p", self.run_python), ("r", self.run_cli)):
                    results.append([run("compress", *inputs, self.path("a"), "--overwrite", *flags),
                                    self.read("a"), run("inspect", self.path("a"))])
                    name = f"{name}{len(inputs)}{len(flags)}"
                    results[-1] += [run("decompress", self.path("a"), self.path(name)),
                                    tree(self.path(name))]
                self.assertEqual(*results)

    def test_links_are_never_followed(self):
        src = self.make({"a": b"1", "sub/b": b"2"})
        self.make({"secret": b"outside"}, "other")
        self.make_link(self.path("other"), os.path.join(src, "sub", "link"))
        self.make_link(src, os.path.join(src, "circle"))
        os.mkdir(os.path.join(src, "only"))
        self.make_link(self.path("other"), os.path.join(src, "only", "link"))
        code, out, err = self.run_cli("compress", src, self.path("arc"))
        self.assertEqual((code, out), (1, ""))
        self.assertIn("found a link (use --skip-links", err)
        self.assertFalse(os.path.exists(self.path("arc")))
        code, out, err = self.run_cli("compress", src, self.path("arc"), "--skip-links")
        self.assertEqual((code, err), (0, ""))
        self.assertTrue(out.endswith(", restore checked, 3 links left out\n"), out)
        self.assertEqual(self.run_cli("decompress", self.path("arc"), self.path("out"))[0], 0)
        self.assertEqual(tree(self.path("out")), {"a": b"1", "sub": None, "sub/b": b"2", "only": None})

    def test_a_link_as_input_is_followed(self):
        self.make_link(self.make({"a": b"1"}), self.path("link"))
        self.assertEqual(self.run_cli("compress", self.path("link"), self.path("arc"))[0], 0)
        self.assertEqual(self.run_cli("decompress", self.path("arc"), self.path("out"))[0], 0)
        self.assertEqual(tree(self.path("out")), {"a": b"1"})

    def test_wrong_inputs_and_outputs(self):
        src = self.make({"a": b"1", "sub/a": b"2"})
        arc = self.write("arc", F.compress([F.Entry("a", F.FILE, 0, b"new")])[0])
        text = self.write("text", b"keep me")
        inner = os.path.join(src, "sub", "a")
        for flags in ([], ["--overwrite"]):
            self.fails(1, "cannot be inside", "compress", src, os.path.join(src, "x"), *flags)
            self.fails(1, "cannot be inside", "compress", text, src, os.path.join(src, "sub", "x"), *flags)
            self.fails(1, "needs a new name", "decompress", arc, src, *flags)
            self.fails(1, "needs a new name", "decompress", arc, text, *flags)
            self.fails(1, "needs a new name", "decompress", arc, arc, *flags)
            self.fails(1, "not a regular file", "compress", text, src, src, *flags)
            self.fails(1, "same file", "compress", src, text, text, *flags)
        self.fails(1, "already exists", "compress", src, arc)
        self.fails(1, "only a BitWeave archive can", "compress", src, text, "--overwrite")
        self.fails(1, "only a BitWeave archive can", "compress", src, inner, text, "--overwrite")
        self.fails(1, "same name: a", "compress", inner, os.path.join(src, "a"), self.path("x"))
        self.fails(1, "no name of its own", "compress", src, os.path.join(src, "sub", ".."), self.path("x"))
        self.fails(1, "missing", "compress", src, self.path("missing"), self.path("x"))
        self.fails(1, "folder does not exist", "compress", src, self.path("no/x"))
        self.fails(1, "folder does not exist", "decompress", arc, self.path("no/x"))

    def test_hostile_names_never_leave_the_folder(self):
        for names in ((b"../evil",), (b"/evil",), (b"a", b"a/b"), (b"a/../../evil",), (b"",),
                      (os.fsencode(self.path("evil")).replace(b"\\", b"/") + b"/../evil",)):
            with self.subTest(names):
                self.write("arc", forged(*names))
                self.fails(3, "bad archive: entry", "decompress", self.path("arc"), self.path("out"))

    @unittest.skipUnless(os.name == "nt", "about names that only Windows treats specially")
    def test_windows_names(self):
        evil = self.path("evil")
        for name in ("..\\evil", evil, evil.replace("\\", "/"), "\\\\server\\share\\x", "C:evil",
                     "NUL", "x/con.txt", "file:stream", "dot.", "space ", "a/.. /b", "a/.../b",
                     "com\u00b9", "a\nb", "a?"):
            with self.subTest(name):
                entries = [F.Entry("0", F.FILE, 0, b"first"), F.Entry(name, F.FILE, 0, b"x")]
                self.write("arc", F.compress(entries)[0])
                self.fails(1, "on Windows: ", "decompress", self.path("arc"), self.path("out"))
        self.write("arc", forged(b"NUL", b"z"))
        self.assertEqual(self.run_cli("inspect", self.path("arc"))[0], 0)

    def test_names_this_disk_cannot_tell_apart(self):
        self.write("case", b"")
        both = not os.path.exists(self.path("CASE"))
        for i, (a, b) in enumerate((("Name", "name"), ("Name", "name/x"), ("Name/x", "name/y"), ("Name/x", "name"))):
            entries = [F.Entry(a, F.FILE, 0, b"1"), F.Entry(b, F.FILE, 0, b"2")]
            self.write("arc", F.compress(entries)[0])
            argv = ("decompress", self.path("arc"), self.path(f"out{i}"))
            with self.subTest((a, b)):
                if both:
                    self.assertEqual(self.run_cli(*argv)[0], 0)
                else:
                    self.fails(1, "does not distinguish it", *argv)

    def test_damage_leaves_nothing_behind(self):
        src = self.make({f"{i:03}": random.Random(i).randbytes(1500) for i in range(60)})
        self.assertEqual(self.run_cli("compress", src, self.path("a"), "--block-size", "1024")[0], 0)
        good = self.read("a")
        for i in (60, len(good) // 2, len(good) - 5):
            damaged = bytearray(good)
            damaged[i] ^= 1
            self.write("a", damaged)
            self.fails(3, "bad archive", "decompress", self.path("a"), self.path("out"))
        self.write("a", good[:-1])
        self.fails(3, "bad archive", "decompress", self.path("a"), self.path("out"))

    def test_unreadable_file_stops(self):
        src = self.make({"a": b"1", "locked": b"2", "z": b"3"})
        locked = os.path.join(src, "locked")
        if os.name == "nt":
            import ctypes
            from ctypes import wintypes
            kernel = ctypes.WinDLL("kernel32")
            kernel.CreateFileW.restype = wintypes.HANDLE
            kernel.CreateFileW.argtypes = [wintypes.LPCWSTR, wintypes.DWORD, wintypes.DWORD,
                                           ctypes.c_void_p, wintypes.DWORD, wintypes.DWORD, wintypes.HANDLE]
            kernel.CloseHandle.argtypes = [wintypes.HANDLE]
            handle = kernel.CreateFileW(locked, 0x80000000, 0, None, 3, 0, None)  # shared with nobody
            self.addCleanup(kernel.CloseHandle, handle)
        elif os.getuid() == 0:
            self.skipTest("root can read everything")
        else:
            os.chmod(locked, 0)
        code, out, err = self.run_cli("compress", src, self.path("arc"))
        self.assertEqual((code, out), (1, ""))
        self.assertIn("locked", err)
        self.assertEqual(os.listdir(self.dir), ["in"])

    def test_only_one_file(self):
        rng = random.Random(10)
        sizes = [0, 1, 1023, 1024, 1024, 0, 500, 3000, 548, 1, 2047, 0, 5]
        contents = {f"{i % 3}/{i} \u00fc.bin": rng.randbytes(n // 2) + bytes(n - n // 2)
                    for i, n in enumerate(sizes)}
        contents["x"] = TEXT
        entries = [F.Entry(name, F.FILE, 10**18, data) for name, data in contents.items()]
        self.write("arc", F.compress(entries, 1024)[0])
        for name, data in contents.items():
            code, out, err = self.run_cli("decompress", self.path("arc"), self.path("out"),
                                          "--only", name, "--overwrite")
            self.assertEqual((code, out, err), (0, f"{len(data)} bytes restored, checksums match\n", ""))
            self.assertEqual(self.read("out"), data)
            self.assertEqual(os.stat(self.path("out")).st_mtime_ns, 10**18)
        self.assertEqual(sorted(os.listdir(self.dir)), ["arc", "out"])

    def test_only_with_damage(self):
        entries = [F.Entry(name, F.FILE, 0, name.encode() * 1024) for name in "abc"]
        archive = bytearray(F.compress(entries, 1024, force=A.CODEC_RAW)[0])
        archive[F.HEADER_SIZE + 1024 + 5] ^= 1  # inside b
        self.write("arc", archive)
        self.write("b", b"keep me")
        self.fails(3, "block 1: checksum does not match", "decompress", self.path("arc"),
                   self.path("b"), "--only", "b", "--overwrite")
        for name in "ac":
            argv = ("decompress", self.path("arc"), self.path(name), "--only", name)
            self.assertEqual(self.run_cli(*argv)[0], 0)
            self.assertEqual(self.read(name), name.encode() * 1024)

    def test_only_refuses(self):
        entries = [F.Entry("a/b", F.FILE, 0, b"x"), F.Entry("empty", F.EMPTY_FOLDER, 0)]
        arc = self.write("arc", F.compress(entries)[0])
        old = self.write("old", b"keep me")
        new = self.path("new")
        for name in ("b", "A/B", "a/b/", "/a/b", "a/", "", "a\\b", "../a/b"):
            self.fails(1, "not in the archive", "decompress", arc, new, "--only", name)
        for name in ("a", "empty"):
            self.fails(1, "this is a folder", "decompress", arc, new, "--only", name)
        self.fails(1, "already exists", "decompress", arc, old, "--only", "a/b")
        self.fails(1, "same file", "decompress", arc, arc, "--only", "a/b", "--overwrite")
        self.fails(1, "folder does not exist", "decompress", arc, self.path("no/x"), "--only", "a/b")
        single = self.write("single", engine.compress(TEXT)[0])
        self.fails(1, "holds a single file", "decompress", single, new, "--only", "a/b")
        self.fails(3, "bad archive", "decompress", old, new, "--only", "a/b")

    def test_decrypted_archives(self):
        # what the age program makes of an encrypted archive of a single file
        entry = F.Entry("name.txt", F.FILE, 10**18, TEXT)
        arc = self.write("arc", F.compress([entry], flags=F.TRAILER | F.SINGLE)[0])
        out = self.path("out")
        for argv in ((), ("--only", "name.txt", "--overwrite")):
            self.assertEqual(self.run_cli("decompress", arc, out, *argv)[0], 0)
            self.assertEqual(self.read("out"), TEXT)
            self.assertEqual(os.stat(out).st_mtime_ns, 10**18)
        self.fails(1, "output already exists", "decompress", arc, out)
        self.assertIn("name.txt", self.run_cli("inspect", arc)[1])
        several = [entry, F.Entry("other", F.FILE, 0, b"x")]
        self.write("arc", F.compress(several, flags=F.TRAILER)[0])
        self.assertEqual(self.run_cli("decompress", arc, self.path("folder"))[0], 0)
        self.assertEqual(self.read("folder/other"), b"x")

    def test_only_uses_the_output_name(self):
        """So a name that is dangerous or impossible here does no harm."""
        for name in ("..\\evil", "NUL", "C:\\evil", "a:b"):
            self.write("arc", F.compress([F.Entry(name, F.FILE, 0, b"x")])[0])
            code, _, err = self.run_cli("decompress", self.path("arc"), self.path("out"),
                                        "--overwrite", "--only=" + name)
            self.assertEqual((code, err), (0, ""))
            self.assertEqual(tree(self.dir), {"arc": self.read("arc"), "out": b"x"})

    @unittest.skipIf(os.name == "nt", "about Linux and macOS")
    def test_programs_and_special_files(self):
        src = self.make({"run": b"#!/bin/sh\n", "text": b"x"})
        os.chmod(os.path.join(src, "run"), 0o755)
        self.assertEqual(self.run_cli("compress", src, self.path("arc"))[0], 0)
        self.assertEqual(self.run_cli("decompress", self.path("arc"), self.path("out"))[0], 0)
        self.assertTrue(os.access(self.path("out/run"), os.X_OK))
        self.assertFalse(os.stat(self.path("out/text")).st_mode & 0o111)
        for name in ("run", "text"):  # the same rights as when restoring everything
            argv = ("decompress", self.path("arc"), self.path(name), "--only", name)
            self.assertEqual(self.run_cli(*argv)[0], 0)
            self.assertEqual(os.stat(self.path(name)).st_mode, os.stat(self.path("out/" + name)).st_mode)
        os.mkfifo(os.path.join(src, "pipe"))
        code, _, err = self.run_cli("compress", src, self.path("new"))
        self.assertEqual(code, 1)
        self.assertIn("neither a file nor a folder", err)

    @unittest.skipUnless(sys.platform == "linux", "only Linux allows such names")
    def test_name_that_is_not_unicode(self):
        src = self.make({})
        with open(os.fsencode(src) + b"/\xff", "wb"):
            pass
        code, _, err = self.run_cli("compress", src, self.path("arc"))
        self.assertEqual(code, 1)
        self.assertIn("not valid Unicode", err)

    @unittest.skipIf(os.name == "nt", "Windows cannot limit how much a program writes")
    def test_failed_write_partway(self):
        import resource
        self.make({"a": b"1", "sub/big": random.Random(8).randbytes(3 << 20), "z": b"2"})
        self.assertEqual(self.run_cli("compress", self.path("in"), self.path("arc"))[0], 0)
        program = [PROGRAM] if PROGRAM else [sys.executable, "-m", "bitweave"]
        for command in (["compress", self.path("in")], ["decompress", self.path("arc")]):
            r = subprocess.run(
                [*program, *command, self.path("out")], cwd=ROOT, capture_output=True,
                encoding="utf-8", timeout=60, restore_signals=False,
                preexec_fn=lambda: resource.setrlimit(resource.RLIMIT_FSIZE, (1 << 20, 1 << 20)))
            self.assertEqual((r.returncode, r.stdout), (1, ""), r.stderr)
            self.assertIn("arge", r.stderr)  # "File too large"
            self.assertEqual(sorted(os.listdir(self.dir)), ["arc", "in"])

    @unittest.skipUnless(PROGRAM, "the Python version is tested with a simulated Ctrl+C")
    def test_ctrl_c_leaves_nothing_behind(self):
        entries = [F.Entry(f"{i % 40:02}/{i:04}", F.FILE, 0, b"%d" % i * 500) for i in range(3000)]
        entries.append(F.Entry("big", F.FILE, 0, bytes(20 << 20)))
        self.write("arc", F.compress(entries)[0])
        windows = os.name == "nt"
        stopped = 0
        for attempt in range(10):
            p = subprocess.Popen([PROGRAM, "decompress", self.path("arc"), self.path("out")],
                                 stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
                                 creationflags=subprocess.CREATE_NEW_PROCESS_GROUP if windows else 0)
            while p.poll() is None and len(os.listdir(self.dir)) == 1:
                pass  # it has not begun to write
            time.sleep(attempt * 0.02)
            if p.poll() is None:
                p.send_signal(signal.CTRL_BREAK_EVENT if windows else signal.SIGINT)
            err = p.communicate(timeout=60)[1]
            if p.returncode == 130:
                stopped += 1
                self.assertEqual(err.strip(), b"bitweave: stopped")
                self.assertEqual(os.listdir(self.dir), ["arc"])
            else:
                self.assertEqual((p.returncode, err), (0, b""))
                self.assertEqual(len(tree(self.path("out"))), 3041)
                os.rename(self.path("out"), self.path("arc") + ".done")
                shutil.rmtree(self.path("arc.done"))
        self.assertGreater(stopped, 0)

    @python_only
    def test_failed_or_interrupted_restore_leaves_nothing_behind(self):
        arc = self.write("arc", F.compress([F.Entry("a/b", F.FILE, 0, b"x")])[0])
        argv = ("decompress", arc, self.path("out"))
        for where in ("cli.os.rename", "files.os.utime"):
            with mock.patch("bitweave." + where, side_effect=KeyboardInterrupt):
                self.assertEqual(self.run_cli(*argv), (130, "", "bitweave: stopped\n"))
            self.assertEqual(os.listdir(self.dir), ["arc"])
        with mock.patch("bitweave.cli.os.rename", side_effect=PermissionError("in use")), \
                mock.patch("bitweave.cli.time.sleep") as sleep:
            self.fails(1, "in use", *argv)
        self.assertEqual(sleep.call_count, 19 if os.name == "nt" else 0)

    @python_only
    def test_limit_and_check(self):
        src = self.make({"a": b"1"})
        wrong = F.compress([F.Entry("a", F.FILE, 0, b"2")])
        with mock.patch("bitweave.cli.folder.compress", return_value=wrong):
            self.fails(5, "internal error", "compress", src, self.path("arc"))
        with open(os.path.join(src, "big"), "wb") as f:
            f.truncate(A.MAX_ORIGINAL)
        code, _, err = self.run_cli("compress", src, self.path("arc"))
        self.assertEqual((code, os.listdir(self.dir)), (4, ["in"]), err)


PASSWORD = "correct horse \u00fc \u6587"


class TestEncryption(FolderCase):
    """Only the Rust version can encrypt. Its archives are compared with an independent age reader
    in rust/tests/age_check.py."""

    CONTENTS = {"a.txt": TEXT, "sub/b.bin": bytes(range(256)) * 600, "sub/empty": None}

    def setUp(self):
        super().setUp()
        if not PROGRAM:
            self.skipTest("the Python version has no encryption")
        self.pw = self.write("pw", PASSWORD.encode() + b"\n")

    def encrypt(self, src, arc="arc.bwv"):
        code, out, err = self.run_cli("compress", src, self.path(arc), "--encrypt",
                                      "--password-file", self.pw)
        self.assertEqual((code, err), (0, ""))
        self.assertIn(", restore checked, encrypted", out)
        return self.path(arc)

    def decrypt(self, arc, out, *argv, pw=None):
        return self.run_cli("decompress", arc, self.path(out), "--password-file", pw or self.pw, *argv)

    def test_round_trip(self):
        src = self.make(self.CONTENTS)
        arc = self.encrypt(src)
        self.assertEqual(self.decrypt(arc, "out")[0], 0)
        self.assertEqual(tree(self.path("out")), tree(src))
        code, out, _ = self.decrypt(arc, "one", "--only", "a.txt")
        self.assertEqual((code, out), (0, "2700 bytes restored, checksums match\n"))
        self.assertEqual(self.read("one"), TEXT)
        code, out, _ = self.run_cli("inspect", arc, "--password-file", self.pw)
        self.assertEqual(code, 0)
        self.assertRegex(out, r"(?s)encrypted   yes\n.*2 files and 1 empty folder.*sub/b\.bin")
        for hidden in (b"a.txt", b"b.bin", b"BWV", TEXT[:20]):
            self.assertNotIn(hidden, self.read("arc.bwv"))

    def test_single_file(self):
        for data in (b"", b"x", TEXT * 100):
            src = self.write("in.txt", data)
            os.utime(src, ns=(10**18, 10**18))
            arc = self.encrypt(src)
            code, out, err = self.decrypt(arc, "out")
            self.assertEqual((code, out), (0, f"{len(data)} bytes restored, checksums match\n"), err)
            self.assertEqual(self.read("out"), data)
            self.assertEqual(os.stat(self.path("out")).st_mtime_ns, 10**18)
            self.fails(1, "output already exists", "decompress", arc, self.path("out"),
                       "--password-file", self.pw)
            for name in (arc, self.path("out")):
                os.remove(name)

    def test_password_file(self):
        arc = self.encrypt(self.write("in", TEXT))
        for text in (PASSWORD, PASSWORD + "\r\n", "\ufeff" + PASSWORD):  # the same password
            pw = self.write("pw2", text.encode())
            self.assertEqual(self.decrypt(arc, "out", "--overwrite", pw=pw)[0], 0, text)
        for text, code, message in (
                (PASSWORD.encode() + b" ", 3, "wrong password, or the archive is damaged"),
                (b"wrong", 3, "wrong password"), (b"", 3, "wrong password"),
                (b"a\nb", 1, "more than one line"), (b"\xff\xfea\0", 1, "not UTF-8")):
            self.write("pw2", text)
            self.fails(code, message, "decompress", arc, self.path("new"), "--password-file",
                       self.path("pw2"))
        self.write("pw2", b"\n")
        self.fails(1, "the password is empty", "compress", arc, self.path("new"), "--encrypt",
                   "--password-file", self.path("pw2"))
        self.write("pw2", b"short")
        code, _, err = self.run_cli("compress", self.path("in"), self.path("new"), "--encrypt",
                                    "--password-file", self.path("pw2"))
        self.assertEqual(code, 0)
        self.assertIn("warning: passwords below 12 characters", err)

    def test_the_password_file_is_never_replaced(self):
        arc = self.encrypt(self.write("in", TEXT))
        end = ("--password-file", self.pw, "--overwrite")
        message = "the output would replace the password file"
        self.fails(1, message, "compress", self.path("in"), self.pw, "--encrypt", *end)
        self.fails(1, message, "decompress", arc, self.pw, *end)

    @unittest.skipUnless(os.name == "nt", "other systems can remove an open file")
    def test_decrypted_data_left_behind_is_reported(self):
        arc = self.encrypt(self.write("in", random.Random(3).randbytes(30 << 20)))
        data = bytearray(self.read("arc.bwv"))
        data[-100_000] ^= 1
        self.write("arc.bwv", data)
        p = subprocess.Popen([PROGRAM, "decompress", arc, self.path("out"), "--password-file", self.pw],
                             stderr=subprocess.PIPE, encoding="utf-8")
        tmp = self.path(f"out.{p.pid}.tmp")
        while p.poll() is None:
            if os.path.exists(tmp):
                with open(tmp, "rb"):  # as a virus scanner might
                    err = p.communicate(timeout=60)[1]
        self.assertEqual(p.returncode, 3, err)
        self.assertIn(f"could not remove {tmp}", err)

    def test_a_password_for_a_plain_archive(self):
        # someone may have replaced the encrypted archive
        self.run_cli("compress", self.write("in", TEXT), self.path("arc"))
        message = "a password was given, but the archive is not encrypted"
        self.fails(1, message, "decompress", self.path("arc"), self.path("out"),
                   "--password-file", self.pw)
        self.fails(1, message, "inspect", self.path("arc"), "--password-file", self.pw)

    def test_damage_leaves_nothing_behind(self):
        arc = self.encrypt(self.make(self.CONTENTS))
        good = self.read("arc.bwv")
        header = good.index(b"\n---") + 48
        for i in (0, 30, 70, header - 5, header + 3, header + 20, len(good) // 2, len(good) - 1):
            self.write("arc.bwv", good[:i] + bytes([good[i] ^ 1]) + good[i + 1:])
            code, _, err = self.decrypt(arc, "out")
            self.assertIn(code, (3, 4) if i else (1,), err)  # without its first byte, a plain file
            self.assertFalse(os.path.exists(self.path("out")), i)
        for damaged in (good[:-1], good[:header], good[:header + 40], good + b"x"):
            self.write("arc.bwv", damaged)
            self.fails(3, "", "decompress", arc, self.path("out"), "--password-file", self.pw)

    def test_overwriting(self):
        src = self.make(self.CONTENTS)
        argv = ("--encrypt", "--password-file", self.pw, "--overwrite")
        other = self.write("other.age", b"age-encryption.org/v1\n-> X25519 ...")
        self.fails(1, "only a BitWeave archive can be replaced", "compress", src, other, *argv)
        arc = self.encrypt(src)
        before = self.read("arc.bwv")
        self.assertEqual(self.run_cli("compress", src, arc, *argv)[0], 0)
        self.assertNotEqual(self.read("arc.bwv")[-9:], before[-9:])  # new keys every time

    @unittest.skipIf(os.name == "nt", "needs a Unix terminal")
    def test_prompt(self):
        import pty
        import select

        def talk(answers, *argv):
            pid, terminal = pty.fork()
            if pid == 0:
                os.execv(PROGRAM, [PROGRAM, *argv])
            shown = b""

            def read():
                """Return b"" at the end of the program."""
                nonlocal shown
                if not select.select([terminal], [], [], 60)[0]:
                    os.kill(pid, signal.SIGKILL)  # it hangs
                try:
                    data = os.read(terminal, 1000)
                except OSError:  # how Linux reports the end; macOS returns b""
                    data = b""
                shown += data
                return data

            for prompt, answer in answers:
                while not shown.endswith(prompt):
                    self.assertTrue(read(), shown)
                time.sleep(0.2)  # the program hides what is typed just after the prompt
                os.write(terminal, answer)
            while read():
                pass
            code = os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1])
            os.close(terminal)
            return code, shown

        src, arc = self.write("in", TEXT), self.path("arc")
        word = PASSWORD.encode() + b"\n"
        new = (b"New password: ", word)
        compress = ("compress", src, arc, "--encrypt")
        code, shown = talk([new, (b"Repeat it: ", b"other\n")], *compress)
        self.assertEqual(code, 1, shown)
        self.assertIn(b"the two passwords are different", shown)
        self.assertEqual(talk([(b"New password: ", b"\x03")], *compress)[0], 130)  # Ctrl+C
        self.assertEqual(sorted(os.listdir(self.dir)), ["in", "pw"])
        code, shown = talk([new, (b"Repeat it: ", word)], *compress)
        self.assertEqual(code, 0, shown)
        self.assertNotIn(b"horse", shown)
        code, shown = talk([(b"Password: ", word)], "decompress", arc, self.path("out"))
        self.assertEqual((code, self.read("out")), (0, TEXT), shown)


class TestEncryptedInPython(CliCase):
    @python_only
    def test_says_that_it_cannot(self):
        arc = self.write("arc", b"age-encryption.org/v1\n-> scrypt ...")
        for argv in (("inspect", arc), ("decompress", arc, self.path("out")),
                     ("decompress", arc, self.path("out"), "--only", "x")):
            code, out, err = self.run_cli(*argv)
            self.assertEqual((code, out), (1, ""))
            self.assertIn("encrypted, which only the Rust version", err)
        self.assertEqual(os.listdir(self.dir), ["arc"])


if __name__ == "__main__":
    unittest.main()
