# BitWeave

A transparent workbench for investigating lossless compression.

BitWeave splits a file into independent blocks. It encodes each block with a custom Huffman coder, a custom LZW coder and raw storage, then keeps the smallest complete representation. It shows the per-block choices and costs, so a learner can see how data patterns, block size and metadata overhead affect compression.

BitWeave does not aim to beat ZIP, 7-Zip or other established formats.

## Status

| Item | Status |
|---|---|
| Architecture | v1 frozen |
| Implementation | **not started** |
| Current milestone | documentation and repository setup |

Everything below describes the **planned** design. See [progress-log.md](docs/development/progress-log.md).

## Goals

- Implement Huffman and LZW from scratch (no compression libraries).
- Choose the cheapest representation per block, including all metadata.
- Never expand data by more than a small fixed bound: `n + 53 + 5·⌈n/B⌉` bytes.
- Reject malformed archives safely.
- Measure how data type and block size affect results.

## Algorithms (planned)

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
bitweave/engine.py   block splitting and adaptive selection
bitweave/cli.py      command-line interface
bench/               dataset generation and benchmark runner
tests/               unittest suite
```

Archive: 53-byte header (magic, version, block size, original size, block count, SHA-256), then per block `codec | body_len | body`. Full spec: [bitweave-v1.md](docs/architecture/bitweave-v1.md).

## Planned commands

```
python -m bitweave.cli compress   INPUT OUTPUT [--block-size BYTES] [--report]
python -m bitweave.cli decompress ARCHIVE OUTPUT
python -m bitweave.cli inspect    ARCHIVE
python -m unittest discover tests
```

## Requirements

Python 3 standard library only. Maximum supported input: 64 MiB.

## Documentation

- [Architecture v1](docs/architecture/bitweave-v1.md)
- [Decision log](docs/decisions/decision-log.md)
- [Progress log](docs/development/progress-log.md)
- [AI assistance log](docs/development/ai-assistance-log.md)
- [Test plan](docs/testing/test-plan.md)
- [Benchmark methodology](docs/benchmarks/methodology.md)
