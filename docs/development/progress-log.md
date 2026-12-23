# BitWeave — Progress Log

## Current status

| Item | Status |
|---|---|
| Project | BitWeave |
| Architecture | v1 frozen ([bitweave-v1.md](../architecture/bitweave-v1.md)) |
| Implementation | M5 verified (adaptive engine; library only, no CLI) |
| Current milestone | M6 — CLI |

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
| M6 | CLI (`compress`, `decompress`, `inspect`, `--report`) | planned | | |
| M7 | Fuzz and truncation tests | planned | | |
| M8 | Benchmark dataset + runner | planned | | |
| M9 | Optional: Tkinter GUI | planned (optional) | | |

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
