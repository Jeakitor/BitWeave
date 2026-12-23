import random
import struct
import unittest

from bitweave import huffman as H
from bitweave.archive import ArchiveError
from bitweave.bitio import BitReader, BitWriter

ABRA = b"ABRACADABRA"


def body_parts(body):
    """Split a valid body into (bitmap, lengths, bit_count, payload)."""
    k = sum(bin(b).count("1") for b in body[:32])
    (bits,) = struct.unpack_from("<I", body, 32 + k)
    return bytearray(body[:32]), bytearray(body[32:32 + k]), bits, bytearray(body[36 + k:])


def build(bitmap, lengths, bits, payload):
    return bytes(bitmap) + bytes(lengths) + struct.pack("<I", bits) + bytes(payload)


def reference_decode(body, out_len):
    """The spec's bit-by-bit decoder: slow but simple. Returns None where decode() must reject."""
    try:
        symbols, lengths, bit_count, payload = H._parse_metadata(body)
        if len(payload) * 8 > bit_count and payload[-1] & ((1 << (len(payload) * 8 - bit_count)) - 1):
            return None
        tables = H._decode_tables(symbols, lengths)
        reader = BitReader(payload, bit_count)
        out = bytearray()
        while len(out) < out_len:
            code = 0
            for L in range(1, max(lengths) + 1):
                code = code << 1 | reader.read(1)
                sym = H._match(tables, code, L)
                if sym is not None:
                    out.append(sym)
                    break
            else:
                return None
        return bytes(out) if reader.bits_left() == 0 else None
    except ArchiveError:
        return None


class TestConstruction(unittest.TestCase):
    def test_huf06_worked_example(self):
        # freq A5 B2 R2 C1 D1 -> lengths A1 R2 B3 C4 D4
        lengths = H.code_lengths(ABRA)
        self.assertEqual(lengths, {65: 1, 82: 2, 66: 3, 67: 4, 68: 4})
        codes = H.canonical_codes(lengths)
        self.assertEqual(codes, {65: (0b0, 1), 82: (0b10, 2), 66: (0b110, 3),
                                 67: (0b1110, 4), 68: (0b1111, 4)})
        body = H.encode(ABRA)
        bitmap, lens, bits, payload = body_parts(body)
        self.assertEqual(bits, 23)
        # 0 110 10 0 1110 0 1111 0 110 10 0 + 1 pad bit
        self.assertEqual(bytes(payload), bytes([0b01101001, 0b11001111, 0b01101000]))
        self.assertEqual(bytes(lens), bytes([1, 3, 4, 4, 2]))  # ascending symbol: A B C D R
        self.assertEqual(bitmap[8], 0b01111000)  # symbols 65..68 -> byte 8, bits 1..4
        self.assertEqual(bitmap[10], 0b00100000)  # symbol 82 -> byte 10, bit 2
        self.assertEqual(len(body), 32 + 5 + 4 + 3)

    def test_huf05_tie_break_rule(self):
        # equal frequencies: (freq, min_symbol) pops a, b first -> c gets the short code
        self.assertEqual(H.code_lengths(b"abc"), {97: 2, 98: 2, 99: 1})
        self.assertEqual(H.code_lengths(b"cba"), {97: 2, 98: 2, 99: 1})

    def test_huf05_deterministic_output(self):
        data = bytes(range(256)) * 3 + b"xyz" * 50
        self.assertEqual(H.encode(data), H.encode(data))
        # same frequencies in a different order -> same metadata (lengths depend only on counts)
        self.assertEqual(H.encode(data)[:292], H.encode(bytes(reversed(data)))[:292])

    def test_canonical_codes_are_prefix_free(self):
        lengths = H.code_lengths(b"the quick brown fox jumps over the lazy dog" * 3)
        codes = [format(c, f"0{L}b") for c, L in H.canonical_codes(lengths).values()]
        for a in codes:
            for b in codes:
                self.assertTrue(a == b or not b.startswith(a))

    def test_huf07_max_length_fibonacci(self):
        fib = [1, 1]
        while len(fib) < 28:
            fib.append(fib[-1] + fib[-2])
        self.assertLessEqual(sum(fib), 1 << 20)  # fits in a maximum-size block
        lengths = H.lengths_from_frequencies(dict(enumerate(fib)))
        self.assertEqual(max(lengths.values()), 27)
        self.assertLessEqual(max(lengths.values()), H.MAX_CODE_LENGTH)

    def test_deep_code_round_trip(self):
        fib = [1, 1]
        while len(fib) < 20:
            fib.append(fib[-1] + fib[-2])
        data = b"".join(bytes([s]) * f for s, f in enumerate(fib))
        self.assertEqual(max(H.code_lengths(data).values()), 19)
        self.assertEqual(H.decode(H.encode(data), len(data)), data)


