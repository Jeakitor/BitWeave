"""LZ77 + Huffman codec (BitWeave v2, codec 3).

The block becomes a list of literal bytes and matches ("copy L bytes from D bytes back"), which
is then Huffman coded. Matches never reach outside the block.

Body: lit_bitmap[34] | lit_lengths[k1] | dist_bitmap[3] | dist_lengths[k2] | bit count u32 LE | payload
- literal symbols 0-255; length symbol 256 + a, a = bit length of (L - 4), then a - 1 extra bits
- distance symbol b = bit length of D, then b - 1 extra bits
- extra bits are the value without its leading 1 bit
"""

from collections import Counter

from bitweave import huffman
from bitweave.archive import MAX_BLOCK_SIZE, ArchiveError

MIN_MATCH = 4
MAX_MATCH = 259
FIRST_LENGTH_SYMBOL = 256
LITERAL_ALPHABET = 265   # 256 bytes + length symbols for bit lengths 0..8
DISTANCE_ALPHABET = 21   # bit lengths 1..20; symbol 0 is never valid
MAX_CHAIN = 32           # earlier positions tried per match: higher is slower and slightly smaller
GOOD_MATCH = 32          # a match this long is taken without searching the next byte
BYTE_VALUE = 4           # one more matched byte is worth this many distance bits (measured, D34)


def find_tokens(data):
    """Split data into literals (int) and matches (length, distance).

    A match found at one byte is held until the next byte has been searched too (lazy matching).
    If that one is better, the held match is dropped and its first byte becomes a literal.
    "Better" means more BYTE_VALUE * length - bit length of distance, because far matches need
    more extra bits.
    """
    n = len(data)
    last = n - MIN_MATCH   # last position where a match can start
    latest = {}            # 4-byte string -> most recent position
    earlier = [-1] * n     # position -> previous position with the same 4 bytes
    tokens = []
    held = held_distance = 0  # match that starts at i - 1; length 0 means none
    i = 0
    while i < n:
        best = MIN_MATCH - 1
        distance = 0
        if i <= last:
            key = data[i:i + MIN_MATCH]
            candidate = earlier[i] = latest.get(key, -1)
            latest[key] = i
            if candidate >= 0 and held < GOOD_MATCH:
                limit = min(MAX_MATCH, n - i)
                for _ in range(MAX_CHAIN):
                    # a longer match must agree on the byte just past the current best
                    if data[candidate + best] == data[i + best]:
                        length = 0
                        while (length + 16 <= limit and data[candidate + length:candidate + length + 16]
                               == data[i + length:i + length + 16]):
                            length += 16
                        while length < limit and data[candidate + length] == data[i + length]:
                            length += 1
                        if length > best and (not distance or BYTE_VALUE * (length - best)
                                              > (i - candidate).bit_length() - distance.bit_length()):
                            best, distance = length, i - candidate
                            if best == limit:
                                break
                    candidate = earlier[candidate]
                    if candidate < 0:
                        break

        if held:
            if distance and (BYTE_VALUE * (best - held)
                             > distance.bit_length() - held_distance.bit_length()):
                tokens.append(data[i - 1])
                held, held_distance = best, distance
                i += 1
                continue
            tokens.append((held, held_distance))
            end = i - 1 + held
            # remember positions inside the match too, but only every 8th in a long one (speed)
            for j in range(i + 1, min(end, last + 1), 1 if held < 64 else 8):
                key = data[j:j + MIN_MATCH]
                earlier[j] = latest.get(key, -1)
                latest[key] = j
            held = 0
            i = end
            continue
        if distance:
            held, held_distance = best, distance
        else:
            tokens.append(data[i])
        i += 1
    return tokens


