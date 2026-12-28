# BitWeave

A lossless compressor for files and folders, built from scratch, with its own algorithms and archive format (`.bwv`).

The design splits a file into independent blocks, compresses each one with its own LZ77 + Huffman coder, and stores a block as is when that would be smaller. Two simpler codecs, Huffman and LZW, can be tried as well. Per-block choices and costs are reported, so you can see why each codec was picked.

**Early version (0.5.0).** Keep your original files. The command is one small program for Windows, Linux and macOS that uses all processor cores. Its archives are about as small as gzip's in our tests ([comparison](docs/benchmarks/comparison-2026-12-24.md)). A slower Python version with the same results serves as the readable reference.

## Status

| Item | Status |
|---|---|
| Bit-level I/O | done |
| Archive format v2 (also reads v1) | done |
| Huffman, LZW and LZ77 + Huffman codecs | done |
| Engine with adaptive block selection | done |
| Command-line tool | done |
| Benchmarks | done for v1 and v2 ([results](docs/benchmarks/results-2026-12-23-v2.md)) |
| Rust version | core and command done, same archives as the Python version ([plan](docs/architecture/rust-core-proposal.md)) |
| Folders and several files per archive | done, from version 0.4.0 on ([format](docs/architecture/bitweave-v3.md)) |
| Encryption with a password | done, from version 0.5.0 on; not independently reviewed ([details](docs/architecture/encryption.md)) |
| GUI | beta, not in the downloads ([how to build it](#gui)) |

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
bitweave/folder.py   format version 3: folders and several files
bitweave/files.py    reading folders from the disk, restoring them safely
bitweave/engine.py   block splitting, adaptive codec selection, SHA-256 check
bitweave/cli.py      command-line tool
bench/               benchmark dataset and runner
tests/               unittest suite
rust/                the Rust version, which the downloads contain; also encryption (src/age.rs)
rust/gui/            the GUI
```

Archive: 53-byte header (magic, version, block size, original size, block count, SHA-256), then per block `codec | body_len | body`. Full spec: [version 2](docs/architecture/bitweave-v2.md), which builds on [version 1](docs/architecture/bitweave-v1.md).

## Install

Download the file for your system from the [releases page](https://github.com/Jeakitor/BitWeave/releases) and unpack it. There is nothing to install: run the program in a terminal in that folder.

| System | File |
|---|---|
| Windows (x64) | `bitweave-0.5.0-windows-x64.zip` |
| Linux (x64) | `bitweave-0.5.0-linux-x64.tar.gz` |
| macOS (Apple chip) | `bitweave-0.5.0-macos-arm64.tar.gz` |

```
.\bitweave.exe --version     # Windows
./bitweave --version         # Linux / macOS
```

**Check the download.** The release has a file `SHA256SUMS`. This must print the same value as the line for your file (capital or small letters do not matter):

```
Get-FileHash bitweave-0.5.0-windows-x64.zip            # Windows PowerShell
sha256sum bitweave-0.5.0-linux-x64.tar.gz              # Linux
shasum -a 256 bitweave-0.5.0-macos-arm64.tar.gz        # macOS
```

**Warning about an unknown developer.** The programs are not signed, so Windows or macOS may stop them at first. If the value above matches, you can allow the program: on Windows with *More info → Run anyway*, on macOS under *System Settings → Privacy & Security*. You can also build it yourself, see below.

### Other ways

- **Build the Rust version:** with [Rust](https://rust-lang.org/tools/install) installed, run `cargo build --release` in the `rust` folder. The program is then `target/release/bitweave`.
- **Python version:** `py -m pip install .` in the project folder (`python3` on Linux / macOS). It needs nothing besides Python 3.10 or newer; pip downloads `setuptools` to build it.

## Commands

```
bitweave compress   INPUT... OUTPUT [--encrypt] [--block-size BYTES] [--report]
                    [--all-codecs] [--skip-links] [--overwrite]
bitweave decompress ARCHIVE OUTPUT [--only NAME] [--overwrite]
bitweave inspect    ARCHIVE
bitweave --version
```

For the Python version, `py -m bitweave` works everywhere, and in the project folder also without installing.

- `compress` restores the new archive and compares checksums before the file gets its name.
- An existing output file is left alone unless `--overwrite` is given. The last name is always the output: `compress a.txt b.txt --overwrite` replaces `b.txt` with an archive. The input and output can never be the same file.
- `--report` shows the size each codec reached for each block.
- `--all-codecs` also tries Huffman and LZW alone. It is slower and rarely smaller, but useful with `--report` to compare them.
- `inspect` shows the layout, or the list of files, only. Use `decompress` to check that an archive is intact.
- For a single file, only its contents are stored: no name, date or permissions.

### Folders and several files

From version 0.4.0 on. Older versions refuse these archives.

```
bitweave compress   my-folder backup.bwv
bitweave compress   my-folder notes.txt backup.bwv     # the last name is always the archive
bitweave decompress backup.bwv restored                # always creates a new folder
bitweave decompress backup.bwv photo.jpg --only pictures/photo.jpg
```

- **Stored:** names, contents, dates of the last change, empty folders, and on Linux and macOS whether a file is a program. **Not stored:** owners, access rights, hidden and read-only marks, dates of folders.
- A single folder is stored without its own name. Several inputs are stored each under their own name.
- Nothing is left out silently: a file that cannot be read stops `compress`, and so does a link. `--skip-links` leaves links out and says how many.
- `decompress` never writes into an existing folder, not even with `--overwrite`. The folder gets its name only when every file is restored and checked.
- Names that Windows cannot store or treats specially, such as `NUL` or `C:\x`, are refused there before anything is written.
- `--only` takes out one file, named as `inspect` shows it, without restoring the rest. It checks only the parts that hold this file.
- With several inputs or a folder, `--overwrite` replaces only a BitWeave archive.

### Encryption

From version 0.5.0 on, and only in the Rust version.

```
bitweave compress   my-folder backup.bwv --encrypt     # asks for a password twice
bitweave decompress backup.bwv restored                # asks for it
```

- Contents, names, dates and sizes of the files are hidden, and changes to the archive are noticed. Its total size stays visible.
- **A forgotten password cannot be recovered.** The original files are not deleted.
- **It is new and has not been reviewed by independent experts.** It uses the public [age format](https://c2sp.org/age) instead of a method of our own, but mistakes are possible. [What it protects against and what not](docs/architecture/encryption.md).
- `--password-file FILE` reads the password from a file, for scripts.

Exit codes: 0 success, 1 file or system error, 2 bad arguments, 3 malformed or damaged archive or wrong password, 4 size limit exceeded, 5 a new archive failed its check (a bug in BitWeave), 130 stopped with Ctrl+C.

### GUI

A beta, not in the downloads. Its design will change. In the `rust/gui` folder, with [Rust](https://rust-lang.org/tools/install) installed:

```
cargo run --release
```

It compresses files and folders that you add or drop on the window, with or without a password, and opens archives: list the files, find one by name, take out one or all. It does the same as the command and uses the same code. So far, only the Windows version has been tried.

### Rust and Python version

On one laptop (12 threads) the Rust version compresses a 64 MiB test file in 0.65 seconds and restores it in 0.2, including reading, writing and checking. It works in pieces, so memory use hardly grows with the file: 100 to 150 MiB for files from 63 MiB to 4.25 GiB in our tests.

Differences from the Python version: files over 64 MiB work, options cannot be shortened, system error messages are worded differently, and a hard link to the input may be replaced (the input keeps its data).

## Results so far

13 small files, default settings, one machine:

- Source code: about 4.6 times smaller. Tables: 4.1. Text: 3.5.
- Program files: about 2 times smaller.
- Random or already compressed data: practically unchanged, and never more than 100 bytes larger in this test.
- Compress about 1.5 to 2 MB/s, decompress about 20 MB/s (Python version).
- Against the `gzip` program: the same total size, within 0.1 %. Smaller on source code, tables and long text; larger on program files and mixed data.
- Compared with the Python version, Python's built-in gzip, which is compiled C code, compresses about 45 times as fast and decompresses about 44 times as fast.

The default block size is 256 KiB. Larger blocks give smaller archives but need more memory to compress. In the Python version: about 11 MiB with 64 KiB blocks, 35 MiB with the default and 133 MiB with 1 MiB blocks. Details and limits: [results](docs/benchmarks/results-2026-12-23-v2.md) and [comparison with ZIP and gzip](docs/benchmarks/comparison-2026-12-24.md).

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
py tests/age_check.py target/release/examples/pipe
```

For the GUI, run `cargo test --profile quick` in the `rust/gui` folder.

`tests/test_cli.py` tests the Rust command instead of the Python one if the environment variable `BITWEAVE_PROGRAM` holds its path.

## Requirements

- **Downloads:** none. Tested on current versions of Windows, Ubuntu Linux and macOS (Apple chip).
- **Python version:** Python 3.10 or newer, standard library only. Tested on Linux with Python 3.10 to 3.15 and on Windows with 3.15.
- Maximum supported input: 1 TiB (largest file tested: 4.25 GiB, on Windows). Python version: 64 MiB. For folders, all files together count, and at most 1,048,576 files.

## How it was made

The code, tests and documentation were written by an AI assistant (Claude, through Claude Code), following the owner's requirements and decisions. A full code review by a person has not been done yet.

## License

Apache License 2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).

## Documentation

- [Changelog](CHANGELOG.md)
- [Format v3, for folders](docs/architecture/bitweave-v3.md)
- [Encryption](docs/architecture/encryption.md)
- [Format v2, for single files](docs/architecture/bitweave-v2.md)
- [Architecture v1](docs/architecture/bitweave-v1.md)
- [Decision log](docs/decisions/decision-log.md)
- [Making a release](docs/development/releasing.md)
- [Benchmark methodology](docs/benchmarks/methodology.md)
- [Comparison with ZIP and gzip](docs/benchmarks/comparison-2026-12-24.md)
- History, no longer updated: [progress log](docs/development/progress-log.md), [AI assistance log](docs/development/ai-assistance-log.md), [test plan](docs/testing/test-plan.md)
