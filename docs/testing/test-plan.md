# BitWeave — Test Plan

Status: in progress. All listed cases pass. Update the Status column as tests are written (`planned` → `implemented` → `passing`).

Framework: `unittest` (standard library). Run: `py -m unittest discover tests` (Windows) or `python3 -m unittest discover tests`.

Notation: m = block length, n = original size, B = block size. "→ ArchiveError" means the call raises `ArchiveError` and nothing else.

## 1. `bitio` — `tests/test_bitio.py`

| ID | Case | Expected | Status |
|---|---|---|---|
| BIO-01 | Write/read values of 1..32 bits | Read values equal written | passing |
| BIO-02 | Write `1` as 1 bit, `0` as 7 bits | Byte `0x80` (MSB-first) | passing |
| BIO-03 | Write 3 bits, `getvalue()` | 1 byte, low 5 bits zero | passing |
| BIO-04 | `bit_count()` after mixed writes | Exact sum of widths | passing |
| BIO-05 | Read past `nbits` (incl. into padding) | → ArchiveError; position unchanged | passing |
| BIO-06 | `bits_used()` / `bits_left()` after reads | Exact counts | passing |
| BIO-07 | Write value too large, negative or non-int | ValueError / TypeError; writer unchanged | passing |
| BIO-08 | Write width 0, 33, -1, non-int | ValueError / TypeError | passing |
| BIO-09 | Reader: `len(data) ≠ ⌈nbits/8⌉`; bad types; negative nbits | ArchiveError (length) / TypeError / ValueError | passing |
| BIO-10 | Read width 0 or 33 | ValueError | passing |

## 2. Huffman — `tests/test_huffman.py`

### Encode / round trip

| ID | Case | Expected | Status |
|---|---|---|---|
| HUF-01 | 1 byte | Round trip; k = 1, L = 1 | passing |
| HUF-02 | `b"a" * 1000` | Round trip; payload_bit_count = 1000 | passing |
| HUF-03 | All 256 byte values once | Round trip; k = 256; metadata 292 B | passing |
| HUF-04 | English text | Round trip; body < m | passing |
| HUF-05 | Equal frequencies, run twice | Identical output both runs | passing |
| HUF-06 | Canonical codes for known lengths | Codes match hand-computed table | passing |
| HUF-07 | Max length on 1 MiB adversarial (Fibonacci) frequencies | Every L ≤ 32 | passing |
| HUF-08 | `encode` vs one `BitWriter` call per symbol, every padding width | Identical bytes and bit count | passing |

### Decoder rejection (all → ArchiveError)

| ID | Case | Status |
|---|---|---|
| HUF-10 | `body_len < 36` | passing |
| HUF-11 | Bitmap with k = 0 | passing |
| HUF-12 | `body_len < 32 + k + 4` | passing |
| HUF-13 | A length of 0 | passing |
| HUF-14 | A length of 33 | passing |
| HUF-15 | k = 1 with L ≠ 1 | passing |
| HUF-16 | Kraft sum < 1 (incomplete code) | passing |
| HUF-17 | Kraft sum > 1 | passing |
| HUF-18 | `payload_bit_count < m · minL` | passing |
| HUF-19 | `payload_bit_count > m · maxL` | passing |
| HUF-20 | `body_len ≠ 32 + k + 4 + ⌈bits/8⌉` (short and long) | passing |
| HUF-21 | m symbols decoded before `bits` consumed | passing |
| HUF-22 | Bits exhausted before m symbols | passing |
| HUF-23 | Non-zero padding bit | passing |
| HUF-24 | Code below `first_code[L]` (hand-built table) not accepted | passing |
| HUF-25 | Table decoder vs the spec's bit-by-bit decoder: code lengths 1..32, skewed data, bit flips | Same output or both reject | passing |

## 3. LZW — `tests/test_lzw.py`

### Encode / round trip

| ID | Case | Expected | Status |
|---|---|---|---|
| LZW-01 | 1 byte | Round trip; 1 code; body 2 bytes | passing |
| LZW-02 | `b"ABABABA"` | Round trip; KwKwK case exercised | passing |
| LZW-03 | `b"a" * 10000` | Round trip; repeated KwKwK | passing |
| LZW-04 | 64 KiB seeded random | Round trip; dictionary reaches 4096 | passing |
| LZW-05 | Long text after dictionary full | Round trip (freeze behaviour) | passing |
| LZW-06 | Odd and even code counts | Padding 4 and 0 bits respectively | passing |
| LZW-07 | `encode` vs one `BitWriter` call per code | Identical bytes | passing |

### Decoder rejection (all → ArchiveError)

| ID | Case | Status |
|---|---|---|
| LZW-10 | `body_len < 2` | passing |
| LZW-11 | `body_len > ⌈12m/8⌉` | passing |
| LZW-12 | First code ≥ 256 | passing |
| LZW-13 | `code > len(table)` | passing |
| LZW-14 | Entry would overshoot m | passing |
| LZW-15 | Stream ends before m bytes | passing |
| LZW-16 | Extra full code after m bytes | passing |
| LZW-17 | Non-zero padding | passing |

