# Changelog

## 0.2.0 (in development)

- New `bitweave` command written in Rust: one program that does not need Python and uses all processor cores. It writes the same archives as the Python version, which stays as the reference.

## 0.1.1 (not released yet)

- `compress` checks that the new archive restores the input before writing it. This took about 9 % more time in our test.
- The input and output can no longer be the same file, even with `--overwrite`.
- Ctrl+C prints one short line instead of a long error.
- `lz77.encode` refuses blocks over 1 MiB instead of returning data that cannot be restored. The command and `engine.compress` never sent it such blocks.
- New exit codes: 5 when a new archive fails its check, 130 after Ctrl+C.

## 0.1.0 (2026-12-24)

First version.

- Commands: `compress`, `decompress`, `inspect`.
- Archive format version 2. Version 1 archives from development builds can still be read.
- Codecs written from scratch: LZ77 + Huffman (default), Huffman, LZW, and raw storage.
- Every restored file is checked against a stored SHA-256 value.
- Match search that looks one byte ahead, and 256 KiB blocks by default. Archives are about as small as gzip's in our tests.
- Benchmarks, including a comparison with ZIP and gzip.

Known limits: files up to 64 MiB, only file contents are stored (no name, date or permissions), much slower than gzip, not tested on macOS.
