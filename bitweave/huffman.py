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

BITMAP_SIZE = 32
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

def encode(data):
    if not data:
        raise ValueError("empty block: empty files have no blocks")
    lengths = code_lengths(data)
    codes = canonical_codes(lengths)

    bitmap = bytearray(BITMAP_SIZE)
    for s in lengths:
        bitmap[s >> 3] |= 0x80 >> (s & 7)
    length_bytes = bytes(lengths[s] for s in sorted(lengths))

    # Join the codes as text and convert once: about 5x faster than one BitWriter call per symbol.
    text = {s: format(code, f"0{L}b") for s, (code, L) in codes.items()}
    bits = "".join(map(text.__getitem__, data))
    pad = -len(bits) % 8
    payload = (int(bits, 2) << pad).to_bytes((len(bits) + pad) // 8, "big")
    return bytes(bitmap) + length_bytes + struct.pack("<I", len(bits)) + payload


# ---------- decoding ----------

def _parse_metadata(body):
    """Validate metadata; return (symbols, lengths, bit_count, payload). Raises ArchiveError."""
    if len(body) < BITMAP_SIZE + COUNT_SIZE:
        raise ArchiveError("Huffman body shorter than minimum metadata")
    symbols = [s for s in range(256) if body[s >> 3] & (0x80 >> (s & 7))]
    k = len(symbols)
    if k == 0:
        raise ArchiveError("Huffman bitmap has no symbols")
    if len(body) < BITMAP_SIZE + k + COUNT_SIZE:
        raise ArchiveError("Huffman body too short for its code lengths")
    lengths = list(body[BITMAP_SIZE:BITMAP_SIZE + k])
    if any(not 1 <= L <= MAX_CODE_LENGTH for L in lengths):
        raise ArchiveError("Huffman code length outside 1..32")
    if k == 1:
        if lengths[0] != 1:
            raise ArchiveError("single-symbol code must have length 1")
    elif sum(1 << (MAX_CODE_LENGTH - L) for L in lengths) != 1 << MAX_CODE_LENGTH:
        raise ArchiveError("Huffman code lengths are not a complete prefix code (Kraft sum != 1)")
    (bit_count,) = struct.unpack_from("<I", body, BITMAP_SIZE + k)
    payload = body[BITMAP_SIZE + k + COUNT_SIZE:]
    if len(payload) != (bit_count + 7) // 8:
        raise ArchiveError("Huffman body length does not match payload bit count")
    return symbols, lengths, bit_count, payload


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


def decode(body, out_len):
    if type(out_len) is not int or out_len < 1:
        raise ValueError("out_len must be a positive int")
    symbols, lengths, bit_count, payload = _parse_metadata(body)
    min_len, max_len = min(lengths), max(lengths)
    if not out_len * min_len <= bit_count <= out_len * max_len:
        raise ArchiveError("Huffman payload bit count impossible for this block length")
    pad = len(payload) * 8 - bit_count
    if pad and payload[-1] & ((1 << pad) - 1):
        raise ArchiveError("non-zero Huffman padding bits")

    tables = _decode_tables(symbols, lengths)
    count, _, _, ordered = tables
    width = min(max_len, LOOKUP_BITS)
    mask = (1 << width) - 1
    table = _lookup_table(ordered, count, width)

    # Peeking may run past the payload, so it continues with zeros; the total is checked at the end.
    padded = payload + bytes(-len(payload) % 8)
    words = chain(struct.unpack(f">{len(padded) // 8}Q", padded), repeat(0))
    acc = avail = used = 0  # the low `avail` bits of acc are the next unread bits
    out = bytearray()
    for _ in range(out_len):
        if avail < MAX_CODE_LENGTH:
            acc = (acc & ((1 << avail) - 1)) << 64 | next(words)
            avail += 64
        sym, L = table[acc >> (avail - width) & mask]
        if not L:
            for L in range(width + 1, max_len + 1):
                sym = _match(tables, acc >> (avail - L) & ((1 << L) - 1), L)
                if sym is not None:
                    break
            else:
                raise ArchiveError("invalid Huffman code")  # single-symbol block with a 1 bit
        out.append(sym)
        avail -= L
        used += L
    if used != bit_count:
        raise ArchiveError(f"Huffman codes use {used} bits, but {bit_count} were declared")
    return bytes(out)
