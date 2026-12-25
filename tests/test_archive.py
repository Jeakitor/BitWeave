import hashlib
import os
import struct
import tempfile
import unittest

from bitweave import archive as A
from bitweave.archive import ArchiveError, SizeLimitError

SHA0 = bytes(32)


def header(magic=A.MAGIC, version=1, B=1024, n=0, count=None, sha=SHA0):
    if count is None:
        count = A.expected_block_count(n, B)
    return struct.pack(A.HEADER_FORMAT, magic, version, B, n, count, sha)


def raw_archive(data, B=1024):
    blocks = [(A.CODEC_RAW, data[i:i + B]) for i in range(0, len(data), B)]
    return A.pack(len(data), B, hashlib.sha256(data).digest(), blocks)


class TempDirMixin:
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.dir = self._tmp.name

    def tearDown(self):
        self._tmp.cleanup()

    def write(self, name, data):
        path = os.path.join(self.dir, name)
        with open(path, "wb") as f:
            f.write(data)
        return path


class TestHeader(unittest.TestCase):
    def test_layout_constants(self):
        self.assertEqual(A.HEADER_SIZE, 53)
        self.assertEqual(A.BLOCK_HEADER_SIZE, 5)

    def test_header_snapshot(self):
        h = header(B=65536, n=100000, sha=bytes(range(32)))
        expected = (b"BWV\x00" + b"\x01" + b"\x00\x00\x01\x00"
                    + b"\xa0\x86\x01\x00\x00\x00\x00\x00" + b"\x02\x00\x00\x00"
                    + bytes(range(32)))
        self.assertEqual(h, expected)
        self.assertEqual(A.parse_header(h), A.Header(65536, 100000, 2, bytes(range(32)), version=1))

    def test_parse_wrong_length(self):
        for k in (0, 52, 54):
            with self.assertRaises(ArchiveError):
                A.parse_header(bytes(k))

    def test_arc02_bad_magic(self):
        with self.assertRaises(ArchiveError):
            A.parse_header(header(magic=b"BWV\x01"))

    def test_arc03_bad_version(self):
        for v in (0, 3, 255):
            with self.assertRaises(ArchiveError):
                A.parse_header(header(version=v))

    def test_arc04_block_size_bounds(self):
        for B in (0, 1023, (1 << 20) + 1):
            with self.assertRaises(ArchiveError):
                A.parse_header(header(B=B, count=0))
        for B in (1024, 1 << 20):
            A.parse_header(header(B=B))

    def test_arc05_block_count(self):
        for n, count in ((0, 1), (1, 0), (1024, 2), (1025, 1), (1025, 3)):
            with self.subTest(n=n, count=count):
                with self.assertRaises(ArchiveError):
                    A.parse_header(header(n=n, count=count))

    def test_arc10_size_limit(self):
        n = A.MAX_ORIGINAL + 1
        with self.assertRaises(SizeLimitError):
            A.parse_header(header(B=1 << 20, n=n))
        A.parse_header(header(B=1 << 20, n=A.MAX_ORIGINAL))

    def test_bounds(self):
        h = A.parse_header(header(B=1024, n=2500))
        self.assertEqual(A.min_archive_size(h), 53 + 5 * 3)
        self.assertEqual(A.max_archive_size(h), 53 + 297 * 3 + 4 * 2500)  # version 1
        self.assertEqual(A.max_archive_size(h._replace(version=2)), 53 + 331 * 3 + 4 * 2500)
        self.assertEqual([A.block_length(h, i) for i in range(3)], [1024, 1024, 452])


