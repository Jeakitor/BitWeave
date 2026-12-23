import random
import unittest

from bitweave.archive import ArchiveError
from bitweave.bitio import BitReader, BitWriter


class TestBitWriter(unittest.TestCase):
    def test_bio01_round_trip_all_widths(self):
        rng = random.Random(1)
        items = [(rng.randrange(1 << w), w) for w in range(1, 33) for _ in range(20)]
        items += [(0, w) for w in range(1, 33)] + [((1 << w) - 1, w) for w in range(1, 33)]
        rng.shuffle(items)
        w = BitWriter()
        for value, width in items:
            w.write(value, width)
        r = BitReader(w.getvalue(), w.bit_count())
        for value, width in items:
            self.assertEqual(r.read(width), value)
        self.assertEqual(r.bits_left(), 0)

    def test_bio02_msb_first(self):
        w = BitWriter()
        w.write(1, 1)
        w.write(0, 7)
        self.assertEqual(w.getvalue(), b"\x80")

    def test_bio02_worked_example(self):
        w = BitWriter()
        w.write(0b101, 3)
        w.write(0b11110000_1111, 12)  # crosses a byte boundary
        # bits: 101 11110000 1111 + 0 pad -> 10111110 00011110
        self.assertEqual(w.getvalue(), bytes([0b10111110, 0b00011110]))
        self.assertEqual(w.bit_count(), 15)

    def test_bio03_zero_padding(self):
        w = BitWriter()
        w.write(0b111, 3)
        self.assertEqual(w.getvalue(), bytes([0b11100000]))

    def test_bio03_no_padding_when_byte_aligned(self):
        w = BitWriter()
        w.write(0xABC, 12)
        w.write(0xD, 4)
        self.assertEqual(w.getvalue(), b"\xab\xcd")

    def test_empty_writer(self):
        w = BitWriter()
        self.assertEqual(w.getvalue(), b"")
        self.assertEqual(w.bit_count(), 0)

    def test_bio04_bit_count(self):
        w = BitWriter()
        for width in (1, 7, 12, 32, 3):
            w.write(0, width)
        self.assertEqual(w.bit_count(), 55)
        self.assertEqual(len(w.getvalue()), 7)

    def test_bio07_rejects_value_too_large(self):
        w = BitWriter()
        with self.assertRaises(ValueError):
            w.write(8, 3)
        with self.assertRaises(ValueError):
            w.write(1 << 32, 32)

    def test_bio07_rejects_negative_value(self):
        with self.assertRaises(ValueError):
            BitWriter().write(-1, 8)

    def test_bio07_rejects_non_int_value(self):
        with self.assertRaises(TypeError):
            BitWriter().write(1.0, 8)

    def test_bio08_rejects_bad_width(self):
        w = BitWriter()
        for bad in (0, 33, -1):
            with self.assertRaises(ValueError):
                w.write(0, bad)
        with self.assertRaises(TypeError):
            w.write(0, 8.0)

    def test_failed_write_changes_nothing(self):
        w = BitWriter()
        w.write(0b1, 1)
        with self.assertRaises(ValueError):
            w.write(4, 2)
        self.assertEqual(w.bit_count(), 1)
        self.assertEqual(w.getvalue(), b"\x80")


class TestBitReader(unittest.TestCase):
    def test_bio05_read_past_boundary(self):
        r = BitReader(b"\xff", 5)
        r.read(4)
        with self.assertRaises(ArchiveError):
            r.read(2)  # padding bits are not readable

    def test_bio05_read_from_empty(self):
        with self.assertRaises(ArchiveError):
            BitReader(b"", 0).read(1)

    def test_bio05_failed_read_keeps_position(self):
        r = BitReader(b"\xff", 3)
        with self.assertRaises(ArchiveError):
            r.read(4)
        self.assertEqual(r.bits_used(), 0)
        self.assertEqual(r.read(3), 0b111)

    def test_bio06_bits_used_and_left(self):
        r = BitReader(b"\x00\x00\x00", 20)
        self.assertEqual((r.bits_used(), r.bits_left()), (0, 20))
        r.read(3)
        r.read(12)
        self.assertEqual((r.bits_used(), r.bits_left()), (15, 5))

    def test_bio09_rejects_length_mismatch(self):
        for data, nbits in ((b"\x00", 9), (b"\x00\x00", 8), (b"\x00", 0), (b"", 1)):
            with self.subTest(len=len(data), nbits=nbits):
                with self.assertRaises(ArchiveError):
                    BitReader(data, nbits)

    def test_bio09_rejects_bad_constructor_types(self):
        with self.assertRaises(TypeError):
            BitReader("ab", 16)
        with self.assertRaises(TypeError):
            BitReader(b"\x00", 8.0)
        with self.assertRaises(ValueError):
            BitReader(b"", -1)

    def test_bio09_accepts_bytearray(self):
        self.assertEqual(BitReader(bytearray(b"\xa0"), 3).read(3), 0b101)

    def test_bio10_rejects_bad_read_width(self):
        r = BitReader(b"\x00" * 8, 64)
        for bad in (0, 33):
            with self.assertRaises(ValueError):
                r.read(bad)

    def test_read_32_bits_unaligned(self):
        w = BitWriter()
        w.write(1, 3)
        w.write(0xDEADBEEF, 32)
        r = BitReader(w.getvalue(), w.bit_count())
        self.assertEqual(r.read(3), 1)
        self.assertEqual(r.read(32), 0xDEADBEEF)


if __name__ == "__main__":
    unittest.main()
