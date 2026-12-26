"""Tests of format version 3. `rust/tests/compare.py` adds many random and forged archives."""

import base64
import struct
import unittest

from bitweave import folder as F
from bitweave.archive import ArchiveError, SizeLimitError

TEXT = b"The quick brown fox jumps over the lazy dog. " * 60  # 2700 bytes
FILES = [F.Entry("notes/b.txt", F.FILE, 1_700_000_000_123_456_789, TEXT),
         F.Entry("notes/a.txt", F.FILE, -1, b"a"),
         F.Entry("run", F.EXECUTABLE, 0, b"#!/bin/sh\n"),
         F.Entry("notes!", F.FILE, 0, b""),
         F.Entry("empty", F.EMPTY_FOLDER, 5)]
SORTED = ["empty", "notes/a.txt", "notes/b.txt", "notes!", "run"]
# FILES in blocks of 1024 bytes. Must stay readable as long as version 3 is supported.
EXAMPLE = """
QldWAAMAAAQAAP8AAAAAAAAA+gAAAFj0owF1hPTAkMP5w5NGFd2IALNN1AVH4WgV3Gc6FliEAAAAAIACAAAAAAgAf///4AAA
AAAAAAAAAAAAAAAAAAAAgAIGBgUGBgYEBgYFBgYGBgYGBAYGBQYGBQYGBgUFAwKAAAEBHgEAAIWxY6nnfqXSf7gxf80nvz2P
60jyLG0K0MHysF/NX/hX/hUXhAAAAACAAgAAAAAIAH///+AAAAAAAAAAAAAAAAAAAAAAAIACBgYGBgYGBAYGBQYGBgYGBgQG
BgUGBgUGBgUFBQMCgAABARkBAABje6tDF87C2DHctMNi+L/8mTzNZcdeD/NE9gv5q/8K/8KjcIAAIAAA0AMAAAAACAB////g
AAAAAAAAAAAAAAAAAAAAAAGABgMGBgYFBgYFBgYEBgYEBQYGBgYFBAYGBQUGBQYGBgUFBQQCgAABAUIBAADnqIT0oDwyHGNJ
jNNbxgZDuTstw2CfPGifjaS/zV/8NVuG61jXPZE7AAD6AAAAAwAAAAUAAAADbQAAAHDFhin7Db8aP5niP8np3NlD4bz2weCc
OD6w3HzZc4EkA20AAAAkVm1rOAfUhGH2d/hmiCDL//oOqrhzqRjiBY8xv7WHTgN3AAAAjyoOTP0Pl4wCLfTWY/LlvP7NDJH4
x5/ARo+tA7SgRqQCAAAAAAAAAAAFAAAAAAAAAAUAZW1wdHkAAQAAAAAAAAD//////////wsAbm90ZXMvYS50eHQAjAoAAAAA
AAAVzYU9/pyXFwsAbm90ZXMvYi50eHQAAAAAAAAAAAAAAAAAAAAAAAYAbm90ZXMhAQoAAAAAAAAAAAAAAAAAAAADAHJ1bg==
"""


def listing(entries, blocks=()):
    """A list with these (name, kind, size) entries."""
    out = struct.pack(F.COUNTS_FORMAT, len(blocks), len(entries))
    out += b"".join(struct.pack(F.BLOCK_FORMAT, *b) for b in blocks)
    for name, kind, size in entries:
        out += struct.pack(F.ENTRY_FORMAT, kind, size, 0, len(name)) + name
    return out


def forged(entries, blocks=(), bodies=b"", block_size=1024):
    """An archive with a correct checksum, whatever its list says."""
    data = listing(entries, blocks)
    return F.seal(block_size, bodies, data, F.join_blocks([(0, data)]))


class TestRoundTrip(unittest.TestCase):
    def test_files_come_back_in_order(self):
        for block_size in (1024, 262144):
            for options in ({}, {"all_codecs": True}, {"force": 0}):
                result = F.decompress(F.compress(FILES, block_size, **options)[0])
                self.assertEqual([e.name for e in result], SORTED)
                self.assertEqual(sorted(result), sorted(FILES))

    def test_order_of_input_does_not_matter(self):
        self.assertEqual(F.compress(FILES), F.compress(FILES[::-1]))

    def test_nothing_and_only_empty_files(self):
        for entries in ([], [F.Entry("a", F.FILE, 0), F.Entry("b", F.FILE, 0)]):
            self.assertEqual(F.decompress(F.compress(entries)[0]), entries)

    def test_example_stays_readable(self):
        archive = base64.b64decode(EXAMPLE)
        self.assertEqual(sorted(F.decompress(archive)), sorted(FILES))
        self.assertEqual(F.compress(FILES, 1024)[0], archive)


