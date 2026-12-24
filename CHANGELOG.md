# Changelog

## 0.1.0 (not released yet)

First version.

- Commands: `compress`, `decompress`, `inspect`.
- Archive format version 2. Version 1 archives from development builds can still be read.
- Codecs written from scratch: LZ77 + Huffman (default), Huffman, LZW, and raw storage.
- Every restored file is checked against a stored SHA-256 value.

Known limits: files up to 64 MiB, only file contents are stored (no name, date or permissions), pure Python speed, tested on Windows with Python 3.15 only.
