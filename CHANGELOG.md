# Changelog

## 0.5.0 (2026-12-28)

- **Encryption with a password:** `compress --encrypt`. Contents, names, dates and sizes of the files are hidden, and changes are noticed. It uses the public [age format](https://c2sp.org/age), so the `age` program can decrypt these archives too; the result is a normal archive for BitWeave. **It is new and has not been reviewed by independent experts.** A forgotten password cannot be recovered. [Details](https://github.com/Jeakitor/BitWeave/blob/main/docs/architecture/encryption.md)
- `decompress` and `inspect` ask for the password when they need it. `--password-file` is for scripts.
- Archives without a password are the same as before. The Python version cannot open encrypted ones.
- `decompress` tries again for two seconds when another program, such as a virus scanner, is reading the new file. If an unfinished file cannot be removed, it says so.
- New files are written to the disk completely before they replace older ones.
- The source code has a beta of a GUI, in `rust/gui`. It is not part of the downloads.

Tested on one laptop with an encrypted folder of 4.5 GB: it came back identical, with at most 269 MiB of memory. A password needs 256 MiB of that, and adds about 0.7 seconds each time an archive is made or opened.

Known limits of the encryption: the size of an archive stays visible, and the original files are not deleted. Versions before 0.5.0 call an encrypted archive "not a BitWeave archive". Not tested on Macs with an Intel chip.

## 0.4.0 (2026-12-25)

- **Folders and several files in one archive.** `compress` takes folders or several inputs, and `decompress` restores them into a new folder. Names, dates and empty folders are kept, and on Linux and macOS whether a file is a program.
- `decompress --only NAME` takes one file out of such an archive without restoring the rest.
- `inspect` lists the files in such an archive.
- Links stop `compress`, unless `--skip-links` leaves them out.
- These archives use the new [format version 3](https://github.com/Jeakitor/BitWeave/blob/main/docs/architecture/bitweave-v3.md), which older versions refuse. An archive of a single file is the same as before.
- Tested with a folder of 9,778 files on one laptop: 412 MB became 128 MB in 16 seconds, and restoring took 5. All files came back identical, with their dates.

Safety when restoring: always into a new folder, which gets its name only when every file is checked. Names that could lead out of the folder are refused, and on Windows also names it treats specially.

Known limits: owners, access rights and dates of folders are not stored. The Python version handles 64 MiB in total. Not tested on Macs with an Intel chip.

## 0.3.0 (2026-12-25)

- **Large files:** the program handles files up to 1 TiB (before: 64 MiB). The largest file tested is 4.25 GiB.
- It works in pieces, so memory use hardly grows with the file: 100 to 150 MiB for files from 63 MiB to 4.25 GiB, on one laptop with 12 threads.
- Somewhat faster: a 63 MiB file took 0.59 seconds to compress instead of 0.66, and 0.13 to restore instead of 0.20 (median of 9 runs on one laptop).
- `compress` checks the new archive by reading it back from the disk.
- A block that claims more data than it could ever need is refused, so a prepared archive cannot use up the memory that way.

The archive format is the same. Version 0.2.0 and older, and the Python version, refuse archives of files over 64 MiB.

Known limits: one file per archive, and only file contents are stored (no name, date or permissions). Files of several GB were tested on Windows only. Not tested on Macs with an Intel chip.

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
