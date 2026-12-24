# BitWeave — Progress Log

> **Closed on 2026-12-24.** Kept as history and no longer updated (D33). See the [changelog](../../CHANGELOG.md) instead.

## Current status

| Item | Status |
|---|---|
| Project | BitWeave |
| Architecture | v2 ([bitweave-v2.md](../architecture/bitweave-v2.md)), based on v1 ([bitweave-v1.md](../architecture/bitweave-v1.md)) |
| Implementation | M10a verified (format version 2; raw and LZ77 tried by default) |
| Current milestone | release 0.1.0 prepared, not published; M7 leftovers still open |

Status values: `planned` · `in progress` · `implemented` · `verified` (tests pass).

## Milestones

| ID | Milestone | Status | Started | Finished |
|---|---|---|---|---|
| M0 | Documentation and repository setup | verified | 2026-11-27 | 2026-11-27 |
| M1 | `bitio` + tests | verified | 2026-11-27 | 2026-11-27 |
| M2 | Archive format + engine (raw only) + SHA-256 + size limits + file I/O | verified | 2026-11-27 | 2026-11-27 |
| M3 | Huffman codec + tests | verified | 2026-11-27 | 2026-11-27 |
| M4 | LZW codec + tests | verified | 2026-11-27 | 2026-11-27 |
| M5a | Repository baseline (git, status fixes, `pyproject.toml`) | verified | 2026-12-23 | 2026-12-23 |
| M5 | Adaptive selection, `BlockInfo`, `force` | verified | 2026-12-23 | 2026-12-23 |
| M6 | CLI (`compress`, `decompress`, `inspect`, `--report`) | verified | 2026-12-23 | 2026-12-23 |
| M6a | Table-driven Huffman decoding | verified | 2026-12-23 | 2026-12-23 |
| M6b | Faster Huffman and LZW encoding | verified | 2026-12-23 | 2026-12-23 |
| M7 | Fuzz and truncation tests | planned | | |
| M8 | Benchmark dataset + runner | verified | 2026-12-23 | 2026-12-23 |
| M9 | Optional: Tkinter GUI | planned (optional) | | |
| M10 | Format version 2, LZ77 + Huffman codec | verified | 2026-12-23 | 2026-12-23 |
| M10a | Try only raw and LZ77 by default | verified | 2026-12-23 | 2026-12-23 |
| M11 | Release 0.1.0 preparation | verified on Windows (3.15) and Linux (3.10 to 3.15) | 2026-12-23 | 2026-12-24 |

## Entries

Template:

```
### YYYY-MM-DD — <milestone id>
- Done:
- Tests run / result:
- Problems found:
- Next:
```

### 2026-11-27 — M0
- Done: architecture v1 frozen; documentation structure created (architecture, decision log, progress log, AI assistance log, test plan, benchmark methodology, README, .gitignore).
- Tests run / result: none (no code yet).
- Problems found: file-based archive reading vs in-memory `decompress` — resolved as D16.
- Next: initialise git repository; start M1.

### 2026-11-27 — M1
- Done: `bitweave/bitio.py` (BitWriter, BitReader); `bitweave/archive.py` with exception classes only; `bitweave/__init__.py`; `tests/test_bitio.py`.
- Tests run / result: `py -m unittest discover tests -v` — 21 tests, all OK (Python 3.15).
- Problems found: `ArchiveError` had no home yet — exception classes created in `archive.py` (D22).
- Next: M2.

### 2026-11-27 — M2
- Done: `bitweave/archive.py` (header, block records, `parse_header`, `max_archive_size`, `pack`, `unpack`, `read_archive_file`, `read_input_file`); `bitweave/engine.py` (raw-only `compress`/`decompress`, SHA-256 verify, `BlockInfo`); `tests/test_archive.py`; `tests/test_engine.py`.
- Tests run / result: `py -m unittest discover tests -v` — 66 tests, all OK (21 bitio, 27 archive, 18 engine). *(Split corrected 2026-12-23; first logged as 26/19.)*
- Problems found: none failing. Details recorded in D23. ENG-03/06/07 wait for codecs.
- Next: M3 (Huffman).

