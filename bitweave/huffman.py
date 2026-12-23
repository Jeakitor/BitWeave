"""Canonical Huffman codec (BitWeave v1).

Body layout: bitmap[32] | lengths[k] | payload_bit_count u32 LE | payload
- bitmap: symbol s present <=> byte s >> 3 has mask 0x80 >> (s & 7)
- lengths: one byte per present symbol, ascending symbol order
- payload: canonical codes, MSB-first, zero-padded to a whole byte
"""

import heapq
import struct
from collections import Counter
from itertools import chain, repeat

from bitweave.archive import ArchiveError

ALPHABET = 256
COUNT_SIZE = 4
MAX_CODE_LENGTH = 32
LOOKUP_BITS = 11  # codes up to this length are decoded with one table lookup


# ---------- code construction ----------

def lengths_from_frequencies(freq):
    """Return {symbol: code length} for {symbol: frequency > 0}, via a Huffman tree."""
    if not freq:
        raise ValueError("no symbols")
    if len(freq) == 1:
        return {next(iter(freq)): 1}  # single symbol still needs a 1-bit code
    # Tree node: a leaf is an int symbol, an internal node is a (left, right) tuple.
    # min_symbol is unique per subtree, so ties never fall through to comparing nodes.
    heap = [(f, s, s) for s, f in freq.items()]
    heapq.heapify(heap)
    while len(heap) > 1:
        f1, t1, a = heapq.heappop(heap)
        f2, t2, b = heapq.heappop(heap)
        heapq.heappush(heap, (f1 + f2, min(t1, t2), (a, b)))
    root = heap[0][2]

    lengths = {}
    stack = [(root, 0)]
    while stack:
        node, depth = stack.pop()
        if isinstance(node, tuple):
            stack.append((node[0], depth + 1))
            stack.append((node[1], depth + 1))
        else:
            lengths[node] = depth
    if max(lengths.values()) > MAX_CODE_LENGTH:
        raise ValueError("code length exceeds 32 bits")  # impossible for blocks <= 1 MiB
    return lengths


def code_lengths(data):
    return lengths_from_frequencies(Counter(data))


def canonical_codes(lengths):
    """Return {symbol: (code, length)}; codes assigned in (length, symbol) order."""
    codes = {}
    code = 0
    prev_len = None
    for s in sorted(lengths, key=lambda s: (lengths[s], s)):
        if prev_len is not None:
            code = (code + 1) << (lengths[s] - prev_len)
        codes[s] = (code, lengths[s])
        prev_len = lengths[s]
    return codes


# ---------- encoding ----------
# write_code, code_text and pack_text are shared with the LZ77 codec.

