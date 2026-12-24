import random
import unittest

from bitweave import huffman as H
from bitweave import lz77 as Z
from bitweave.archive import ArchiveError


def build(lit_lengths, dist_lengths, bits):
    """Body from {symbol: code length} tables and a string of payload bits."""
    return (H.write_code(lit_lengths, Z.LITERAL_ALPHABET)
            + H.write_code(dist_lengths, Z.DISTANCE_ALPHABET) + H.pack_text(bits))


def expand(tokens):
    out = bytearray()
    for t in tokens:
        if type(t) is int:
            out.append(t)
        else:
            for _ in range(t[0]):
                out.append(out[-t[1]])
    return bytes(out)


# "abcdabcdabcd" = a b c d + match(length 8, distance 4), worked out by hand:
# symbols a b c d 259 (8 - 4 = 4 has 3 bits, extra 00); distance symbol 3 (4 has 3 bits, extra 00)
LIT = {97: 3, 98: 3, 99: 2, 100: 2, 259: 2}  # c=00 d=01 259=10 a=110 b=111
DIST = {3: 1}                                # 3=0
WORKED_BITS = "110" "111" "00" "01" "10" "00" "0" "00"


class TestRoundTrip(unittest.TestCase):
    def check(self, data):
        self.assertEqual(expand(Z.find_tokens(data)), data)
        body = Z.encode(data)
        self.assertEqual(Z.decode(body, len(data)), data)
        self.assertLessEqual(len(body), 4 * len(data) + 326)
        return body

    def test_z01_worked_example(self):
        data = b"abcdabcdabcd"
        self.assertEqual(Z.find_tokens(data), [97, 98, 99, 100, (8, 4)])
        self.assertEqual(self.check(data), build(LIT, DIST, WORKED_BITS))

    def test_z02_small_and_match_limits(self):
        for n in (1, 2, 3, 4, 5, 6, 258, 259, 260, 261, 262, 263, 264, 265, 520, 5000):
            for data in (b"a" * n, (b"abcde" * n)[:n]):
                self.check(data)
        self.assertEqual([t if type(t) is int else t[0] for t in Z.find_tokens(b"a" * 264)],
                         [97, 259, 4])

    def test_z03_every_match_length(self):
        for length in range(4, 260):
            piece = random.Random(length).randbytes(length)
            data = piece + b"--" + piece + b"!"
            self.assertIn((length, length + 2), Z.find_tokens(data))
            self.check(data)

    def test_z04_varied_data(self):
        rng = random.Random(8)
        self.check(rng.randbytes(20000))
        self.check(bytes(range(256)) * 20)
        self.check(b"".join(b"line %d of the text\n" % (i * i) for i in range(2000)))
        for _ in range(150):
            k = rng.choice((1, 2, 3, 20, 256))
            self.check(bytes(rng.randrange(k) for _ in range(rng.randrange(1, 800))))

    def test_z06_waits_for_a_better_match(self):
        # at "a" only "abcd" repeats, but starting one byte later "bcdefgh" does
        data = b"abcd--bcdefgh--abcdefgh"
        self.assertEqual(Z.find_tokens(data)[-2:], [97, (7, 10)])
        self.check(data)
        # one byte longer, but much further back: the near match is cheaper
        data = b"wxyzQ" + random.Random(1).randbytes(5000) + b"wxyz..wxyzQ"
        self.assertIn((4, 6), Z.find_tokens(data))
        self.check(data)

    def test_z05_longest_codes_and_distances(self):
        # Literal codes of every length 1..32 and distance codes up to 19 bits, all length symbols.
        # The widest match here needs 32 + 7 + 19 + 19 bits.
        order = [97, 256, 257, 258, 259, 260, 261, 262, 263, *range(1, 24), 264]
        lit = {s: min(i + 1, 32) for i, s in enumerate(order)}
        dist = {b: min(b, 19) for b in range(1, 21)}
        lit_text, dist_text = H.code_text(lit), H.code_text(dist)
        rng = random.Random(4)
        out, bits = bytearray(), []

        def literal(b):
            out.append(b)
            bits.append(lit_text[b])

        def match(length, distance):
            e = length - 4
            bits.append(lit_text[256 + e.bit_length()] + f"{e:b}"[1:]
                        + dist_text[distance.bit_length()] + f"{distance:b}"[1:])
            for _ in range(length):
                out.append(out[-distance])

        for s in order:
            if s < 256:
                literal(s)
        while len(out) < 600000:
            match(rng.randrange(4, 260), rng.randrange(1, min(len(out), 1 << rng.randrange(1, 21)) + 1))
            literal(rng.randrange(1, 24))
        match(259, 599999)
        match(131, 524288)
        self.assertEqual(Z.decode(build(lit, dist, "".join(bits)), len(out)), bytes(out))

    def test_largest_block_and_distance(self):
        piece = random.Random(6).randbytes(300)
        data = piece + bytes((1 << 20) - 600) + piece
        self.assertEqual(Z.find_tokens(data)[-2:][0], (259, (1 << 20) - 300))
        self.check(data)
        with self.assertRaisesRegex(ValueError, "at most"):
            Z.encode(data + b"x")  # its distances might not fit the format

    def test_programmer_errors(self):
        with self.assertRaises(ValueError):
            Z.encode(b"")
        for bad in (0, -1, 1.0, True):
            with self.assertRaises(ValueError):
                Z.decode(Z.encode(b"abc"), bad)


