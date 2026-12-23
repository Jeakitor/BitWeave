"""Bit-level writer and reader. Bits are packed MSB-first within each byte."""

from bitweave.archive import ArchiveError

MAX_WIDTH = 32


def _check_width(nbits):
    if type(nbits) is not int:
        raise TypeError("bit width must be an int")
    if not 1 <= nbits <= MAX_WIDTH:
        raise ValueError(f"bit width must be 1..{MAX_WIDTH}, got {nbits}")


class BitWriter:
    def __init__(self):
        self._buf = bytearray()  # completed bytes
        self._acc = 0            # pending bits not yet forming a full byte
        self._acc_bits = 0       # 0..7 between calls
        self._count = 0          # total meaningful bits written

    def write(self, value, nbits):
        _check_width(nbits)
        if type(value) is not int:
            raise TypeError("value must be an int")
        if not 0 <= value < (1 << nbits):
            raise ValueError(f"value {value} does not fit in {nbits} bits")
        self._acc = (self._acc << nbits) | value
        self._acc_bits += nbits
        self._count += nbits
        while self._acc_bits >= 8:
            self._acc_bits -= 8
            self._buf.append((self._acc >> self._acc_bits) & 0xFF)
        self._acc &= (1 << self._acc_bits) - 1

    def bit_count(self):
        return self._count

    def getvalue(self):
        if self._acc_bits == 0:
            return bytes(self._buf)
        # shift pending bits to the top of the final byte; low bits become zero padding
        return bytes(self._buf) + bytes([self._acc << (8 - self._acc_bits)])


class BitReader:
    def __init__(self, data, nbits):
        if not isinstance(data, (bytes, bytearray)):
            raise TypeError("data must be bytes or bytearray")
        if type(nbits) is not int:
            raise TypeError("nbits must be an int")
        if nbits < 0:
            raise ValueError("nbits must be >= 0")
        # nbits usually comes from archive data, so a mismatch is a malformed archive
        if len(data) != (nbits + 7) // 8:
            raise ArchiveError(
                f"{len(data)} bytes cannot hold exactly {nbits} meaningful bits")
        self._data = bytes(data)
        self._nbits = nbits
        self._pos = 0

    def read(self, nbits):
        _check_width(nbits)
        end = self._pos + nbits
        if end > self._nbits:
            raise ArchiveError(
                f"read of {nbits} bits overruns boundary ({self.bits_left()} left)")
        first, last = self._pos >> 3, (end + 7) >> 3
        chunk = int.from_bytes(self._data[first:last], "big")
        value = (chunk >> (last * 8 - end)) & ((1 << nbits) - 1)
        self._pos = end
        return value

    def bits_used(self):
        return self._pos

    def bits_left(self):
        return self._nbits - self._pos
