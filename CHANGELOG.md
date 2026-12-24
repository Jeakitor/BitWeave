# Changelog

## 0.1.0 (2026-12-24)

First version.

- Commands: `compress`, `decompress`, `inspect`.
- Archive format version 2. Version 1 archives from development builds can still be read.
- Codecs written from scratch: LZ77 + Huffman (default), Huffman, LZW, and raw storage.
- Every restored file is checked against a stored SHA-256 value.
- Match search that looks one byte ahead, and 256 KiB blocks by default. Archives are about as small as gzip's in our tests.
- Benchmarks, including a comparison with ZIP and gzip.

Known limits: files up to 64 MiB, only file contents are stored (no name, date or permissions), much slower than gzip, not tested on macOS.
