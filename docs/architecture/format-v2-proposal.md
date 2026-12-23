# Proposal: archive format v2 with an LZ77 + Huffman codec

Status: **approved and implemented**, 2026-12-23. Kept as the record of why; the format itself is specified in [bitweave-v2.md](bitweave-v2.md).

## Summary

- The first benchmark suggested that LZW loses ground because its dictionary fills up and freezes. The plan was to fix that.
- Prototypes confirm the problem, but show a better answer. The best LZW fix makes archives about 9 % smaller. A new codec that combines LZ77 matches with our Huffman coder makes them about 24 % smaller.
- **Recommendation:** leave LZW alone and add the new codec as codec 3 in format version 2. Old archives stay readable.
- **Main cost:** compressing takes roughly 3.5 times as long as now.

## Options measured

Each option was added to the current three codecs, and the smallest result was kept for each block. "Smaller" compares total archive size with v1 at 64 KiB blocks.

| Option | Ratio 4 KiB | 16 KiB | 64 KiB | 256 KiB | Smaller | Smaller, unseen files |
|---|---|---|---|---|---|---|
| Today (v1) | 1.906 | 2.149 | 2.126 | 2.027 | | |
| A. LZW 12-bit, reset when full, codes grow from 8 bits | 2.085 | 2.225 | 2.236 | 2.222 | 5 % | 8 % |
| B. LZW up to 16-bit, codes grow from 8 bits | 2.085 | 2.249 | 2.335 | 2.269 | 9 % | 10 % |
| **C. LZ77 + Huffman** | **2.484** | **2.693** | **2.784** | **2.843** | **24 %** | **28 %** |

- The first five columns use the benchmark dataset. "Unseen files" are seven other files (Python source, text, two binaries, one Markdown file), used only for this check.
- With option C the ratio keeps rising with block size, so the freeze problem is gone.

Ratio per file at 64 KiB:

| File | Today | Option B | Option C |
|---|---|---|---|
| python-docs.txt | 1.960 | 2.350 | 3.139 |
| pydecimal.py | 2.302 | 2.932 | 4.424 |
| pyexpat-library.bin | 1.298 | 1.513 | 2.032 |
| readings.csv | 3.057 | 3.459 | 3.483 |
| mixed.bin | 1.942 | 1.964 | 2.257 |
| idle_256.png | 0.998 | 0.998 | 1.001 |
| random.bin | 1.000 | 1.000 | 1.000 |

**Speed**, all measured in one run on the same blocks:

| Step | MB/s |
|---|---|
| Today, complete adaptive compression | 3.5 |
| Option B, finding codes only | 5.1 |
| Option C, finding matches and code lengths only | 1.4 |

The computer was about twice as slow as during the published benchmark, so only the proportions are useful. Adding option C to today's work gives about 1.0 MB/s against 3.5. The prototype is not optimised.

## How option C works

Repeated text is replaced by "copy L bytes from D bytes back". The remaining bytes and the copy instructions are then Huffman coded with the coder we already have. This is the same general idea as DEFLATE, which ZIP uses. The layout below and the code would be our own, and the files would not be compatible with ZIP.

Matches never reach outside their block, so blocks stay independent.

### Symbols

| Symbol | Meaning | Extra bits |
|---|---|---|
| 0 to 255 | one literal byte | none |
| 256 + a, a = 0 to 8 | match of length L = 4 to 259, where a = bit length of (L − 4) | max(a − 1, 0) |
| distance symbol b = 1 to 20 | distance D = 1 to 1 048 575, where b = bit length of D | b − 1 |

Extra bits are the value without its leading 1 bit. A match is written as length symbol, length extra bits, distance symbol, distance extra bits.

### Body layout

```
lit_bitmap[34] | lit_lengths[k1] | dist_bitmap[3] | dist_lengths[k2] | payload_bit_count u32 LE | payload
```

Bitmaps, code lengths, canonical codes, bit order and padding follow the v1 Huffman rules. `k2` is 0 exactly when the block has no matches.

### Decoder must reject

- everything the v1 Huffman decoder rejects, for both code tables;
- unused bitmap bits that are set, and distance symbol 0;
- a length symbol in a block with no distance table, or a distance table in a block with no length symbol;
- a distance larger than the bytes already produced in this block;
- a match that would pass the block's original length.

Output never exceeds the block length known from the header, so a hostile archive cannot make memory use explode.

### Size bound

The largest valid body becomes `4m + 326` (v1: `4m + 292`), so the version 2 upper bound is `53 + 331·count + 4n`. The promise that adaptive mode never grows a file by more than `53 + 5·⌈n/B⌉` bytes stays true, because raw is still a candidate.

## Format version

- The header and block records keep their layout. Only the version byte changes to 2, and codec 3 becomes valid.
- New BitWeave reads versions 1 and 2, and writes version 2. Codec 3 inside a version 1 archive is rejected.
- Today's BitWeave rejects a version 2 archive with "unsupported version 2", which is clear. No version has been published, so nobody else is affected.

## Decisions needed

| # | Question | Recommendation |
|---|---|---|
| 1 | Which option? | C |
| 2 | Is about 3.5 times slower compression acceptable by default? | Yes. Compare after the real encoder is written, and add a `--fast` option that skips codec 3 only if it is needed |
| 3 | Keep trying LZW in version 2? | Yes, for now. It gains almost nothing once C exists: the only clear win seen was the all-zeros file at 256 KiB. But it costs little next to C, its decoder is needed for v1 archives anyway, and it can be dropped later without a format change |
| 4 | Put other format changes into version 2 as well? | No. Streaming output and per-block checksums also need a format change. If you want either soon, say so now, because it would avoid a version 3 |

The smallest alternative is option A or B alone: less code and faster, for less than half the gain.

## Plan if approved

1. Save a few small v1 archives as test files, so that reading old archives stays proven.
2. Write `bitweave/lz77.py` with its own tests: worked example, edge cases, every rejection rule, bit flips, random round trips.
3. Extend `archive.py` (version 2, codec 3, size bound) and `engine.py`; add codec 3 to `--report` and `inspect`.
4. Run the full benchmark again and publish before and after.
5. Write the v2 specification. The v1 document stays unchanged.

Accept the work only if all of these hold:

- every v1 test archive still restores exactly;
- the overall ratio at 64 KiB is at least 2.6 on the benchmark dataset;
- adaptive compression is at most 5 times slower than v1, measured in the same run;
- all bit-flip and truncation tests end in `ArchiveError` or the original data.

## Limits of this evidence

- The prototypes are throwaway scripts and are not in the repository. Each LZW variant was decoded back, with code widths recalculated by the decoder. For option C the matches were expanded back to the original, but the final bit stream was not written: its size was calculated from the code lengths plus the metadata above.
- The prototype's longest match was 258 bytes, not 259.
- Decompression speed and memory use of option C were not measured.
- The dataset is small, and most of its real files come from one Python installation.
- No comparison with ZIP, gzip or 7-Zip was made.