class TestRoundTrip(unittest.TestCase):
    def test_huf01_single_byte(self):
        body = H.encode(b"Z")
        self.assertEqual(body_parts(body)[1:3], (bytearray([1]), 1))
        self.assertEqual(H.decode(body, 1), b"Z")

    def test_huf02_repeated_symbol(self):
        body = H.encode(b"a" * 1000)
        self.assertEqual(body_parts(body)[2], 1000)
        self.assertEqual(len(body), 32 + 1 + 4 + 125)
        self.assertEqual(H.decode(body, 1000), b"a" * 1000)

    def test_huf03_all_256_values(self):
        data = bytes(range(256))
        body = H.encode(data)
        self.assertEqual(len(body), 292 + 256)  # 32 + 256 + 4 metadata, all codes 8 bits
        self.assertEqual(H.decode(body, 256), data)

    def test_huf04_text(self):
        data = b"It was the best of times, it was the worst of times. " * 40
        body = H.encode(data)
        self.assertLess(len(body), len(data))
        self.assertEqual(H.decode(body, len(data)), data)

    def test_worked_example_round_trip(self):
        self.assertEqual(H.decode(H.encode(ABRA), len(ABRA)), ABRA)

    def test_seeded_random_round_trips(self):
        rng = random.Random(3)
        for _ in range(100):
            alphabet = rng.randrange(1, 257)
            data = bytes(rng.randrange(alphabet) for _ in range(rng.randrange(1, 2000)))
            self.assertEqual(H.decode(H.encode(data), len(data)), data)

    def test_encode_matches_bitwriter(self):
        rng = random.Random(31)
        for n in [*range(1, 20), 1000]:  # every padding width
            for k in (1, 3, 256):
                data = bytes(rng.randrange(k) for _ in range(n))
                codes = H.canonical_codes(H.code_lengths(data))
                w = BitWriter()
                for b in data:
                    w.write(*codes[b])
                _, _, bits, payload = body_parts(H.encode(data))
                self.assertEqual((bits, bytes(payload)), (w.bit_count(), w.getvalue()))

    def test_programmer_errors(self):
        with self.assertRaises(ValueError):
            H.encode(b"")
        for bad in (0, -1, 1.0):
            with self.assertRaises(ValueError):
                H.decode(H.encode(b"a"), bad)


