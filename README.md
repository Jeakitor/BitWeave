# BitWeave

A lossless file compressor built from scratch, with its own algorithms and archive format (`.bwv`).

The design splits a file into independent blocks, compresses each one with its own LZ77 + Huffman coder, and stores a block as is when that would be smaller. Two simpler codecs, Huffman and LZW, can be tried as well. Per-block choices and costs are reported, so you can see why each codec was picked.

**Early version (0.1.0).** The command-line tool works, but it is pure Python, so large files take a while. Its archives are about as small as gzip's in our tests, but gzip and ZIP are far faster ([comparison](docs/benchmarks/comparison-2026-12-24.md)).

## Status

| Item | Status |
|---|---|
| Bit-level I/O | done |
| Archive format v2 (also reads v1) | done |
| Huffman, LZW and LZ77 + Huffman codecs | done |
| Engine with adaptive block selection | done |
| Command-line tool | done |
| Benchmarks | done for v1 and v2 ([results](docs/benchmarks/results-2026-12-23-v2.md)) |
| Rust version | core and command done, same archives as the Python version; no download yet ([plan](docs/architecture/rust-core-proposal.md)) |
| GUI | not started |

"Done" means implemented with passing tests.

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
rust/                faster Rust version (not in a release yet)
```

Archive: 53-byte header (magic, version, block size, original size, block count, SHA-256), then per block `codec | body_len | body`. Full spec: [version 2](docs/architecture/bitweave-v2.md), which builds on [version 1](docs/architecture/bitweave-v1.md).

## Install

Download the `.whl` file from the [releases page](https://github.com/Jeakitor/BitWeave/releases), then run this in the download folder (`py` on Windows, `python3` on Linux / macOS):

```
py -m pip install bitweave-0.1.0-py3-none-any.whl
```

Or install from a copy of the source, in the project folder:

```
py -m pip install .
```

BitWeave needs nothing besides Python. When installing from source, pip downloads `setuptools` to build it.

## Commands

```
bitweave compress   INPUT OUTPUT [--block-size BYTES] [--report] [--all-codecs] [--overwrite]
bitweave decompress ARCHIVE OUTPUT [--overwrite]
bitweave inspect    ARCHIVE
bitweave --version
```

If the `bitweave` command is not found, use `py -m bitweave` instead. That also works from the project folder without installing.

- `compress` restores the new archive in memory and compares it with the input before writing it.
- An existing output file is left alone unless `--overwrite` is given. The input and output can never be the same file.
- `--report` shows the size each codec reached for each block.
- `--all-codecs` also tries Huffman and LZW alone. It is slower and rarely smaller, but useful with `--report` to compare them.
- `inspect` shows the layout only. Use `decompress` to check that an archive is intact.
- Only file contents are stored: no file name, date or permissions.

Exit codes: 0 success, 1 file or system error, 2 bad arguments, 3 malformed or damaged archive, 4 size limit exceeded, 5 a new archive failed its check (a bug in BitWeave), 130 stopped with Ctrl+C.

### Rust version

The same command as one program that does not need Python. It uses all processor cores. There is no download yet: with [Rust](https://rust-lang.org/tools/install) installed, run `cargo build --release` in the `rust` folder. The program is then `target/release/bitweave`.

On one laptop (12 threads) it compresses a 64 MiB test file in 0.65 seconds and restores it in 0.2, including reading, writing and checking.

Differences from the Python version: options cannot be shortened, system error messages are worded differently, and a hard link to the input may be replaced (the input keeps its data).

## Results so far

13 small files, default settings, one machine:

- Source code: about 4.6 times smaller. Tables: 4.1. Text: 3.5.
- Program files: about 2 times smaller.
- Random or already compressed data: practically unchanged, and never more than 100 bytes larger in this test.
- Compress about 1.5 to 2 MB/s, decompress about 20 MB/s (Python version).
- Against the `gzip` program: the same total size, within 0.1 %. Smaller on source code, tables and long text; larger on program files and mixed data.
- Compared with the Python version, Python's built-in gzip, which is compiled C code, compresses about 45 times as fast and decompresses about 44 times as fast.

The default block size is 256 KiB. Larger blocks give smaller archives but need more memory to compress: about 11 MiB with 64 KiB blocks, 35 MiB with the default and 133 MiB with 1 MiB blocks. Details and limits: [results](docs/benchmarks/results-2026-12-23-v2.md) and [comparison with ZIP and gzip](docs/benchmarks/comparison-2026-12-24.md).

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

The Rust version is checked against the Python one. In the `rust` folder:

```
cargo test
cargo build --release --bins --examples
py tests/compare.py target/release/examples/pipe
```

`tests/test_cli.py` tests the Rust command instead of the Python one if the environment variable `BITWEAVE_PROGRAM` holds its path.

## Requirements

Python 3.10 or newer, standard library only. Tested on Linux with Python 3.10 to 3.15 and on Windows with 3.15; not tested on macOS. Maximum supported input: 64 MiB.

## How it was made

The code, tests and documentation were written by an AI assistant (Claude, through Claude Code), following the owner's requirements and decisions. A full code review by a person has not been done yet.

## License

Apache License 2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).

## Documentation

- [Changelog](CHANGELOG.md)
- [Format v2](docs/architecture/bitweave-v2.md)
- [Architecture v1](docs/architecture/bitweave-v1.md)
- [Decision log](docs/decisions/decision-log.md)
- [Making a release](docs/development/releasing.md)
- [Benchmark methodology](docs/benchmarks/methodology.md)
- [Comparison with ZIP and gzip](docs/benchmarks/comparison-2026-12-24.md)
- History, no longer updated: [progress log](docs/development/progress-log.md), [AI assistance log](docs/development/ai-assistance-log.md), [test plan](docs/testing/test-plan.md)
