"""LZW codec (BitWeave v1): fixed 12-bit codes, 4096-entry dictionary, freeze when full.

Body = 12-bit codes packed MSB-first, final byte zero-padded (0 or 4 pad bits).
No CLEAR or END codes; the block's original length tells the decoder when to stop.
"""

import struct

from bitweave.archive import ArchiveError
from bitweave.bitio import BitReader

CODE_WIDTH = 12
MAX_ENTRIES = 1 << CODE_WIDTH  # 4096
FIRST_NEW_CODE = 256


def encode_codes(data):
    """Return the list of LZW codes for non-empty data."""
    if not data:
        raise ValueError("empty block: empty files have no blocks")
    ext = {}                     # (prefix_code, next_byte) -> code; codes 0-255 are the bytes
    next_code = FIRST_NEW_CODE
    codes = []
    w = data[0]
    for c in data[1:]:
        key = (w, c)
        if key in ext:
            w = ext[key]
        else:
            codes.append(w)
            if next_code < MAX_ENTRIES:  # freeze once full
                ext[key] = next_code
                next_code += 1
            w = c
    codes.append(w)
    return codes


def encode(data):
    codes = encode_codes(data)
    # 12 bits = 3 hex digits. Pack each code as 16 bits ("0xyz" in hex) and drop the leading zeros.
    digits = bytearray(struct.pack(f">{len(codes)}H", *codes).hex(), "ascii")
    del digits[::4]
    if len(codes) % 2:
        digits += b"0"  # zero padding to a whole byte
    return bytes.fromhex(digits.decode())


def max_body_len(out_len):
    return (CODE_WIDTH * out_len + 7) // 8  # at most one code per output byte


def decode(body, out_len):
    if type(out_len) is not int or out_len < 1:
        raise ValueError("out_len must be a positive int")
    if not 2 <= len(body) <= max_body_len(out_len):
        raise ArchiveError(f"LZW body length {len(body)} impossible for {out_len} bytes")

    reader = BitReader(body, len(body) * 8)  # short stream -> ArchiveError on read
    table = [bytes([i]) for i in range(256)]

    first = reader.read(CODE_WIDTH)
    if first >= 256:
        raise ArchiveError(f"first LZW code {first} is not a single byte")
    prev = table[first]
    out = bytearray(prev)

    while len(out) < out_len:
        code = reader.read(CODE_WIDTH)
        if code < len(table):
            entry = table[code]
        elif code == len(table) and len(table) < MAX_ENTRIES:
            entry = prev + prev[:1]          # KwKwK: code being defined right now
        else:
            raise ArchiveError(f"LZW code {code} beyond next entry {len(table)}")
        if len(out) + len(entry) > out_len:
            raise ArchiveError("LZW output would exceed declared block length")
        out.extend(entry)
        if len(table) < MAX_ENTRIES:
            table.append(prev + entry[:1])
        prev = entry

    left = reader.bits_left()
    if left not in (0, 4):
        raise ArchiveError(f"{left} unexpected bits after LZW stream")
    if left == 4 and reader.read(4) != 0:
        raise ArchiveError("non-zero LZW padding bits")
    return bytes(out)