class TestNames(unittest.TestCase):
    def check(self, names, message):
        """Neither written nor read."""
        with self.assertRaisesRegex(ValueError, message):
            F.compress([F.Entry(n, F.FILE, 0) for n in names])
        with self.assertRaisesRegex(ArchiveError, message):
            F.decompress(forged([(n.encode(), F.FILE, 0) for n in names]))

    def test_names_that_could_leave_the_folder(self):
        for name in ("", "/", "/etc/passwd", "..", "../x", "a/../../x", "a/..", ".", "./a", "a/./b",
                     "a//b", "a/", "a\0b"):
            with self.subTest(name):
                self.check([name], "entry 0: unsafe name")

    def test_allowed_names(self):
        # Some of these cannot be stored on Windows. Restoring checks that, not the format.
        names = ["...", "..a", "a..", " ", "C:\\x", "NUL", "\u00fc", "\U0001f600", "a\nb", "-x"]
        entries = [F.Entry(n, F.FILE, 0) for n in names]
        self.assertEqual(sorted(F.decompress(F.compress(entries)[0])), sorted(entries))

    def test_same_name_twice(self):
        self.check(["a", "a"], "entry 1: name appears twice")

    def test_wrong_order_is_refused(self):
        for names in ((b"b", b"a"), (b"a!", b"a/b")):  # "/" comes before "!"
            with self.assertRaisesRegex(ArchiveError, "entry 1: name appears twice or is not"):
                F.decompress(forged([(n, F.FILE, 0) for n in names]))

    def test_file_that_is_also_a_folder(self):
        self.check(["a", "a/b"], "entry 1: lies inside a file")
        self.check(["a!", "a/b/c", "a"], "entry 1: lies inside|entry 1: name appears")
        with self.assertRaisesRegex(ValueError, "lies inside"):
            F.compress([F.Entry("a", F.EMPTY_FOLDER, 0), F.Entry("a/b", F.FILE, 0)])

    def test_not_utf8(self):
        for name in (b"\xff", b"\xed\xa0\x80", b"\xc0\xaf"):  # also a surrogate and a hidden "/"
            with self.assertRaisesRegex(ArchiveError, "entry 0: name is not UTF-8"):
                F.decompress(forged([(name, F.FILE, 0)]))
        with self.assertRaises(ValueError):
            F.compress([F.Entry("\ud800", F.FILE, 0)])

    def test_longest_name(self):
        entries = [F.Entry("a" * 65535, F.FILE, 0)]
        self.assertEqual(F.decompress(F.compress(entries)[0]), entries)
        with self.assertRaisesRegex(ValueError, "name too long"):
            F.compress([F.Entry("a" * 65536, F.FILE, 0)])


class TestDamage(unittest.TestCase):
    def test_every_changed_or_missing_byte_is_noticed(self):
        archive, _ = F.compress(FILES, 1024)
        for i in range(len(archive)):
            for damaged in (archive[:i] + bytes([archive[i] ^ 1]) + archive[i + 1:], archive[:i],
                            archive[:i] + archive[i + 1:]):
                with self.assertRaises(ArchiveError):
                    F.decompress(damaged)
        with self.assertRaises(ArchiveError):
            F.decompress(archive + b"\0")

    def test_other_flags_are_kept_for_later(self):
        archive = bytearray(F.compress(FILES)[0])
        archive[5] = 4
        with self.assertRaisesRegex(ArchiveError, "unknown flags 4"):
            F.decompress(bytes(archive))

    def test_flags_for_encryption(self):
        file, folder = F.Entry("a", F.FILE, 5, b"abc" * 999), F.Entry("b", F.EMPTY_FOLDER, 0)
        for flags in range(4):
            entries = [file] if flags & F.SINGLE else [file, folder]
            archive = F.compress(entries, 1024, flags=flags)[0]
            self.assertEqual(archive[5], flags)
            self.assertEqual(F.decompress(archive), entries)
            self.assertEqual(F.decompress_one(archive, "a"), file)
            for i in range(len(archive)):
                changed = archive[:i] + bytes([archive[i] ^ 1]) + archive[i + 1:]
                for damaged in (archive[:i], changed):
                    with self.assertRaises(ArchiveError):
                        F.decompress(damaged)
        for wrong in ([], [folder], [file, folder]):
            with self.assertRaisesRegex(ValueError, "not a single file"):
                F.compress(wrong, flags=F.SINGLE)
            block_size, listing, start, end = F.read_list(archive := F.compress(wrong)[0])
            marked = F.seal(block_size, archive[start:end], listing, archive[end:], F.SINGLE)
            with self.assertRaisesRegex(ArchiveError, "marked as a single file"):
                F.decompress(marked)

    def test_forged_lists(self):
        a = (b"a", F.FILE, 3)
        block = (0, 3, bytes(32))
        for entries, blocks, bodies, message in (
                ([a], [], b"", "block count 0 inconsistent with size 3"),
                ([a], [block], b"abcd", "archive size does not match"),
                ([a], [block], b"", "archive size does not match"),
                ([a], [(0, 4, bytes(32))], b"abcd", "raw body length 4 != 3"),
                ([a], [(4, 3, bytes(32))], b"abc", "invalid codec id 4"),
                ([a], [(3, 339, bytes(32))], bytes(339), "impossible for 3 bytes"),
                ([a], [block], b"abc", "block 0: checksum does not match"),
                ([(b"a", F.EMPTY_FOLDER, 3)], [block], b"abc", "an empty folder has a size"),
                ([(b"a", 3, 3)], [block], b"abc", "unknown kind 3")):
            with self.subTest(message), self.assertRaisesRegex(ArchiveError, message):
                F.decompress(forged(entries, blocks, bodies))

    def test_absurd_sizes_and_counts(self):
        for size in (1 << 41, (1 << 64) - 1):
            with self.assertRaises(SizeLimitError):
                F.decompress(forged([(b"a", F.FILE, size)] * 1 + [(b"b", F.FILE, size)]))
        for counts in ((F.MAX_BLOCKS + 1, 0), (0, F.MAX_ENTRIES + 1)):
            data = struct.pack(F.COUNTS_FORMAT, *counts)
            with self.assertRaisesRegex(ArchiveError, "too many"):
                F.decompress(F.seal(1024, b"", data, F.join_blocks([(0, data)])))


if __name__ == "__main__":
    unittest.main()
