import hashlib
import random
import struct
import unittest

from bitweave import archive as A
from bitweave import engine as E
from bitweave.archive import ArchiveError, SizeLimitError

B = 1024


def sample_inputs():
    rng = random.Random(42)
    text = (b"The quick brown fox jumps over the lazy dog. " * 100)
    sizes = (0, 1, B - 1, B, B + 1, 3 * B)
    out = {}
    for n in sizes:
        out[f"zeros_{n}"] = bytes(n)
        out[f"random_{n}"] = rng.randbytes(n)
        out[f"text_{n}"] = (text * (n // len(text) + 1))[:n]
    out["mixed"] = text[:1500] + rng.randbytes(1500) + bytes(1500)
    return out


def s2_bound(n, block_size):
    return n + 53 + 5 * (-(-n // block_size))


class TestRoundTrip(unittest.TestCase):
    def test_eng01_round_trip_and_eng02_bound(self):
        for name, data in sample_inputs().items():
            with self.subTest(name):
                arc, infos = E.compress(data, B)
                self.assertEqual(E.decompress(arc), data)
                self.assertLessEqual(len(arc), s2_bound(len(data), B))
                self.assertEqual(len(infos), -(-len(data) // B))

    def test_eng04_empty(self):
        arc, infos = E.compress(b"")
        self.assertEqual(len(arc), 53)
        self.assertEqual(infos, [])
        self.assertEqual(E.decompress(arc), b"")
        self.assertEqual(A.unpack(arc)[0].sha256, hashlib.sha256(b"").digest())

    def test_one_byte(self):
        arc, _ = E.compress(b"\x7f")
        self.assertEqual(len(arc), 53 + 5 + 1)
        self.assertEqual(E.decompress(arc), b"\x7f")

    def test_block_boundaries(self):
        for n, count, last in ((B - 1, 1, B - 1), (B, 1, B), (B + 1, 2, 1)):
            with self.subTest(n=n):
                arc, infos = E.compress(bytes(n), B)
                self.assertEqual(len(infos), count)
                self.assertEqual(infos[-1].orig_len, last)
                self.assertEqual(len(arc), s2_bound(n, B))  # raw-only hits the bound exactly

    def test_default_block_size(self):
        data = bytes(70000)
        arc, infos = E.compress(data)
        self.assertEqual([i.orig_len for i in infos], [65536, 70000 - 65536])
        self.assertEqual(E.decompress(arc), data)

    def test_eng05_block_info(self):
        _, infos = E.compress(b"a" * 2500, B)
        for info in infos:
            self.assertEqual(info.codec, A.CODEC_RAW)
            self.assertEqual(info.sizes, {A.CODEC_RAW: info.orig_len})

    def test_accepts_bytearray(self):
        data = bytearray(b"xyz" * 700)
        arc, _ = E.compress(data, B)
        self.assertEqual(E.decompress(arc), bytes(data))

    def test_eng08_seeded_random(self):
        rng = random.Random(7)
        for _ in range(200):
            data = rng.randbytes(rng.randrange(0, 3 * B + 1))
            arc, _ = E.compress(data, B)
            self.assertEqual(E.decompress(arc), data)


class TestArguments(unittest.TestCase):
    def test_bad_block_size(self):
        for bad in (0, 1023, (1 << 20) + 1, 1024.0):
            with self.assertRaises(ValueError):
                E.compress(b"x", bad)

    def test_unsupported_force(self):
        for f in (1, 2, None, 3):
            with self.assertRaises(ValueError):
                E.compress(b"x", B, force=f)

    def test_bad_type(self):
        with self.assertRaises(TypeError):
            E.compress("text", B)

    def test_size_limit(self):
        with self.assertRaises(SizeLimitError):
            E.compress(bytes(A.MAX_ORIGINAL + 1))


class TestIntegrity(unittest.TestCase):
    def test_arc16_sha_mismatch_body(self):
        arc = bytearray(E.compress(b"hello world" * 200, B)[0])
        arc[-1] ^= 0x01
        with self.assertRaises(ArchiveError):
            E.decompress(bytes(arc))

    def test_arc16_sha_mismatch_digest(self):
        arc = bytearray(E.compress(b"hello", B)[0])
        arc[21] ^= 0x80
        with self.assertRaises(ArchiveError):
            E.decompress(bytes(arc))

    def test_unbuilt_codec_rejected(self):
        arc = A.pack(3, B, hashlib.sha256(b"abc").digest(), [(A.CODEC_LZW, b"\x00\x00")])
        with self.assertRaises(ArchiveError):
            E.decompress(arc)

    def test_every_prefix_rejected(self):
        arc = E.compress(bytes(range(256)) * 9, B)[0]
        for k in range(len(arc)):
            with self.assertRaises(ArchiveError, msg=f"prefix {k}"):
                E.decompress(arc[:k])

    def test_eng09_bit_flip_fuzz(self):
        data = b"BitWeave fuzz " * 60 + bytes(range(256))  # 1096 bytes, 2 blocks
        arc = E.compress(data, B)[0]
        self.assertLess(len(arc), 2048)
        for pos in range(len(arc)):
            for bit in range(8):
                bad = bytearray(arc)
                bad[pos] ^= 1 << bit
                try:
                    out = E.decompress(bytes(bad))
                except ArchiveError:
                    continue
                self.fail(f"flip at byte {pos} bit {bit} accepted (output equal: {out == data})")

    def test_n_flip_inconsistent_count(self):
        arc = bytearray(E.compress(bytes(1500), B)[0])
        struct.pack_into("<Q", arc, 9, 1 << 40)  # count no longer matches
        with self.assertRaises(ArchiveError):
            E.decompress(bytes(arc))


if __name__ == "__main__":
    unittest.main()
