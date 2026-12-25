# Changelog

## 0.3.0 (in development)

- The Rust version handles files up to 1 TiB (before: 64 MiB). It works in pieces, so the memory it needs no longer grows with the file: 100 to 150 MiB for files from 63 MiB to 4.25 GiB on one laptop with 12 threads. The archive format is the same, but version 0.2.0 and older refuse archives of files over 64 MiB.
- `compress` checks the new archive by reading it back from the disk.
- Both versions refuse a block that claims more data than it could ever need.

## 0.2.0 (2026-12-25)

- **New program written in Rust.** It does not need Python and uses all processor cores. On one laptop it compresses a 64 MiB file in about 0.6 seconds; the Python version needs about 32 seconds for similar data. (Corrected after the release: the published notes compared two different test files.)
- Ready-made downloads for Windows (x64), Linux (x64) and macOS (Apple chip). They are not signed, so Windows and macOS may warn about an unknown developer. The README explains how to check a download.
- Both versions write the same archives, in the same format as 0.1.0. Old archives still open.
- `compress` checks that the new archive restores the input before writing it.
- The input and output can no longer be the same file, even with `--overwrite`.
- Ctrl+C prints one short line and leaves no unfinished file.
- New exit codes: 5 when a new archive fails its check, 130 after Ctrl+C.
- Python version: `lz77.encode` refuses blocks over 1 MiB instead of returning data that cannot be restored. The command and `engine.compress` never sent it such blocks.

Known limits: files up to 64 MiB, one file per archive, and only file contents are stored (no name, date or permissions). Not tested on Macs with an Intel chip.

## 0.1.0 (2026-12-24)

First version.

- Commands: `compress`, `decompress`, `inspect`.
- Archive format version 2. Version 1 archives from development builds can still be read.
- Codecs written from scratch: LZ77 + Huffman (default), Huffman, LZW, and raw storage.
- Every restored file is checked against a stored SHA-256 value.
- Match search that looks one byte ahead, and 256 KiB blocks by default. Archives are about as small as gzip's in our tests.
- Benchmarks, including a comparison with ZIP and gzip.

Known limits: files up to 64 MiB, only file contents are stored (no name, date or permissions), much slower than gzip, not tested on macOS.