### 2026-11-27 — M3
- Done: `bitweave/huffman.py` (frequency count, heap-built tree, canonical codes, v1 body format, strict decoder); `tests/test_huffman.py`. Not integrated into `engine.py` (M5).
- Tests run / result: `py -m unittest discover tests -v` — 97 tests, all OK (31 Huffman).
- Measured (one run, 64 KiB English text): body 37 020 B; encode 0.02 s; decode 0.14 s (~0.47 MB/s).
- Problems found: none failing. `archive.py` and `engine.py` unchanged.
- Next: M4 (LZW).

### 2026-11-27 — M4
- Done: `bitweave/lzw.py` (`encode_codes`, `encode`, `decode`, `max_body_len`); `tests/test_lzw.py`. Not integrated into `engine.py` (M5).
- Tests run / result: first run 116/117 — `test_lzw04` failed on a wrong test assumption (expected code 4095 to be emitted; the last-added entry need not be). Test corrected to check the emit count and code range. Re-run: 117 tests, all OK (20 LZW).
- Measured (one run each, 64 KiB): repetitive English text → 3 606 B, encode 0.004 s, decode 0.001 s; seeded random → 93 146 B (×1.42), encode 0.018 s, decode 0.026 s.
- Problems found: no codec defect. `archive.py`, `engine.py`, `huffman.py` unchanged.
- Next: M5 (adaptive selection).

### 2026-12-23 — M5a repository baseline
- Done: git repository created (branch `main`); stale status text fixed in README, architecture header and test plan; `pyproject.toml` added; D24 recorded.
- Tests run / result: `py -m unittest discover tests` — 117 tests, all OK (Python 3.15.2). No code changed.
- Problems found: M2 test split was logged wrongly (see the M2 entry). Python 3.10 support is a syntax check only, not a test run.
- Next: M5 (adaptive selection).

### 2026-12-23 — M5 adaptive selection
- Done: `engine.py` encodes each block with raw, Huffman and LZW and keeps the smallest body (tie order raw, Huffman, LZW); `force` picks one codec; `decompress` handles all three. `archive.py`, `bitio.py`, `huffman.py`, `lzw.py` and the format are unchanged.
- Tests run / result: `py -m unittest discover tests` — 120 tests, all OK (21 engine, was 18). Python 3.15.2 only.
- Tests changed because they assumed raw-only output: ENG-05, ENG-09, block boundaries, `force` arguments, SHA-256 body mismatch (now forces raw so that only the digest can catch it), unbuilt codec (now a malformed codec body). New: ENG-03, ENG-06, ENG-07.
- One-off checks (not in the suite): four deliberately broken engines (reversed ties, LZW missing, largest picked, decoders swapped) were each caught by the tests. Fuzz outcomes: 1 856 flips rejected by structure checks, 3 440 by SHA-256, 0 accepted.
- Measured (one run each, not a benchmark), complete archive in bytes:

| Input | n | B | Adaptive | Forced Huffman | Forced LZW |
|---|---|---|---|---|---|
| This project's Python source | 56 443 | 64 KiB | 27 730 | 34 970 | 27 730 |
| This project's Markdown docs | 47 399 | 64 KiB | 26 572 | 31 136 | 26 572 |
| `python.exe` | 105 696 | 4 KiB | 72 963 | 80 089 | 85 418 |
| `python.exe` | 105 696 | 64 KiB | 83 584 | 83 814 | 100 086 |
| Seeded random | 262 144 | 64 KiB | 262 217 | 263 385 | 372 515 |

- Observed: smaller blocks helped on the mixed binary and hurt on the docs, so no block size is best for everything.
- Problems found: no engine defect. The suite now takes about 9 s (was 1 s); ENG-09 is 6.6 s of it because flips now run real decoders.
- Next: M6 (CLI).