## 4. Archive — `tests/test_archive.py`

| ID | Case | Expected | Status |
|---|---|---|---|
| ARC-01 | `pack` then `unpack` | Same header and blocks | passing |
| ARC-02 | Bad magic | → ArchiveError | passing |
| ARC-03 | Version ≠ 1 | → ArchiveError | passing |
| ARC-04 | B = 1023 and B = 1 048 577 | → ArchiveError | passing |
| ARC-05 | `block_count ≠ ⌈n/B⌉` | → ArchiveError | passing |
| ARC-06 | Codec id 3 | → ArchiveError | passing |
| ARC-07 | `body_len` > remaining | → ArchiveError | passing |
| ARC-08 | Raw `body_len ≠ m` | → ArchiveError | passing |
| ARC-09 | Trailing byte after last block | → ArchiveError | passing |
| ARC-10 | Declared n > 64 MiB | → SizeLimitError | passing |
| ARC-11 | Every strict prefix of a valid archive | → ArchiveError (each) | passing |
| ARC-12 | `read_archive_file`: file < 53 bytes | → ArchiveError | passing |
| ARC-13 | `read_archive_file`: size > `max_archive_size` | → ArchiveError, remainder not read | passing (rejection tested; "not read" not instrumented) |
| ARC-14 | `read_archive_file`: size < `53 + 5·count` | → ArchiveError | passing |
| ARC-15 | `read_input_file`: file > 64 MiB (sparse temp file) | → SizeLimitError before read | passing |
| ARC-16 | SHA-256 mismatch | → ArchiveError | passing |

## 5. Engine — `tests/test_engine.py`

Inputs for ENG-01..03: sizes 0, 1, B−1, B, B+1, 3B; zeros, seeded random, text, mixed (text + random + zeros).

| ID | Case | Expected | Status |
|---|---|---|---|
| ENG-01 | Round trip every input | Byte-exact (S1) | passing |
| ENG-02 | Adaptive archive size | `A ≤ n + 53 + 5·⌈n/B⌉` (S2) | passing |
| ENG-03 | Adaptive vs `force=0/1/2` | Adaptive A ≤ each forced A (S3); forced archives round trip | passing |
| ENG-04 | Empty input | A = 53; block_count 0; round trip | passing |
| ENG-05 | `BlockInfo.sizes` | Has all three candidates; chosen = min with tie order | passing |
| ENG-06 | Ties: raw = LZW (3 zero bytes); Huffman = LZW (62 bytes) | Raw chosen; Huffman chosen | passing (no raw = Huffman case) |
| ENG-07 | Input built with one block per codec | Huffman, LZW, raw chosen in that order; round trip | passing |
| ENG-08 | 200 seeded random inputs, lengths 0..3B | Byte-exact round trip | passing |
| ENG-09 | Byte-flip fuzz on archives < 2 KB | Each flip → ArchiveError **or** output == original; never other content, never another exception | passing (662-byte archive with all three codecs; all 5 296 flips rejected) |

## 6. CLI — `tests/test_cli.py`

| ID | Case | Expected | Status |
|---|---|---|---|
| CLI-01 | `compress` then `decompress` | Output file identical to input | passing |
| CLI-02 | `decompress` corrupted archive | Error message, non-zero exit, no output file left; an existing output is unchanged | passing |
| CLI-03 | `compress` file > 64 MiB | Size-limit message, distinct exit code | passing |
| CLI-04 | `inspect` | Per-block codec, body length, original length | passing |
| CLI-05 | `compress --report` | Per-block candidate sizes for all three codecs | passing |
| CLI-06 | Output already exists | Refused without `--overwrite`, file unchanged | passing |
| CLI-07 | Write fails or is interrupted | No partial output, no temp file, old output unchanged | passing |
| CLI-08 | Missing input, folder as output, missing output folder, bad arguments | Exit 1 (paths) or 2 (arguments), no traceback | passing |

## 7. Benchmark scripts — `tests/test_bench.py`

| ID | Case | Expected | Status |
|---|---|---|---|
| BEN-01 | Generated dataset files, made twice | Identical, expected sizes | passing |
| BEN-02 | Small dataset through the runner | One CSV row per file × B × mode; codec counts add up; empty file `n/a`; group ratio is Σn / ΣA | passing |

## 8. Success-criteria traceability

| Criterion | Tests |
|---|---|
| S1 | ENG-01, ENG-08, CLI-01 |
| S2 | ENG-02, ENG-04 |
| S3 | ENG-03 |
| S4 | HUF-10..24, LZW-10..17, ARC-02..16, ENG-09, CLI-02, CLI-03 |
| S5 | CLI-04, CLI-05 |
| S6 | BEN-02; benchmark run ([methodology.md](../benchmarks/methodology.md)) |