class TestRejection(unittest.TestCase):
    def setUp(self):
        self.body = H.encode(ABRA)
        self.parts = body_parts(self.body)

    def reject(self, body, out_len=len(ABRA)):
        with self.assertRaises(ArchiveError):
            H.decode(bytes(body), out_len)

    def test_huf10_too_short(self):
        for k in (0, 1, 35):
            self.reject(self.body[:k])

    def test_huf11_no_symbols(self):
        self.reject(bytes(32) + struct.pack("<I", 0))

    def test_huf12_lengths_truncated(self):
        self.reject(b"\xff" * 32 + bytes(10))  # claims 256 symbols, has 10 bytes

    def test_huf13_length_zero(self):
        bitmap, lens, bits, payload = self.parts
        lens[0] = 0
        self.reject(build(bitmap, lens, bits, payload))

    def test_huf14_length_33(self):
        bitmap, lens, bits, payload = self.parts
        lens[0] = 33
        self.reject(build(bitmap, lens, bits, payload))

    def test_huf15_single_symbol_wrong_length(self):
        bitmap, lens, bits, payload = body_parts(H.encode(b"aaaa"))
        lens[0] = 2
        self.reject(build(bitmap, lens, 8, b"\x00"), 4)

    def test_huf16_kraft_below_one(self):
        bitmap, lens, bits, payload = self.parts
        lens[0] = 2  # A: 1 -> 2 leaves an unused code
        self.reject(build(bitmap, lens, bits, payload))

    def test_huf17_kraft_above_one(self):
        bitmap, lens, bits, payload = self.parts
        lens[3] = 3  # D: 4 -> 3 makes codes collide
        self.reject(build(bitmap, lens, bits, payload))

    def test_huf18_bit_count_below_minimum(self):
        bitmap, lens, _, _ = self.parts
        self.reject(build(bitmap, lens, 10, b"\x00\x00"))  # 11 symbols need >= 11 bits

    def test_huf19_bit_count_above_maximum(self):
        bitmap, lens, _, _ = self.parts
        self.reject(build(bitmap, lens, 45, bytes(6)))  # 11 * 4 = 44 max

    def test_huf20_body_length_mismatch(self):
        self.reject(self.body + b"\x00")
        self.reject(self.body[:-1])

    def test_huf21_unused_bits(self):
        bitmap, lens, _, payload = self.parts
        self.reject(build(bitmap, lens, 31, payload + b"\x00"))

    def test_huf22_bits_exhausted(self):
        bitmap, lens, _, payload = self.parts
        self.reject(build(bitmap, lens, 22, payload))  # needs 23

    def test_huf23_nonzero_padding(self):
        bitmap, lens, bits, payload = self.parts
        payload[-1] |= 0x01
        self.reject(build(bitmap, lens, bits, payload))

    def test_single_symbol_rejects_one_bit(self):
        bitmap, lens, _, _ = body_parts(H.encode(b"aaaa"))
        self.reject(build(bitmap, lens, 4, b"\x10"), 4)  # code "1" is not assigned

    def test_huf24_range_check_lower_bound(self):
        # A=0, B=10, C=11: first_code[2] = 2. Code 0b01 at L=2 is below the range.
        # A one-sided check (code - first < count) would give offset -1 and return a symbol.
        tables = H._decode_tables([65, 66, 67], [1, 2, 2])
        self.assertIsNone(H._match(tables, 0b01, 2))
        self.assertEqual(H._match(tables, 0b10, 2), 66)
        self.assertEqual(H._match(tables, 0b11, 2), 67)
        self.assertIsNone(H._match(tables, 0b100, 2))

    def test_lookup_decoder_matches_reference(self):
        rng = random.Random(21)
        # code lengths 1, 2, ..., 31, 32, 32: every length the format allows
        lengths = {s: min(s + 1, 32) for s in range(33)}
        codes = H.canonical_codes(lengths)
        data = bytes(range(33)) + rng.randbytes(200).translate(bytes(i % 33 for i in range(256)))
        w = BitWriter()
        for b in data:
            w.write(*codes[b])
        deep = build(b"\xff\xff\xff\xff\x80" + bytes(27), bytes(lengths.values()),
                     w.bit_count(), w.getvalue())
        self.assertEqual(H.decode(deep, len(data)), data)

        cases = [(deep, len(data))]
        for k in (1, 2, 5, 40, 256):
            block = bytes(int(rng.random() ** 4 * k) for _ in range(300))  # skewed
            cases.append((H.encode(block), len(block)))
        accepted = rejected = 0
        for body, n in cases:
            self.assertEqual(H.decode(body, n), reference_decode(body, n))
            for _ in range(150):
                bad = bytearray(body)
                bad[rng.randrange(len(bad))] ^= 1 << rng.randrange(8)
                want = reference_decode(bytes(bad), n)
                try:
                    got = H.decode(bytes(bad), n)
                except ArchiveError:
                    got = None
                self.assertEqual(got, want)
                accepted += want is not None
                rejected += want is None
        self.assertGreater(min(accepted, rejected), 50)  # both outcomes are really exercised

    def test_bit_flip_fuzz_only_archive_error(self):
        body = H.encode(b"mississippi river banks")
        for pos in range(len(body)):
            for bit in range(8):
                bad = bytearray(body)
                bad[pos] ^= 1 << bit
                try:
                    out = H.decode(bytes(bad), 23)
                except ArchiveError:
                    continue
                self.assertEqual(len(out), 23)

    def test_random_garbage_only_archive_error(self):
        rng = random.Random(9)
        for _ in range(300):
            body = rng.randbytes(rng.randrange(0, 80))
            try:
                out = H.decode(body, rng.randrange(1, 50))
            except ArchiveError:
                continue
            self.assertIsInstance(out, bytes)


if __name__ == "__main__":
    unittest.main()