### 2026-12-23 — M6 command-line tool
- Done: `bitweave/cli.py` (`compress`, `decompress`, `inspect`, `--block-size`, `--report`, `--overwrite`, exit codes 0–4, temp file + rename); `tests/test_cli.py`. No other source file and no format change.
- Tests run / result: 133 tests, all OK (13 CLI), run as six test files in parallel. Python 3.15.2 on Windows only.
- Real-file check: `python.exe`, the architecture document and a 16 MiB mixed file all came back byte-identical through the commands.
- Measured (one run, with the test suite running at the same time, so slower than normal): 16 MiB, compress 11.5 s, decompress 30.9 s.
- Problems found: decompression is slow when blocks use Huffman (1 bit at a time). At this rate a 64 MiB file would take about 2 minutes; that size was not run.
- Not done: installing with `pip` and a short `bitweave` command.
- Next: M7. Its core (every-prefix truncation, bit flips) already exists in the codec, archive and engine tests, so check what is left before adding more.

### 2026-12-23 — M6a faster Huffman decoding
- Done: `huffman.decode` looks up 11 bits at a time instead of reading one bit per call; longer codes use the existing range check. Encoder, body format and validation rules unchanged. The bit-by-bit decoder now lives in `tests/test_huffman.py` as a reference.
- Tests run / result: 134 tests, all OK (32 Huffman). Python 3.15.2 on Windows only.
- One-off checks (not in the suite): 383 725 valid and damaged bodies gave the same result as the committed decoder (36 515 accepted, 347 210 rejected). Five deliberately broken variants were each caught by the tests.
- Measured (median of 5, 64 KiB blocks, nothing else running):

| Input | Before | After |
|---|---|---|
| `python.exe` | 0.38 MB/s | 8.7 MB/s |
| Architecture document (repeated) | 0.49 MB/s | 8.3 MB/s |
| Seeded random | 0.33 MB/s | 9.9 MB/s |

- 16 MiB mixed file, engine only, one run: compress 9.3 s, decompress 1.4 s. The M6 figure (30.9 s) was taken through the CLI with tests running, so the two are not directly comparable.
- Table widths of 9 to 12 bits were within measurement noise of each other; 11 kept.
- Problems found: none. Compression is now the slow side: every block is encoded by all codecs.
- Next: owner's choice of M7, faster encoding, or M8 benchmarks.

### 2026-12-23 — M6b faster encoding
- Done: `huffman.encode` and `lzw.encode` pack a whole block at once instead of calling `BitWriter` per symbol. Output bytes, selection rule and format unchanged.
- Tests run / result: 136 tests, all OK (33 Huffman, 21 LZW). Python 3.15.2 on Windows only.
- One-off checks (not in the suite): 32 814 blocks, plus three 1 MiB blocks, gave bytes identical to the committed encoders. The 16 MiB archive is identical too.
- Measured (median of 9, 64 KiB blocks, nothing else running):

| Input | Huffman | LZW | Adaptive compress |
|---|---|---|---|
| `python.exe` | 20.9 → 4.3 ms | 16.4 → 5.1 ms | 1.87 → 6.83 MB/s |
| Architecture document (repeated) | 19.9 → 4.0 ms | 9.8 → 5.2 ms | 2.24 → 6.99 MB/s |
| Seeded random | 18.7 → 3.5 ms | 19.7 → 5.2 ms | 1.70 → 7.18 MB/s |

- 16 MiB mixed file, engine only, one run each: compress 9.3 → 2.2 s; decompress 1.4 s.
- Problems found: none. Memory not measured: Huffman now holds a block's bits as text, about one byte per output bit, while it encodes that block.
- Next: M7 or M8, owner's choice.

### 2026-12-23 — M8 benchmarks
- Done: `bench/make_dataset.py`, `bench/run_bench.py`, `tests/test_bench.py`; first full run written up in [results-2026-12-23.md](../benchmarks/results-2026-12-23.md). No change to `bitweave/`.
- Tests run / result: 138 tests, all OK (2 new). Python 3.15.2 on Windows only. *(Count corrected; first logged as 139, also in the message of the commit "Add CLI and benchmarks, speed up both codecs".)*
- Benchmark: 13 files × 4 block sizes × 4 modes × 5 runs in about 35 s; every run restored its file; adaptive never larger than a forced mode.
- Main results: overall ratio 2.126 at 64 KiB; adaptive saved 15 to 19 % over the best single codec on the mixed file at 4 to 64 KiB, and nothing or almost nothing on uniform files.
- Dataset differs from the original plan: no Canterbury corpus, because it needs a download (D29).
- Problems found: LZW decoding (5.7 MB/s) is now slower than Huffman decoding. LZW gets worse on large blocks for some files, probably because its dictionary freezes.
- Next: owner's choice.

