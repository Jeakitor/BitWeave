# BitWeave v1 — Architecture Specification

Status: **FROZEN (v1)** — 2026-11-27
This document describes the original design, not what is built.
The audience and purpose wording in section 1 and the authorship line in section 13 predate the change of direction recorded in D24. The [README](../../README.md#how-it-was-made) says how the code was really written.

Changes to this document after freezing must be recorded in [decision-log.md](../decisions/decision-log.md).

---

## 1. Purpose and audience

BitWeave is a transparent educational and investigative workbench for lossless compression.

- **Audience:** students and learners investigating lossless compression.
- **Problem:** a learner finds it hard to observe how data patterns, algorithm choice, block size and metadata overhead each affect compressed size. A single final size or ratio hides which algorithm suited which part of the data and what metadata cost.
- **Approach:** split a file into independent blocks; for each block encode with custom Huffman, custom LZW and raw storage; keep the smallest complete representation; expose every per-block decision and candidate cost.
- **Non-claim:** BitWeave does not claim to outperform ZIP, 7-Zip or any established format.

## 2. Constraints

- Python, standard library only. No third-party dependencies.
- Huffman and LZW implemented from scratch. No compression libraries or compression functions (`zlib`, `gzip`, `bz2`, `lzma`, `zipfile`, etc.).
- `hashlib` (SHA-256) and `struct` are allowed as supporting functionality.
- No database. No web framework or browser frontend.
- Whole file held in memory. Maximum original size **64 MiB**.

## 3. Investigation questions and metrics

| ID | Question |
|---|---|
| Q1 | Codec selection frequency by data category × block size |
| Q2 | For B ∈ {4, 16, 64, 256} KiB: complete archive size of adaptive vs forced-raw, forced-Huffman, forced-LZW |
| Q3 | Encode-time cost of adaptive vs each forced mode |

Definitions (n = original size, A = complete archive file size, bytes):

- Compression ratio `R = n / A` (higher is better; R < 1 means growth).
- Space saved `S = 100 · (1 − A/n)` % (may be negative).
- Aggregates: `Σn / ΣA`. Never the mean of per-file ratios.
- Empty file: `A = 53`, R and S reported `n/a`, excluded from aggregates.
- Timing: engine-only `time.perf_counter`, median of 5 runs. Throughput is a measured characteristic, not pass/fail.

Full method: [methodology.md](../benchmarks/methodology.md).

## 4. Success criteria

| ID | Criterion |
|---|---|
| S1 | Byte-exact reconstruction for every test and benchmark input |
| S2 | Adaptive mode: `A ≤ n + 53 + 5·⌈n/B⌉` (raw always a candidate ⇒ `body_i ≤ m_i`; n = 0 ⇒ A = 53) |
| S3 | At the same B, complete adaptive archive ≤ each complete forced archive (headers identical across modes; adaptive body = min) |
| S4 | Rejection guarantees (below) |
| S5 | `inspect` shows stored layout per block; `compress --report` shows all three candidate sizes per block |
| S6 | Benchmark CSV per file × B: n, A, R, S, median encode/decode time, codec counts |

**S4.** Errors raised consistently; no partial output file (write to temp, then `os.replace`).

- `ArchiveError`: every strict prefix of a valid archive; bad magic, version, B, block count, codec id, `body_len`; invalid Huffman metadata/payload; invalid LZW stream; non-zero padding; trailing bytes; file size outside valid bounds; SHA-256 mismatch.
- `SizeLimitError`: input file or declared original size above 64 MiB (unsupported, not malformed).
- **Not guaranteed:** detection of every byte change. A modification that still decodes to correct content is accepted.

**Integrity.** SHA-256 verifies reconstructed content against the digest *stored in the archive*. It detects accidental corruption. It is **not** cryptographic authentication: deliberate modification of both payload and digest passes.

## 5. Directory structure

```
bitweave/            # package
  __init__.py
  bitio.py           # BitWriter / BitReader
  huffman.py         # canonical Huffman codec
  lzw.py             # 12-bit LZW codec
  archive.py         # format, validation, errors, file reading
  engine.py          # block split, adaptive selection, stats
  cli.py             # argparse front end
bench/
  make_dataset.py    # seeded generated files
  run_bench.py       # baselines × block sizes → CSV
tests/
  test_bitio.py test_huffman.py test_lzw.py test_archive.py test_engine.py
docs/                # engineering records
```

Tests use `unittest`.

## 6. Module responsibilities and signatures

Every codec has the shape `encode(bytes) -> bytes`, `decode(body: bytes, out_len: int) -> bytes`.

```python
# bitio.py — MSB-first within each byte
class BitWriter:
    def write(self, value: int, nbits: int) -> None
    def bit_count(self) -> int
    def getvalue(self) -> bytes                 # zero-pads final byte
class BitReader:
    def __init__(self, data: bytes, nbits: int) # reading past nbits → ArchiveError
    def read(self, nbits: int) -> int
    def bits_used(self) -> int

# huffman.py
def code_lengths(data: bytes) -> dict[int, int]
def canonical_codes(lengths: dict[int, int]) -> dict[int, tuple[int, int]]  # sym -> (code, len)
def encode(data: bytes) -> bytes
def decode(body: bytes, out_len: int) -> bytes

# lzw.py
def encode(data: bytes) -> bytes
def decode(body: bytes, out_len: int) -> bytes

# archive.py
MAX_ORIGINAL = 64 * 2**20
HEADER_SIZE = 53
class BitWeaveError(Exception)
class ArchiveError(BitWeaveError)
class SizeLimitError(BitWeaveError)
def parse_header(head: bytes) -> Header
def max_archive_size(h: Header) -> int
def pack(n: int, block_size: int, sha: bytes, blocks: list[tuple[int, bytes]]) -> bytes
def unpack(data: bytes) -> tuple[Header, list[tuple[int, bytes]]]
def read_archive_file(path: str) -> bytes        # bounded file read (section 8)
def read_input_file(path: str) -> bytes          # size-checked input read (section 8)

# engine.py
CODECS = {0: raw, 1: huffman, 2: lzw}
@dataclass
class BlockInfo:
    codec: int
    orig_len: int
    sizes: dict[int, int]                         # candidate body sizes
def compress(data: bytes, block_size: int = 65536,
             force: int | None = None) -> tuple[bytes, list[BlockInfo]]
def decompress(archive: bytes) -> bytes

# cli.py — compress / decompress / inspect
# catches BitWeaveError; distinct message and exit code per subclass
```

- `engine` never imports from `cli` or any UI.
- `force` produces single-codec baselines through the same code path (needed for S3, Q2).

## 7. Binary archive format (version 1)

All integers unsigned **little-endian**. Bit packing **MSB-first**. Padding bits are **zero**.

### Header (53 bytes)

| Offset | Size | Field | Rule |
|---|---|---|---|
| 0 | 4 | magic `b"BWV\x00"` | exact |
| 4 | 1 | version | = 1 |
| 5 | 4 | block_size B | 1024 ≤ B ≤ 1 048 576 |
| 9 | 8 | original_size n | ≤ 64 MiB else `SizeLimitError` |
| 17 | 4 | block_count | = ⌈n/B⌉ (0 when n = 0) |
| 21 | 32 | SHA-256 of original | checked after decoding |

### Block (repeated block_count times)

| Size | Field |
|---|---|
| 1 | codec id: 0 raw, 1 Huffman, 2 LZW |
| 4 | body_len |
| body_len | body |

Original block length is **derived**, not stored: `m = B` for every block except the last, `m = n − B·(count − 1)`.

### Size bounds

- Largest valid body for a block of m bytes: `4m + 292` (Huffman, 32 + 256 + 4 metadata, L ≤ 32).
- `max_archive_size = 53 + 297·count + 4n`.
- `min_archive_size = 53 + 5·count`.

### Validation order

1. Header fields (above).
2. Each block: codec ∈ {0, 1, 2}; `body_len ≤ remaining bytes`.
3. Raw: `body_len == m`.
4. Huffman / LZW: codec checks (section 9); output exactly m bytes. Output allocation never exceeds m (derived, never read from the block).
5. No trailing bytes after the last block.
6. SHA-256 of reconstructed data matches header.

## 8. File-based I/O workflow

The engine API is in-memory (`bytes` in, `bytes` out) and stays that way for unit tests. File reading lives in `archive.py` so that size checks happen **before** large reads.

### Decompress (`cli decompress IN OUT`)

`read_archive_file(path)`:

1. `size = os.stat(path).st_size`. If `size < 53` → `ArchiveError`.
2. Open; read exactly 53 bytes; `parse_header` (magic, version, B, n ≤ 64 MiB → else `SizeLimitError`, block_count).
3. Require `min_archive_size(h) ≤ size ≤ max_archive_size(h)` → else `ArchiveError`.
4. Read the remaining `size − 53` bytes. If fewer arrive (file changed) → `ArchiveError`.
5. Return `head + rest`.

Then `engine.decompress(data)` runs `unpack` (re-validates the header, cheap) and decodes. Output written to a temp file in the target directory, then `os.replace`. On any error the temp file is removed.

### Compress (`cli compress IN OUT`)

`read_input_file(path)`:

1. `os.stat(path).st_size > 64 MiB` → `SizeLimitError` (before reading).
2. Read; `engine.compress` re-checks `len(data)` (file may have changed).

Output written via temp file + `os.replace`.

### `inspect IN`

Uses `read_archive_file` + `unpack` structural checks; prints the per-block layout. Does not decode payloads.

## 9. Algorithms

### 9.1 Huffman (canonical)

**Body layout**

```
bitmap[32] | lengths[k] | payload_bit_count u32 | payload[⌈payload_bit_count/8⌉]
```

- Bitmap: symbol s present ⇔ bit at byte `s >> 3`, mask `0x80 >> (s & 7)`.
- `lengths`: one byte per present symbol, ascending symbol order.
- `payload_bit_count`: exact meaningful bits before padding.

**Encoder**

```
freq = count bytes
if one distinct symbol: lengths = {s: 1}
else:
  heap = [(f, s, Leaf(s))]            # min_symbol unique per subtree ⇒ deterministic, nodes never compared
  while len(heap) > 1:
    (f1, t1, a) = pop; (f2, t2, b) = pop
    push (f1 + f2, min(t1, t2), Node(a, b))
  lengths = leaf depths
assert every L ≤ 32                    # Fibonacci bound gives L ≤ 28 for B ≤ 1 MiB

canonical: sort symbols by (L, symbol); code = 0; prev = first L
  for s: code <<= (L[s] − prev); assign (code, L[s]); code += 1; prev = L[s]
```

**Decoder validation (before decoding)**

1. `body_len ≥ 36`; `k = popcount(bitmap) ≥ 1`.
2. `body_len ≥ 32 + k + 4`.
3. Each length `1 ≤ L ≤ 32`. If k = 1 then L = 1. If k ≥ 2 then integer Kraft `Σ 2^(32−L) == 2^32`.
4. `m · minL ≤ payload_bit_count ≤ m · maxL`.
5. `body_len == 32 + k + 4 + ⌈payload_bit_count / 8⌉`.

**Decode**

```
tables per L in 1..maxL: count[L], first_code[L], offset[L]
reader = BitReader(payload, payload_bit_count)
repeat m times:
  code = 0
  for L = 1..maxL:
    code = (code << 1) | reader.read(1)
    if count[L] > 0 and first_code[L] <= code < first_code[L] + count[L]:
      emit symbols[offset[L] + code − first_code[L]]; break
  else: ArchiveError                    # guard; unreachable with complete code
require reader.bits_used() == payload_bit_count
require padding bits (8·len(payload) − payload_bit_count) are zero
```

Lower bound checked first ⇒ index never negative.

**Complexity:** build O(m + k log k); encode O(m); decode O(m · L).

### 9.2 LZW (fixed 12-bit, 4096 entries, freeze when full)

- Initial codes 0–255 are the byte values themselves (implicit).
- Extension dictionary starts empty: `(prefix_code, next_byte) -> new_code`.
- When the dictionary is full, stop adding entries; keep emitting. No CLEAR code. Each block starts fresh.

**Encoder**

```
ext = {}; next = 256; w = data[0]        # block never empty
for c in data[1:]:
  if (w, c) in ext: w = ext[(w, c)]
  else:
    emit12(w)
    if next < 4096: ext[(w, c)] = next; next += 1
    w = c
emit12(w); zero-pad to byte
```

**Decoder**

Pre-check: `2 ≤ body_len ≤ ⌈12m / 8⌉`.

```
table = [bytes([i]) for i in 0..255]
out = bytearray()
prev = read12; require prev < 256; out.extend(table[prev])
while len(out) < m:
  code = read12                                     # < 12 bits left → ArchiveError
  if code < len(table): entry = table[code]
  elif code == len(table): entry = table[prev] + table[prev][:1]   # KwKwK
  else: ArchiveError
  if len(out) + len(entry) > m: ArchiveError        # before every extend
  out.extend(entry)
  if len(table) < 4096: table.append(table[prev] + entry[:1])
  prev = code
require bits_left ∈ {0, 4} and all zero            # 12c mod 8 ∈ {0, 4}; no extra full code
```

**Synchronisation.** At emit i the encoder has `min(i, 3840)` added entries; at read i the decoder has `min(i − 1, 3840)`. So `code == len(table)` occurs exactly in the KwKwK case. Once full, every 12-bit code < 4096 = `len(table)`, so that branch cannot fire.

**Complexity:** O(m) expected; table ≤ ~8 MB worst case per block, reset per block.

### 9.3 Raw

Body = block bytes. `body_len == m`.

## 10. Adaptive selection

- Encode each block with all three codecs (or only `force`).
- Keep the smallest actual `len(body)`. Tie order: raw, Huffman, LZW.
- Real serialised length is compared, not an estimate.

| Codec | Block cost (bytes) |
|---|---|
| Raw | 5 + m |
| Huffman | 5 + 32 + k + 4 + ⌈Σ f·L / 8⌉ |
| LZW | 5 + ⌈12c / 8⌉ (c = code count) |

`A = 53 + Σ (5 + body_i)`.

Default B = 64 KiB. Evaluation sweep: 4, 16, 64, 256 KiB.

## 11. Overall complexity

| Path | Time | Memory |
|---|---|---|
| Compress (adaptive) | O(n), ~3 encodes per block | O(n) + one block's candidates |
| Decompress | O(n · L) worst (Huffman) | archive ≤ ~4n + output n |

## 12. Scope

**Essential (v1):** bitio, raw, Huffman, LZW, archive format, adaptive engine with `force`, CLI (`compress`, `decompress`, `inspect`, `--report`), unit/fuzz/truncation tests, benchmark scripts.

**Optional (after engine works):** Tkinter GUI (thin layer over engine).

**Deferred (not v1):** archive-level checksum (v2 format), variable-width LZW codes, CLEAR code, automatic block-size choice, streaming, zlib reference line in benchmarks.

## 13. Risks

| Risk | Mitigation |
|---|---|
| Pure-Python speed | Measure early; small benchmark files; tuple keys in LZW |
| Metadata swamps small blocks | Reported via Q1/Q2 sweep |
| LZW desync | KwKwK and exhaustion tests before integration |
| Hostile/oversized archives | 64 MiB limit, bounded file read, derived output sizes |
| Bit-order bugs | Single tested `bitio` module |
| Shallow evaluation | Forced baselines, B sweep, per-file reporting |
| Authorship | Student writes code; AI explains/reviews; [ai-assistance-log.md](../development/ai-assistance-log.md) |

## 14. Open uncertainties

- Real throughput at large sizes (adaptive = 3 pure-Python encodes per block). Measure.
- Worst-case decode memory (~4n archive + n output at 64 MiB). Measure.
- Canterbury corpus redistribution: include files or document download steps.
- L ≤ 28 Fibonacci bound is a derivation, not externally verified; encoder assert catches a violation.