class TestReject(unittest.TestCase):
    def reject(self, body, out_len=12, message=""):
        with self.assertRaisesRegex(ArchiveError, message):
            Z.decode(body, out_len)

    def test_z10_distance_before_block(self):
        self.reject(build(LIT, DIST, "110" "111" "00" "10" "00" "0" "00"), 11, "before its block")
        self.assertEqual(Z.decode(build(LIT, DIST, WORKED_BITS), 12), b"abcdabcdabcd")

    def test_z11_match_passes_block_end(self):
        self.reject(build(LIT, DIST, WORKED_BITS), 11, "exceed")

    def test_z12_length_and_distance_tables_must_agree(self):
        self.reject(build(LIT, {}, WORKED_BITS), message="belong together")
        self.reject(build({97: 1, 98: 1}, DIST, "01" * 6), message="belong together")

    def test_z13_symbols_outside_the_alphabets(self):
        good = build(LIT, DIST, WORKED_BITS)
        for bit in range(265, 272):  # unused bits of the literal bitmap
            bad = bytearray(good)
            bad[bit >> 3] |= 0x80 >> (bit & 7)
            self.reject(bytes(bad), message="unused")
        for bit in range(21, 24):    # unused bits of the distance bitmap
            bad = bytearray(good)
            bad[34 + len(LIT) + (bit >> 3)] |= 0x80 >> (bit & 7)
            self.reject(bytes(bad), message="unused")
        self.reject(build(LIT, {0: 1}, WORKED_BITS), message="distance symbol")

    def test_z14_incomplete_codes(self):
        self.reject(build({**LIT, 97: 4}, DIST, WORKED_BITS), message="Kraft")
        self.reject(build(LIT, {3: 1, 4: 2}, WORKED_BITS), message="Kraft")
        self.reject(build(LIT, {3: 2}, WORKED_BITS), message="length 1")
        self.reject(build({}, {}, ""), message="no symbols")

    def test_z15_bit_count_and_padding(self):
        self.reject(build(LIT, DIST, WORKED_BITS + "0"), message="declared")
        self.reject(build(LIT, DIST, WORKED_BITS[:-1]), message="declared")
        bad = bytearray(build(LIT, DIST, WORKED_BITS))
        bad[-1] |= 1
        self.reject(bytes(bad), message="padding")

    def test_z16_unassigned_distance_code(self):
        bits = list(WORKED_BITS)
        bits[-3] = "1"  # the only distance code is 0
        self.reject(build(LIT, DIST, "".join(bits)), message="invalid")

    def test_z17_every_prefix(self):
        data = b"the cat sat on the mat, the cat sat on the hat. " * 3
        body = Z.encode(data)
        for k in range(len(body)):
            self.reject(body[:k], len(data))
        self.reject(body + b"\x00", len(data))

    def test_z18_damage_never_escapes(self):
        rng = random.Random(12)
        data = b"the cat sat on the mat, the cat sat on the hat. " * 3 + bytes(50)
        body = Z.encode(data)
        cases = []
        for pos in range(len(body)):
            for bit in range(8):
                bad = bytearray(body)
                bad[pos] ^= 1 << bit
                cases.append((bytes(bad), len(data)))
        cases += [(rng.randbytes(rng.randrange(0, 90)), rng.randrange(1, 60)) for _ in range(500)]
        for bad, n in cases:
            try:
                out = Z.decode(bad, n)
            except ArchiveError:
                continue
            self.assertEqual(len(out), n)


if __name__ == "__main__":
    unittest.main()
