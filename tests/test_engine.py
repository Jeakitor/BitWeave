import hashlib
import random
import struct
import unittest

from bitweave import archive as A
from bitweave import engine as E
from bitweave import huffman, lz77, lzw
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


def one_block_per_codec():
    """Four blocks built so that Huffman, LZ77, raw and LZW each win one."""
    rng = random.Random(3)
    skewed = bytes(rng.choices(b"abcd", k=B))  # few symbols, no long repeats
    repeated = b"BitWeave " * 113 + b"BitWeav"
    return skewed + repeated + rng.randbytes(B) + bytes(40)  # LZW has no tables: good when short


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
                self.assertLessEqual(len(arc), s2_bound(n, B))
                raw_arc, _ = E.compress(bytes(n), B, force=A.CODEC_RAW)
                self.assertEqual(len(raw_arc), s2_bound(n, B))  # raw hits the bound exactly

    def test_default_block_size(self):
        data = bytes(300000)
        arc, infos = E.compress(data)
        self.assertEqual([i.orig_len for i in infos], [262144, 300000 - 262144])
        self.assertEqual(E.decompress(arc), data)

    def test_eng05_block_info(self):
        cases = [(n, d, every) for n, d in sample_inputs().items() for every in (False, True)]
        for name, data, every in cases:
            with self.subTest(name, all_codecs=every):
                arc, infos = E.compress(data, B, all_codecs=every)
                stored = A.unpack(arc)[1]
                for i, (info, (codec, body)) in enumerate(zip(infos, stored, strict=True)):
                    block = data[i * B:(i + 1) * B]
                    want = {A.CODEC_RAW: len(block),
                            A.CODEC_HUFFMAN: len(huffman.encode(block)),
                            A.CODEC_LZW: len(lzw.encode(block)),
                            A.CODEC_LZ77: len(lz77.encode(block))}
                    if not every:
                        want = {c: want[c] for c in (A.CODEC_RAW, A.CODEC_LZ77)}
                    self.assertEqual(info.orig_len, len(block))
                    self.assertEqual(info.sizes, want)
                    # smallest size, then lowest codec id (raw, Huffman, LZW, LZ77)
                    self.assertEqual(info.codec, min(want, key=lambda c: (want[c], c)))
                    self.assertEqual((codec, len(body)), (info.codec, want[info.codec]))

    def test_eng03_adaptive_never_larger_than_forced(self):
        inputs = dict(sample_inputs(), four=one_block_per_codec())
        for name, data in inputs.items():
            adaptive = len(E.compress(data, B, all_codecs=True)[0])
            default = len(E.compress(data, B)[0])
            self.assertLessEqual(adaptive, default)
            for codec in A.VALID_CODECS:
                with self.subTest(name, codec=codec):
                    arc, infos = E.compress(data, B, force=codec)
                    self.assertLessEqual(adaptive, len(arc))
                    if codec in E.DEFAULT_CODECS:
                        self.assertLessEqual(default, len(arc))
                    self.assertEqual(E.decompress(arc), data)
                    for info in infos:
                        self.assertEqual(info.codec, codec)
                        self.assertEqual(list(info.sizes), [codec])

    def test_eng06_ties(self):
        raw_lzw = E.compress(bytes(3), all_codecs=True)[1][0]
        self.assertEqual(raw_lzw.sizes[A.CODEC_RAW], raw_lzw.sizes[A.CODEC_LZW])
        self.assertEqual(raw_lzw.codec, A.CODEC_RAW)

        data = b"dadabdbcaddaabcdbcaaacccdbbbdbbbcbacccaaabdddbcdbbcbbbdcaacaca"
        huf_lzw = E.compress(data, all_codecs=True)[1][0]
        self.assertEqual(huf_lzw.sizes[A.CODEC_HUFFMAN], huf_lzw.sizes[A.CODEC_LZW])
        self.assertLess(huf_lzw.sizes[A.CODEC_HUFFMAN], len(data))
        self.assertEqual(huf_lzw.codec, A.CODEC_HUFFMAN)

    def test_eng07_codec_varies_per_block(self):
        data = one_block_per_codec()
        arc, infos = E.compress(data, B, all_codecs=True)
        self.assertEqual([i.codec for i in infos],
                         [A.CODEC_HUFFMAN, A.CODEC_LZ77, A.CODEC_RAW, A.CODEC_LZW])
        self.assertEqual(E.decompress(arc), data)
        arc, infos = E.compress(data, B)  # default: raw and LZ77 only
        self.assertEqual([i.codec for i in infos],
                         [A.CODEC_LZ77, A.CODEC_LZ77, A.CODEC_RAW, A.CODEC_RAW])
        self.assertEqual(E.decompress(arc), data)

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

    def test_unknown_force(self):
        for f in (4, -1, True, 1.0, "lzw"):
            with self.assertRaises(ValueError, msg=repr(f)):
                E.compress(b"x", B, force=f)

    def test_bad_type(self):
        with self.assertRaises(TypeError):
            E.compress("text", B)

    def test_size_limit(self):
        with self.assertRaises(SizeLimitError):
            E.compress(bytes(A.MAX_ORIGINAL + 1))


class TestIntegrity(unittest.TestCase):
    def test_arc16_sha_mismatch_body(self):
        # raw body: only the digest check can notice the change
        arc = bytearray(E.compress(b"hello world" * 200, B, force=A.CODEC_RAW)[0])
        arc[-1] ^= 0x01
        with self.assertRaisesRegex(ArchiveError, "SHA-256"):
            E.decompress(bytes(arc))

    def test_arc16_sha_mismatch_digest(self):
        arc = bytearray(E.compress(b"hello", B)[0])
        arc[21] ^= 0x80
        with self.assertRaises(ArchiveError):
            E.decompress(bytes(arc))

    def test_malformed_codec_body_rejected(self):
        for codec in (A.CODEC_HUFFMAN, A.CODEC_LZW, A.CODEC_LZ77):
            arc = A.pack(3, B, hashlib.sha256(b"abc").digest(), [(codec, b"\x00\x00")])
            with self.assertRaises(ArchiveError):
                E.decompress(arc)

    def test_every_prefix_rejected(self):
        arc = E.compress(bytes(range(256)) * 9, B)[0]
        for k in range(len(arc)):
            with self.assertRaises(ArchiveError, msg=f"prefix {k}"):
                E.decompress(arc[:k])

    def test_eng09_bit_flip_fuzz(self):
        data = one_block_per_codec()  # flips reach the bodies of all four codecs
        arc = E.compress(data, B, all_codecs=True)[0]
        self.assertLess(len(arc), 2048)
        for pos in range(len(arc)):
            for bit in range(8):
                bad = bytearray(arc)
                bad[pos] ^= 1 << bit
                try:
                    out = E.decompress(bytes(bad))
                except ArchiveError:
                    continue
                self.assertEqual(out, data, f"flip at byte {pos} bit {bit} gave other content")

    def test_n_flip_inconsistent_count(self):
        arc = bytearray(E.compress(bytes(1500), B)[0])
        struct.pack_into("<Q", arc, 9, 1 << 40)  # count no longer matches
        with self.assertRaises(ArchiveError):
            E.decompress(bytes(arc))


if __name__ == "__main__":
    unittest.main()
