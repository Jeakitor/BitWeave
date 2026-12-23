# BitWeave — Progress Log

## Current status

| Item | Status |
|---|---|
| Project | BitWeave |
| Architecture | v1 frozen ([bitweave-v1.md](../architecture/bitweave-v1.md)) |
| Implementation | M4 verified (Huffman + LZW codecs, not yet integrated) |
| Current milestone | M5 — adaptive selection |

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
| M5 | Adaptive selection, `BlockInfo`, `force` | planned | | |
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
