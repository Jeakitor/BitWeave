# BitWeave — Benchmark Methodology

Status: **in use**. Latest results: [format version 2](results-2026-12-23-v2.md). Earlier: [version 1](results-2026-12-23.md). Against ZIP and gzip: [comparison](comparison-2026-12-24.md).

Run from the project folder (about 90 s on the first machine):

```
py -m bench.make_dataset
py -m bench.run_bench
```

## 1. Questions

| ID | Question | Output |
|---|---|---|
| Q1 | How often does each codec win a block, by data category × block size? | Codec counts and percentages per category × B |
| Q2 | For each B, how does the complete adaptive archive compare with forced-raw, forced-Huffman and forced-LZW? | A, R, S per file × B × mode |
| Q3 | What encode-time cost does adaptive selection add over each forced mode? | Median encode/decode time per file × B × mode |

## 2. Dataset

All files ≤ 64 MiB; prefer small files (measure throughput first).

| Category | Source |
|---|---|
| Text | Python help text and IDLE news, from the local Python installation |
| Source code | `_pydecimal.py` and `typing.py` from the Python standard library |
| Structured / tabular | Seeded generated CSV |
| Uncompressed binary | The Python executable and the `pyexpat` library |
| Repetitive | Seeded generated: all zeros; repeated short phrase |
| Random (incompressible) | Seeded generated random bytes |
| Already compressed | One PNG from IDLE |
| Mixed | Seeded concatenation: CSV + random + zeros |
| Empty | 0-byte file |

- Generated files come from `bench/make_dataset.py` with fixed seeds, so they can be reproduced exactly.
- Files from the Python installation differ between Python versions and systems. Compare SHA-256 values before comparing results.
- Canterbury corpus: not used yet (D29). It needs a download, and would make results comparable with published ones.
- Record SHA-256 of every dataset file with the results.

## 3. Modes and block sizes

- Modes: adaptive (the default: raw and LZ77, see D31), `force=0` (raw), `force=1` (Huffman), `force=2` (LZW), `force=3` (LZ77).
- Block sizes: 4, 16, 64, 256 KiB. Default product setting is 256 KiB (D34).
- Total runs: files × 4 B × 5 modes.

## 4. Metrics

n = original size, A = complete archive size in bytes (header, block headers, metadata and payload).

- Compression ratio `R = n / A` (higher is better; R < 1 means growth).
- Space saved `S = 100 · (1 − A/n)` % (may be negative).
- Empty file: A = 53; R and S reported as `n/a`.
- Codec counts per run from `BlockInfo`.

## 5. Timing

- Engine-only: time `engine.compress` and `engine.decompress` on in-memory bytes. File I/O excluded.
- Clock: `time.perf_counter`.
- 5 measured runs per file × B × mode; report the **median**.
- Record machine, OS, CPU and Python version with every result set.
- Close other heavy programs; run on mains power if a laptop.
- Throughput (MB/s = n / median time) is reported as a measured characteristic, with no pass/fail threshold.
- Next to C-based tools, always say that BitWeave is pure Python (section 9).

## 6. Aggregation

- Always report per-file results first.
- Aggregate ratio over a group: `Σn / ΣA`. Never the mean of per-file ratios.
- Empty files excluded from aggregates (still listed per file).
- Codec frequency (Q1): blocks won by each codec ÷ total blocks, per category × B.

## 7. Interpreting results fairly

- Adaptive ≤ forced raw and forced LZ77 at the same B is guaranteed by construction (S3, as changed by D31). It is a check, not a finding.
- Findings are: how large the gain is, on which categories, how it changes with B, and the time cost.
- Small or zero gains are valid results and must be reported.

## 8. Output

`bench/run_bench.py` writes one CSV row per file × B × mode:

```
file, category, sha256, n, B, mode, A, R, S, blocks, raw_blocks, huffman_blocks, lzw_blocks, lz77_blocks, encode_median_s, decode_median_s
```

It also writes `summary.md` (tables for Q1 to Q3) and `environment.txt`. All three replace the previous run and are kept out of version control (see `.gitignore`); copy final result tables into documentation when reporting.

## 9. Comparison with ZIP and gzip

`py -m bench.compare` runs BitWeave (64 and 256 KiB blocks), gzip and ZIP (levels 6 and 9) on the same dataset and prints the tables.

- Complete file sizes, including headers. Timing as in section 5, totals as in section 6.
- Every tool's output is decompressed and checked against the original.
- gzip and ZIP come from Python's standard library and are used for measuring only. A test checks that the `bitweave` package never imports a compression library.
- Report the zlib version. zlib and zlib-ng give different sizes at the same level.