class TestPackUnpack(unittest.TestCase):
    def test_arc01_round_trip(self):
        data = bytes(range(256)) * 10  # 2560 bytes -> 3 blocks
        h, blocks = A.unpack(raw_archive(data))
        self.assertEqual(h.original_size, 2560)
        self.assertEqual(h.block_count, 3)
        self.assertEqual(b"".join(b for _, b in blocks), data)
        self.assertTrue(all(c == A.CODEC_RAW for c, _ in blocks))

    def test_empty_archive(self):
        arc = raw_archive(b"")
        self.assertEqual(len(arc), 53)
        h, blocks = A.unpack(arc)
        self.assertEqual((h.original_size, h.block_count, blocks), (0, 0, []))

    def test_block_record_bytes(self):
        arc = raw_archive(b"abc")
        self.assertEqual(arc[53:], b"\x00\x03\x00\x00\x00abc")

    def test_arc06_invalid_codec(self):
        arc = bytearray(raw_archive(b"x" * 10))
        arc[53] = 4
        with self.assertRaises(ArchiveError):
            A.unpack(bytes(arc))

    def test_arc17_versions(self):
        arc = bytearray(A.pack(10, 1024, SHA0, [(A.CODEC_LZ77, b"\x01\x02")]))
        self.assertEqual(arc[4], 2)  # version 2 is written
        self.assertEqual(A.unpack(bytes(arc))[1], [(A.CODEC_LZ77, b"\x01\x02")])
        arc[4] = 1  # version 1 has no codec 3
        with self.assertRaisesRegex(ArchiveError, "codec id 3 for version 1"):
            A.unpack(bytes(arc))

    def test_arc07_body_len_exceeds_remaining(self):
        arc = bytearray(raw_archive(b"x" * 10))
        struct.pack_into("<I", arc, 54, 11)
        with self.assertRaises(ArchiveError):
            A.unpack(bytes(arc))

    def test_arc08_raw_body_length(self):
        # well-formed records whose raw length disagrees with the derived length
        n, B = 1500, 1024
        for lens in ((1023, 477), (1024, 475)):
            blocks = [(0, b"a" * lens[0]), (0, b"b" * lens[1])]
            arc = A.pack(n, B, SHA0, blocks)
            with self.subTest(lens=lens), self.assertRaises(ArchiveError):
                A.unpack(arc)

    def test_arc09_trailing_bytes(self):
        for extra in (b"\x00", b"\x00" * 5, b"junk!junk"):
            with self.assertRaises(ArchiveError):
                A.unpack(raw_archive(b"x" * 10) + extra)
        with self.assertRaises(ArchiveError):
            A.unpack(raw_archive(b"") + b"\x00")

    def test_arc11_every_strict_prefix(self):
        arc = raw_archive(bytes(range(256)) * 9)  # 2304 bytes, 3 blocks
        for k in range(len(arc)):
            with self.assertRaises(ArchiveError, msg=f"prefix {k}"):
                A.unpack(arc[:k])

    def test_opaque_non_raw_bodies_accepted_structurally(self):
        arc = A.pack(10, 1024, SHA0, [(A.CODEC_HUFFMAN, b"\x01\x02")])
        h, blocks = A.unpack(arc)
        self.assertEqual(blocks, [(A.CODEC_HUFFMAN, b"\x01\x02")])

    def test_body_longer_than_any_code_can_be(self):
        longest = 4 * 10 + A.MAX_BODY_OVERHEAD[A.VERSION]
        first = (A.CODEC_HUFFMAN, bytes(1024))  # leaves room in the limit for the whole archive
        for size in (longest, longest + 1):
            arc = A.pack(1034, 1024, SHA0, [first, (A.CODEC_LZ77, bytes(size))])
            if size == longest:
                self.assertEqual(len(A.unpack(arc)[1]), 2)
            else:
                with self.assertRaisesRegex(A.ArchiveError, "block 1: .* impossible for 10 bytes"):
                    A.unpack(arc)

    def test_pack_rejects_bad_arguments(self):
        with self.assertRaises(ValueError):
            A.pack(10, 1000, SHA0, [(0, b"x" * 10)])
        with self.assertRaises(ValueError):
            A.pack(10, 1024, b"short", [(0, b"x" * 10)])
        with self.assertRaises(ValueError):
            A.pack(10, 1024, SHA0, [])
        with self.assertRaises(ValueError):
            A.pack(10, 1024, SHA0, [(7, b"x" * 10)])


class TestFileReading(TempDirMixin, unittest.TestCase):
    def test_read_archive_file_round_trip(self):
        arc = raw_archive(b"hello" * 500)
        self.assertEqual(A.read_archive_file(self.write("a.bwv", arc)), arc)

    def test_read_empty_archive_file(self):
        arc = raw_archive(b"")
        self.assertEqual(A.read_archive_file(self.write("e.bwv", arc)), arc)

    def test_arc12_file_shorter_than_header(self):
        for k in (0, 1, 52):
            with self.assertRaises(ArchiveError):
                A.read_archive_file(self.write(f"s{k}.bwv", raw_archive(b"")[:k] + bytes(max(0, k - 53))))

    def test_arc13_file_larger_than_max(self):
        h = header(B=1024, n=0)  # max_archive_size = 53
        with self.assertRaises(ArchiveError):
            A.read_archive_file(self.write("big.bwv", h + b"\x00"))
        h = header(B=1024, n=10)  # max = 53 + 297 + 40 = 390
        with self.assertRaises(ArchiveError):
            A.read_archive_file(self.write("big2.bwv", h + bytes(390 - 53 + 1)))

    def test_arc14_file_smaller_than_min(self):
        h = header(B=1024, n=3000)  # 3 blocks -> min 68
        with self.assertRaises(ArchiveError):
            A.read_archive_file(self.write("small.bwv", h + bytes(14)))

    def test_header_errors_propagate_from_file(self):
        with self.assertRaises(ArchiveError):
            A.read_archive_file(self.write("m.bwv", header(magic=b"ZIP\x00")))
        with self.assertRaises(SizeLimitError):
            A.read_archive_file(self.write("l.bwv", header(B=1 << 20, n=A.MAX_ORIGINAL + 1)))

    def test_read_input_file(self):
        path = self.write("in.bin", b"abc" * 100)
        self.assertEqual(A.read_input_file(path), b"abc" * 100)
        self.assertEqual(A.read_input_file(self.write("empty.bin", b"")), b"")

    def test_arc15_input_over_limit(self):
        path = os.path.join(self.dir, "huge.bin")
        with open(path, "wb") as f:
            f.truncate(A.MAX_ORIGINAL + 1)  # extends without writing data
        with self.assertRaises(SizeLimitError):
            A.read_input_file(path)


if __name__ == "__main__":
    unittest.main()
