# BitWeave

A lossless file compressor built from scratch, with its own algorithms and archive format (`.bwv`).

The design splits a file into independent blocks, compresses each one with its own LZ77 + Huffman coder, and stores a block as is when that would be smaller. Two simpler codecs, Huffman and LZW, can be tried as well. Per-block choices and costs are reported, so you can see why each codec was picked.

**Early version:** version 0.1.0 is not released yet. The command-line tool works, but it is pure Python, so large files take a while. No comparison with ZIP, gzip or 7-Zip has been run.

## Status

| Item | Status |
|---|---|
| Bit-level I/O | done |
| Archive format v2 (also reads v1) | done |
| Huffman, LZW and LZ77 + Huffman codecs | done |
| Engine with adaptive block selection | done |
| Command-line tool | done |
| Benchmarks | done for v1 and v2 ([results](docs/benchmarks/results-2026-12-23-v2.md)) |
| GUI | not started |

"Done" means implemented with passing tests. See [progress-log.md](docs/development/progress-log.md).

## Goals

- Implement Huffman, LZW and LZ77 from scratch (no compression libraries).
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
| LZ77 + Huffman | Repeats within the block become "copy L bytes from D back", then Huffman coding. Wins most blocks |

## Architecture summary

```
bitweave/bitio.py    bit-level writer/reader (MSB-first)
bitweave/huffman.py  canonical Huffman codec
bitweave/lzw.py      12-bit LZW codec
bitweave/lz77.py     LZ77 + Huffman codec
bitweave/archive.py  binary format, validation, bounded file reading, errors
bitweave/engine.py   block splitting, adaptive codec selection, SHA-256 check
bitweave/cli.py      command-line tool
bench/               benchmark dataset and runner
tests/               unittest suite
```

Archive: 53-byte header (magic, version, block size, original size, block count, SHA-256), then per block `codec | body_len | body`. Full spec: [version 2](docs/architecture/bitweave-v2.md), which builds on [version 1](docs/architecture/bitweave-v1.md).

## Install

From the project folder (`py` on Windows, `python3` on Linux / macOS):

```
py -m pip install .
```

BitWeave itself needs nothing else. Pip downloads `setuptools` to build it.

## Commands

```
bitweave compress   INPUT OUTPUT [--block-size BYTES] [--report] [--all-codecs] [--overwrite]
bitweave decompress ARCHIVE OUTPUT [--overwrite]
bitweave inspect    ARCHIVE
bitweave --version
```

If the `bitweave` command is not found, use `py -m bitweave` instead. That also works from the project folder without installing.

- An existing output file is left alone unless `--overwrite` is given.
- `--report` shows the size each codec reached for each block.
- `--all-codecs` also tries Huffman and LZW alone. It is slower and rarely smaller, but useful with `--report` to compare them.
- `inspect` shows the layout only. Use `decompress` to check that an archive is intact.
- Only file contents are stored: no file name, date or permissions.

Exit codes: 0 success, 1 file or system error, 2 bad arguments, 3 malformed or damaged archive, 4 size limit exceeded.

## Results so far

13 small files, 64 KiB blocks, one machine:

- Source code: about 4.1 times smaller. Tables: 3.5. Text: 3.0.
- Program files: about 2 times smaller.
- Random or already compressed data: practically unchanged, and never more than 100 bytes larger in this test.
- Compress about 2 to 3 MB/s, decompress about 13 to 15 MB/s.

Large blocks need more memory: about 133 MiB to compress with 1 MiB blocks, 11 MiB with the default. Details and limits: [results](docs/benchmarks/results-2026-12-23-v2.md).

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

Python 3.10 or newer, standard library only. Tested on Linux with Python 3.10 to 3.15 and on Windows with 3.15; not tested on macOS. Maximum supported input: 64 MiB.

## License

Apache License 2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).

## Documentation

- [Changelog](CHANGELOG.md)
- [Format v2](docs/architecture/bitweave-v2.md)
- [Architecture v1](docs/architecture/bitweave-v1.md)
- [Decision log](docs/decisions/decision-log.md)
- [Progress log](docs/development/progress-log.md)
- [AI assistance log](docs/development/ai-assistance-log.md)
- [Test plan](docs/testing/test-plan.md)
- [Benchmark methodology](docs/benchmarks/methodology.md)