def encode(data):
    if not data:
        raise ValueError("empty block: empty files have no blocks")
    if len(data) > MAX_BLOCK_SIZE:
        raise ValueError(f"block must be at most {MAX_BLOCK_SIZE} bytes")
    tokens = find_tokens(data)
    literals, distances = Counter(), Counter()
    for t in tokens:
        if type(t) is int:
            literals[t] += 1
        else:
            literals[FIRST_LENGTH_SYMBOL + (t[0] - MIN_MATCH).bit_length()] += 1
            distances[t[1].bit_length()] += 1

    lit_lengths = huffman.lengths_from_frequencies(literals)
    dist_lengths = huffman.lengths_from_frequencies(distances) if distances else {}
    lit_text, dist_text = huffman.code_text(lit_lengths), huffman.code_text(dist_lengths)
    parts = []
    for t in tokens:
        if type(t) is int:
            parts.append(lit_text[t])
        else:
            extra, distance = t[0] - MIN_MATCH, t[1]
            parts.append(f"{lit_text[FIRST_LENGTH_SYMBOL + extra.bit_length()]}{f'{extra:b}'[1:]}"
                         f"{dist_text[distance.bit_length()]}{f'{distance:b}'[1:]}")
    return (huffman.write_code(lit_lengths, LITERAL_ALPHABET)
            + huffman.write_code(dist_lengths, DISTANCE_ALPHABET)
            + huffman.pack_text("".join(parts)))


def decode(body, out_len):
    if type(out_len) is not int or out_len < 1:
        raise ValueError("out_len must be a positive int")
    symbols, lengths, pos = huffman.read_code(body, 0, LITERAL_ALPHABET)
    if not symbols:
        raise ArchiveError("LZ77 body has no symbols")
    dist_symbols, dist_lengths, pos = huffman.read_code(body, pos, DISTANCE_ALPHABET)
    if 0 in dist_symbols:
        raise ArchiveError("invalid LZ77 distance symbol")
    if bool(dist_symbols) != (symbols[-1] >= FIRST_LENGTH_SYMBOL):
        raise ArchiveError("LZ77 length and distance codes do not belong together")
    bit_count, payload = huffman.read_payload(body, pos)

    lit = huffman.make_decoder(symbols, lengths)
    table, width = lit[0], lit[1]
    mask = (1 << width) - 1
    if dist_symbols:
        dist = huffman.make_decoder(dist_symbols, dist_lengths)
        dist_table, dist_width = dist[0], dist[1]
        dist_mask = (1 << dist_width) - 1

    # Same bit window as huffman.decode: reads past the end give zeros, the total is checked last.
    words = huffman.payload_words(payload)
    acc = avail = 0
    total = 0  # bits put into the window so far
    out = bytearray()
    while len(out) < out_len:
        if avail < 32:
            acc = (acc & ((1 << avail) - 1)) << 64 | next(words)
            avail += 64
            total += 64
        sym, L = table[acc >> (avail - width) & mask]
        if not L:
            sym, L = huffman.long_code(lit, acc, avail)
        avail -= L
        if sym < FIRST_LENGTH_SYMBOL:
            out.append(sym)
            continue

        if avail < 64:  # the rest of a match needs at most 7 + 32 + 19 bits
            acc = (acc & ((1 << avail) - 1)) << 64 | next(words)
            avail += 64
            total += 64
        length = MIN_MATCH
        if sym > FIRST_LENGTH_SYMBOL:
            extra = sym - FIRST_LENGTH_SYMBOL - 1
            avail -= extra
            length += 1 << extra | acc >> avail & ((1 << extra) - 1)
        sym, L = dist_table[acc >> (avail - dist_width) & dist_mask]
        if not L:
            sym, L = huffman.long_code(dist, acc, avail)
        extra = sym - 1
        avail -= L + extra
        distance = 1 << extra | acc >> avail & ((1 << extra) - 1)

        start = len(out) - distance
        if start < 0:
            raise ArchiveError("LZ77 match starts before its block")
        if len(out) + length > out_len:
            raise ArchiveError("LZ77 output would exceed declared block length")
        if distance >= length:
            out += out[start:start + length]
        else:  # the copy overlaps itself: repeat the last `distance` bytes
            out += (out[start:] * (length // distance + 1))[:length]
    if total - avail != bit_count:
        raise ArchiveError(f"LZ77 codes use {total - avail} bits, but {bit_count} were declared")
    return bytes(out)
