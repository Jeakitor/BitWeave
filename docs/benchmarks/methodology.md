# BitWeave — Benchmark Methodology

Status: **planned**. No benchmarks run yet.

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
| Text | Canterbury corpus text files |
| Source code | Canterbury corpus source files |
| Structured / tabular | Seeded generated CSV |
| Uncompressed binary / image | Canterbury corpus binary files |
| Repetitive | Seeded generated: all zeros; repeated short phrase |
| Random (incompressible) | Seeded generated random bytes |
| Already compressed | One PNG or JPEG |
| Mixed | Seeded concatenation: text + random + zeros |
| Empty | 0-byte file |

- Generated files come from `bench/make_dataset.py` with fixed seeds, so they can be reproduced exactly.
- Canterbury corpus: redistribution in the repository not yet decided; otherwise document download steps and file checksums.
- Record SHA-256 of every dataset file with the results.

## 3. Modes and block sizes

- Modes: adaptive, `force=0` (raw), `force=1` (Huffman), `force=2` (LZW).
- Block sizes: 4, 16, 64, 256 KiB. Default product setting is 64 KiB.
- Total runs: files × 4 B × 4 modes.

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
- Pure-Python timings are not compared with C-based tools.

## 6. Aggregation

- Always report per-file results first.
- Aggregate ratio over a group: `Σn / ΣA`. Never the mean of per-file ratios.
- Empty files excluded from aggregates (still listed per file).
- Codec frequency (Q1): blocks won by each codec ÷ total blocks, per category × B.

## 7. Interpreting results fairly

- Adaptive ≤ every forced mode at the same B is guaranteed by construction (S3). It is a check, not a finding.
- Findings are: how large the gain is, on which categories, how it changes with B, and the time cost.
- Small or zero gains are valid results and must be reported.
- No comparison with ZIP, 7-Zip or zlib (zlib reference deferred; would need teacher confirmation).

## 8. Output

`bench/run_bench.py` writes one CSV row per file × B × mode:

```
file, category, sha256, n, B, mode, A, R, S, blocks, raw_blocks, huffman_blocks, lzw_blocks, encode_median_s, decode_median_s
```

Generated CSVs are kept out of version control (see `.gitignore`); copy final result tables into documentation when reporting.
