# BitWeave archive format, version 2

Status: current, 2026-12-23. Approved in D30. Implemented in `bitweave/archive.py` and `bitweave/lz77.py`.

This document lists only what differs from [version 1](bitweave-v1.md). Everything not mentioned here (header and block layout, raw, Huffman and LZW bodies, validation order, file handling) is unchanged.

## 1. Versions

- The version byte is 2. BitWeave writes version 2 and reads versions 1 and 2.
- Codec ids 0 to 3 are valid in version 2. Codec 3 in a version 1 archive is rejected.
- Archives made by version 1 are kept in `tests/test_v1_compat.py` to prove they still open.

## 2. Codec 3: LZ77 + Huffman

The block is a list of literal bytes and matches. A match (L, D) means "copy L bytes, starting D bytes back in this block". The copy may overlap its own output. Matches never reach outside the block.

### Symbols

| Symbol | Meaning | Extra bits |
|---|---|---|
| literal alphabet, 0 to 255 | one literal byte | none |
| literal alphabet, 256 + a, a = 0 to 8 | match length L = 4 to 259; a = bit length of (L − 4) | max(a − 1, 0) |
| distance alphabet, b = 1 to 20 | distance D = 1 to 1 048 575; b = bit length of D | b − 1 |

Extra bits are the value without its leading 1 bit, most significant bit first. A match is stored as length code, length extra bits, distance code, distance extra bits.

### Body

| Size | Field |
|---|---|
| 34 | bitmap of used literal-alphabet symbols (265, then 7 zero bits) |
| k1 | code length of each used symbol, ascending symbol order |
| 3 | bitmap of used distance symbols (21, then 3 zero bits) |
| k2 | code length of each used distance symbol |
| 4 | payload bit count, u32 little-endian |
| rest | payload, zero-padded to a whole byte |

Canonical codes, code lengths 1 to 32, the single-symbol rule and bitmap bit order are as in version 1.

### Worked example

`abcdabcdabcd` becomes the literals a, b, c, d and the match (8, 4).

- Literal codes: c = `00`, d = `01`, 259 = `10`, a = `110`, b = `111`. Distance code: 3 = `0`.
- Payload: `110 111 00 01`, then `10` + extra `00`, then `0` + extra `00`: 17 bits.

### Rejected with `ArchiveError`

- body too short for any field, or length not matching the bit count;
- no literal-alphabet symbols; set bits outside an alphabet; distance symbol 0;
- a code length outside 1 to 32, an incomplete or oversubscribed code, a single symbol with length other than 1;
- length symbols without distance symbols, or the reverse;
- a match starting before the block, or passing the block's original length;
- an unassigned code, bits left over or missing after the last symbol, non-zero padding.

## 3. Size bound

A body is at most `4m + 326` bytes for a block of m bytes, so the largest valid version 2 archive is `53 + 331·count + 4n`. For version 1 the bound stays `53 + 297·count + 4n`.

## 4. Codec choice

By default raw and LZ77 are tried and the smaller body is kept (D31). With `all_codecs=True`, or `--all-codecs` on the command line, all four are tried. Ties go to raw, then Huffman, LZW, LZ77. This choice is not part of the format: a reader must accept all four codecs. The bound `A ≤ n + 53 + 5·⌈n/B⌉` still holds.

## 5. Match finder (not part of the format)

Searches earlier positions with the same 4 bytes, at most 32 per position. A match is held for one byte: if the next byte starts a better one, the first byte becomes a literal instead. A longer match counts as better only if it is worth its extra distance bits (D34). Any encoder that produces valid bodies may replace it without a format change.
