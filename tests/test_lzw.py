import random
import unittest

from bitweave import lzw as L
from bitweave.archive import ArchiveError
from bitweave.bitio import BitWriter


def pack(codes):
    w = BitWriter()
    for c in codes:
        w.write(c, 12)
    return w.getvalue()


class TestEncode(unittest.TestCase):
    def test_worked_example_ababab(self):
        # A=65 B=66. Adds: 256=AB, 257=BA, 258=ABA. Code 258 is emitted before
        # the decoder has defined it -> KwKwK case on decode.
        self.assertEqual(L.encode_codes(b"ABABABA"), [65, 66, 256, 258])
        # 041 042 100 102 (hex, 12 bits each) -> 48 bits, no padding
        self.assertEqual(L.encode(b"ABABABA"), bytes.fromhex("041042100102"))
        self.assertEqual(L.decode(bytes.fromhex("041042100102"), 7), b"ABABABA")

    def test_lzw01_one_byte(self):
        body = L.encode(b"A")
        self.assertEqual(body, b"\x04\x10")  # 0x041 + 4 zero pad bits
        self.assertEqual(L.decode(body, 1), b"A")

    def test_lzw02_kwkwk_round_trip(self):
        self.assertEqual(L.decode(L.encode(b"ABABABA"), 7), b"ABABABA")

    def test_lzw03_repeated_byte(self):
        data = b"a" * 10000
        codes = L.encode_codes(data)
        # each phrase is one longer than the last: 1+2+...+k >= 10000
        self.assertEqual(len(codes), 141)
        self.assertEqual(L.decode(L.encode(data), len(data)), data)

    def test_lzw04_dictionary_exhaustion(self):
        data = random.Random(4).randbytes(65536)
        codes = L.encode_codes(data)
        # each emit except the last adds one entry until full: > 3840 emits => all slots filled
        self.assertGreater(len(codes) - 1, L.MAX_ENTRIES - 256)
        # late entries are used, none beyond 4095 (the very last entry need not be emitted)
        self.assertTrue(4000 <= max(codes) <= L.MAX_ENTRIES - 1)
        self.assertEqual(L.decode(L.encode(data), len(data)), data)

    def test_lzw05_freeze_after_full(self):
        rng = random.Random(5)
        noise = rng.randbytes(8000)               # fills the dictionary
        text = b"the frozen dictionary still matches phrases. " * 300
        data = noise + text
        codes = L.encode_codes(data)
        self.assertLessEqual(max(codes), 4095)
        # codes emitted after the fill still reuse multi-byte entries
        self.assertTrue(any(c >= 256 for c in codes[4000:]))
        self.assertEqual(L.decode(L.encode(data), len(data)), data)

    def test_lzw06_padding_by_code_count(self):
        self.assertEqual(len(L.encode_codes(b"AB")), 2)
        self.assertEqual(len(L.encode(b"AB")), 3)        # 24 bits, 0 pad
        self.assertEqual(len(L.encode_codes(b"ABC")), 3)
        body = L.encode(b"ABC")
        self.assertEqual(len(body), 5)                    # 36 bits, 4 pad
        self.assertEqual(body[-1] & 0x0F, 0)

    def test_all_byte_values_and_text(self):
        for data in (bytes(range(256)) * 4,
                     b"It was the best of times, it was the worst of times. " * 40):
            self.assertEqual(L.decode(L.encode(data), len(data)), data)

    def test_seeded_random_round_trips(self):
        rng = random.Random(6)
        for _ in range(100):
            alphabet = rng.randrange(1, 257)
            data = bytes(rng.randrange(alphabet) for _ in range(rng.randrange(1, 3000)))
            self.assertEqual(L.decode(L.encode(data), len(data)), data)

    def test_encode_matches_bitwriter(self):
        rng = random.Random(31)
        for n in (1, 2, 3, 4, 255, 1024, 9000):  # odd and even code counts
            for data in (rng.randbytes(n), bytes(n)):
                self.assertEqual(L.encode(data), pack(L.encode_codes(data)))

    def test_programmer_errors(self):
        with self.assertRaises(ValueError):
            L.encode(b"")
        for bad in (0, -1, 2.0):
            with self.assertRaises(ValueError):
                L.decode(b"\x04\x10", bad)


class TestReject(unittest.TestCase):
    def reject(self, body, out_len):
        with self.assertRaises(ArchiveError):
            L.decode(body, out_len)

    def test_lzw10_body_too_short(self):
        self.reject(b"", 1)
        self.reject(b"\x04", 1)

    def test_lzw11_body_too_long(self):
        self.reject(b"\x04\x10\x00", 1)            # max ceil(12/8) = 2
        self.reject(L.encode(b"AB") + b"\x00", 2)  # max 3

    def test_lzw12_first_code_not_byte(self):
        self.reject(pack([256]), 1)
        self.reject(pack([4095]), 1)

    def test_lzw13_code_beyond_next_entry(self):
        self.reject(pack([65, 257]), 3)   # next entry is 256
        self.reject(pack([65, 300]), 3)

    def test_lzw14_overshoot(self):
        # A, B, AB -> 4 bytes but only 3 declared
        self.reject(pack([65, 66, 256]), 3)

    def test_lzw15_premature_end(self):
        self.reject(L.encode(b"ABABABA"), 8)

    def test_lzw16_extra_full_code(self):
        # A, AA (KwKwK), A -> "AAAA"; a fourth code remains after 4 bytes
        self.assertEqual(L.decode(pack([65, 256, 65]), 4), b"AAAA")
        self.reject(pack([65, 256, 65, 65]), 4)

    def test_lzw17_nonzero_padding(self):
        self.reject(b"\x04\x11", 1)
        body = bytearray(L.encode(b"ABC"))
        body[-1] |= 0x08
        self.reject(bytes(body), 3)

    def test_bit_flip_fuzz_only_archive_error(self):
        data = b"TOBEORNOTTOBEORTOBEORNOT"
        body = L.encode(data)
        for pos in range(len(body)):
            for bit in range(8):
                bad = bytearray(body)
                bad[pos] ^= 1 << bit
                try:
                    out = L.decode(bytes(bad), len(data))
                except ArchiveError:
                    continue
                self.assertEqual(len(out), len(data))

    def test_random_garbage_only_archive_error(self):
        rng = random.Random(10)
        for _ in range(500):
            body = rng.randbytes(rng.randrange(0, 40))
            try:
                out = L.decode(body, rng.randrange(1, 60))
            except ArchiveError:
                continue
            self.assertIsInstance(out, bytes)


if __name__ == "__main__":
    unittest.main()