### 2026-12-23 — Format v2 proposal
- Done: [format-v2-proposal.md](../architecture/format-v2-proposal.md), based on throwaway prototypes. No code or format change.
- Tests run / result: none; no code changed.
- Result: improving LZW was the expected fix, but LZ77 + Huffman gained more than twice as much.
- Next: owner's decision on D30.

### 2026-12-23 — M10 format version 2
- Done: `bitweave/lz77.py`; version 2 in `archive.py`; codec 3 in the engine, CLI and benchmark; shared bitmap, code and bit-packing helpers split out of `huffman.py`; version 1 sample archives saved before any change.
- Tests run / result: 155 tests, all OK (17 new: 15 for LZ77, one for the version rules, one for old archives). Python 3.15.2 on Windows only.
- One-off checks (not in the suite): a separate bit-by-bit decoder written from the proposal agreed on 188 370 valid and damaged bodies; seven deliberately broken variants were each caught; the refactored Huffman decoder agreed with the committed one on 255 425 bodies; worst 1 MiB block tried took 2.4 s to compress.
- Benchmark: [results](../benchmarks/results-2026-12-23-v2.md). Both approved targets met.
- Problems found: one wrong test assumption, no codec defect. Compression with 1 MiB blocks needs about 133 MiB of memory.
- Observed: LZ77 wins almost every compressible block, so Huffman and LZW now cost time and rarely help.
- Next: owner's choice.

### 2026-12-23 — M10a fewer codecs by default
- Done: `engine.DEFAULT_CODECS`, `all_codecs` option, `--all-codecs`; `--report` shows the codecs tried (D31). No format change.
- Tests run / result: 155 tests, all OK; engine and CLI tests now cover both settings. Three wrong defaults, set on purpose, were each caught.
- Measured (median of 5, 64 KiB blocks, benchmark files, both settings in one run): 2.32 → 3.30 MB/s, 30 % less time; overall ratio 2.784 in both.
- The full benchmark was not published again. A single-run pass of it completed with its built-in checks.
- Next: owner's choice.

### 2026-12-23 — M11 release preparation
- Done: Apache 2.0 `LICENSE` and `NOTICE`, version 0.1.0, `bitweave` command, `python -m bitweave`, `--version`, `CHANGELOG.md`, `MANIFEST.in`, install section in the README.
- Tests run / result: 156 tests, all OK (1 new), in the project and against both installed packages.
- Install check: wheel and source package built with setuptools 84.2.1 from a copy of the project, each installed into its own clean environment; compress, inspect and decompress run from another folder with the installed command.
- License text: copied from pip's bundled `distro` package; its terms match two other copies on the same computer.
- Problems found: the source package first lacked `bench/`, which one of its tests needs. Fixed with `MANIFEST.in`.
- Not done: no tag, no push, nothing published. Not tested on Linux, macOS or Python 3.10 to 3.14.
- Next: owner's review, then publishing.

### 2026-12-23 — Linux tests on GitHub
- Done: `.github/workflows/tests.yml` runs the test suite and a real install with a compress and restore round trip on Linux, for Python 3.10 to 3.15, on every push and pull request.
- Tests run / result: **not run on Linux yet**; the first run happens after a push. On Windows, 156 tests pass and the workflow's install step works.
- Next: read the first result, then update the tested versions in the README and D32.

### 2026-12-24 — First push and first Linux run
- Done: the owner pushed the project to https://github.com/Jeakitor/BitWeave.
- Tests run / result: the GitHub run passed on Linux for Python 3.10, 3.11, 3.12, 3.13, 3.14 and 3.15, both the test suite and the install with a compress and restore round trip. Run: https://github.com/Jeakitor/BitWeave/actions/runs/51528257498
- Not tested: macOS, and Windows with Python 3.10 to 3.14.
- Next: owner's review, then the 0.1.0 release.