def write_code(lengths, alphabet):
    """Bitmap of present symbols, then one length byte per present symbol."""
    bitmap = bytearray((alphabet + 7) // 8)
    for s in lengths:
        bitmap[s >> 3] |= 0x80 >> (s & 7)
    return bytes(bitmap) + bytes(lengths[s] for s in sorted(lengths))


def code_text(lengths):
    """{symbol: canonical code as a string of 0s and 1s}"""
    return {s: format(code, f"0{L}b") for s, (code, L) in canonical_codes(lengths).items()}


def pack_text(bits):
    """Bit count, then the bits. Joining codes as text and converting once is about 5x faster
    than one BitWriter call per symbol."""
    pad = -len(bits) % 8
    payload = (int(bits or "0", 2) << pad).to_bytes((len(bits) + pad) // 8, "big")
    return struct.pack("<I", len(bits)) + payload


def encode(data):
    if not data:
        raise ValueError("empty block: empty files have no blocks")
    lengths = code_lengths(data)
    text = code_text(lengths)
    return write_code(lengths, ALPHABET) + pack_text("".join(map(text.__getitem__, data)))


# ---------- decoding ----------
# read_code, read_payload, payload_words, make_decoder and long_code are shared with LZ77.

def read_code(body, pos, alphabet):
    """Read and validate what write_code wrote; return (symbols, lengths, next position).
    An empty code is returned as two empty lists: the caller decides if that is allowed."""
    size = (alphabet + 7) // 8
    bitmap = body[pos:pos + size]
    if len(bitmap) < size:
        raise ArchiveError("body too short for its symbol bitmap")
    symbols = [s for s in range(size * 8) if bitmap[s >> 3] & (0x80 >> (s & 7))]
    if symbols and symbols[-1] >= alphabet:
        raise ArchiveError("unused symbol bitmap bits are set")
    pos += size
    k = len(symbols)
    lengths = list(body[pos:pos + k])
    if len(lengths) < k:
        raise ArchiveError("body too short for its code lengths")
    if any(not 1 <= L <= MAX_CODE_LENGTH for L in lengths):
        raise ArchiveError("Huffman code length outside 1..32")
    if k == 1:
        if lengths[0] != 1:
            raise ArchiveError("single-symbol code must have length 1")
    elif k and sum(1 << (MAX_CODE_LENGTH - L) for L in lengths) != 1 << MAX_CODE_LENGTH:
        raise ArchiveError("Huffman code lengths are not a complete prefix code (Kraft sum != 1)")
    return symbols, lengths, pos + k


def read_payload(body, pos):
    """Read what pack_text wrote; return (bit count, payload)."""
    if len(body) < pos + COUNT_SIZE:
        raise ArchiveError("body too short for its payload bit count")
    (bit_count,) = struct.unpack_from("<I", body, pos)
    payload = body[pos + COUNT_SIZE:]
    if len(payload) != (bit_count + 7) // 8:
        raise ArchiveError("body length does not match payload bit count")
    pad = len(payload) * 8 - bit_count
    if pad and payload[-1] & ((1 << pad) - 1):
        raise ArchiveError("non-zero padding bits")
    return bit_count, payload


def payload_words(payload):
    """The payload as 64-bit big-endian words, then zeros without end."""
    padded = payload + bytes(-len(payload) % 8)
    return chain(struct.unpack(f">{len(padded) // 8}Q", padded), repeat(0))


def _parse_metadata(body):
    """Validate metadata; return (symbols, lengths, bit_count, payload). Raises ArchiveError."""
    symbols, lengths, pos = read_code(body, 0, ALPHABET)
    if not symbols:
        raise ArchiveError("Huffman bitmap has no symbols")
    return symbols, lengths, *read_payload(body, pos)


def _decode_tables(symbols, lengths):
    """Canonical decode tables: per length L, count[L], first_code[L], offset[L]."""
    max_len = max(lengths)
    ordered = [s for _, s in sorted(zip(lengths, symbols))]  # (length, symbol) order
    count = [0] * (max_len + 1)
    for L in lengths:
        count[L] += 1
    first_code = [0] * (max_len + 1)
    offset = [0] * (max_len + 1)
    code = index = 0
    for L in range(1, max_len + 1):
        first_code[L] = code
        offset[L] = index
        code = (code + count[L]) << 1
        index += count[L]
    return count, first_code, offset, ordered


def _match(tables, code, L):
    """Symbol for an L-bit code, or None. Two-sided range check (D08): never a negative index."""
    count, first_code, offset, ordered = tables
    if count[L] and first_code[L] <= code < first_code[L] + count[L]:
        return ordered[offset[L] + code - first_code[L]]
    return None


def _lookup_table(ordered, count, width):
    """Entry i = (symbol, code length) for the code that starts the width-bit value i.

    Canonical codes ascend in (length, symbol) order, so the entries can simply be appended.
    (0, 0) marks a prefix of a longer code, or of no code at all.
    """
    table = []
    symbols = iter(ordered)
    for L in range(1, width + 1):
        for _ in range(count[L]):
            table += [(next(symbols), L)] * (1 << (width - L))
    return table + [(0, 0)] * ((1 << width) - len(table))


def make_decoder(symbols, lengths):
    """Return (lookup table, its index width, longest code, canonical tables)."""
    tables = _decode_tables(symbols, lengths)
    count, _, _, ordered = tables
    max_len = max(lengths)
    width = min(max_len, LOOKUP_BITS)
    return _lookup_table(ordered, count, width), width, max_len, tables


def long_code(decoder, acc, avail):
    """(symbol, length) of the next code when the lookup table does not hold it."""
    _, width, max_len, tables = decoder
    for L in range(width + 1, max_len + 1):
        sym = _match(tables, acc >> (avail - L) & ((1 << L) - 1), L)
        if sym is not None:
            return sym, L
    raise ArchiveError("invalid Huffman code")  # single-symbol code met a 1 bit


def decode(body, out_len):
    if type(out_len) is not int or out_len < 1:
        raise ValueError("out_len must be a positive int")
    symbols, lengths, bit_count, payload = _parse_metadata(body)
    if not out_len * min(lengths) <= bit_count <= out_len * max(lengths):
        raise ArchiveError("Huffman payload bit count impossible for this block length")

    decoder = make_decoder(symbols, lengths)
    table, width = decoder[0], decoder[1]
    mask = (1 << width) - 1
    # Peeking may run past the payload, which gives zeros; the total is checked at the end.
    words = payload_words(payload)
    acc = avail = used = 0  # the low `avail` bits of acc are the next unread bits
    out = bytearray()
    for _ in range(out_len):
        if avail < MAX_CODE_LENGTH:
            acc = (acc & ((1 << avail) - 1)) << 64 | next(words)
            avail += 64
        sym, L = table[acc >> (avail - width) & mask]
        if not L:
            sym, L = long_code(decoder, acc, avail)
        out.append(sym)
        avail -= L
        used += L
    if used != bit_count:
        raise ArchiveError(f"Huffman codes use {used} bits, but {bit_count} were declared")
    return bytes(out)
