# BitWeave

A lossless file compressor built from scratch, with its own algorithms and archive format (`.bwv`).

The design splits a file into independent blocks, encodes each one with a custom Huffman coder, a custom LZW coder and raw storage, and keeps the smallest complete representation. Per-block choices and costs are reported, so you can see why each codec was picked.

**Early version:** the command-line tool works, but it is pure Python, so large files take a while, and it has to be run from the project folder. No comparison with ZIP, gzip or 7-Zip has been run.

## Status

| Item | Status |
|---|---|
| Bit-level I/O | done |
| Archive format v1 (read, write, validate) | done |
| Huffman codec | done |
| LZW codec | done |
| Engine with adaptive block selection | done |
| Command-line tool | done |
| Benchmarks | first run done ([results](docs/benchmarks/results-2026-12-23.md)) |
| GUI | not started |

"Done" means implemented with passing tests. See [progress-log.md](docs/development/progress-log.md).

## Goals

- Implement Huffman and LZW from scratch (no compression libraries).
- Choose the cheapest representation per block, including all metadata.
- Never expand data by more than a small fixed bound: `n + 53 + 5·⌈n/B⌉` bytes.
- Reject malformed archives safely.
- Measure how data type and block size affect results.

## Algorithms

| Codec | Summary |
|---|---|
| Raw | Block stored as-is (fallback) |
| Huffman | Canonical codes; metadata = 32-byte symbol bitmap + code lengths + exact bit count |
| LZW | Fixed 12-bit codes; 4096-entry dictionary that freezes when full |

## Architecture summary

```
bitweave/bitio.py    bit-level writer/reader (MSB-first)
bitweave/huffman.py  canonical Huffman codec
bitweave/lzw.py      12-bit LZW codec
bitweave/archive.py  binary format, validation, bounded file reading, errors
bitweave/engine.py   block splitting, adaptive codec selection, SHA-256 check
bitweave/cli.py      command-line tool
bench/               benchmark dataset and runner
tests/               unittest suite
```

Archive: 53-byte header (magic, version, block size, original size, block count, SHA-256), then per block `codec | body_len | body`. Full spec: [bitweave-v1.md](docs/architecture/bitweave-v1.md).

## Commands

Run from the project folder (`py` on Windows, `python3` on Linux / macOS):

```
py -m bitweave.cli compress   INPUT OUTPUT [--block-size BYTES] [--report] [--overwrite]
py -m bitweave.cli decompress ARCHIVE OUTPUT [--overwrite]
py -m bitweave.cli inspect    ARCHIVE
```

- An existing output file is left alone unless `--overwrite` is given.
- `--report` shows the size every codec reached for each block.
- `inspect` shows the layout only. Use `decompress` to check that an archive is intact.
- Only file contents are stored: no file name, date or permissions.

Exit codes: 0 success, 1 file or system error, 2 bad arguments, 3 malformed or damaged archive, 4 size limit exceeded.

## Results so far

First run, 13 small files, 64 KiB blocks, one machine:

- Text, source code and tables: about 1.9 to 3.1 times smaller.
- Program files: about 1.3 times smaller.
- Random or already compressed data: not reduced, grows by less than 100 bytes.
- Compress about 7 MB/s, decompress about 11 MB/s.

Choosing a codec per block helped most on a file with mixed content (15 % smaller than the best single codec). On uniform files it only matched the best single codec. Details and limits: [results](docs/benchmarks/results-2026-12-23.md).

## Use from Python

```python
from bitweave.engine import compress, decompress

archive, blocks = compress(data)          # data: bytes; blocks: per-block codec and candidate sizes
assert decompress(archive) == data
```

## Running the tests

```
py -m unittest discover tests        # Windows
python3 -m unittest discover tests   # Linux / macOS
```

## Requirements

Python 3.10 or newer (tested on 3.15 only), standard library only. Maximum supported input: 64 MiB.

## Documentation

- [Architecture v1](docs/architecture/bitweave-v1.md)
- [Decision log](docs/decisions/decision-log.md)
- [Progress log](docs/development/progress-log.md)
- [AI assistance log](docs/development/ai-assistance-log.md)
- [Test plan](docs/testing/test-plan.md)
- [Benchmark methodology](docs/benchmarks/methodology.md)
