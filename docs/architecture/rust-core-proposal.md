# Plan: a Rust version of BitWeave

Status: accepted by the owner, 2026-12-24 (D36). Steps 1 and 2 are done. Step 3: GitHub builds the downloads from version 0.2.0 on ([how](../development/releasing.md)); winget and `pip` are left for later. Step 4 is part of 0.3.0. Of step 5, folders are part of 0.4.0 and encryption of 0.5.0 (D40).

## Result of step 1

The library in `rust/` writes the same bytes as the Python version and gives the same error messages for damaged archives. Measured like the speed test below, but with SHA-256 and the archive format included, on 1 thread: 45 MB/s to compress and 294 MB/s to decompress.

## Result of step 2

The `bitweave` command in Rust passes the same command-line tests as the Python one and prints the same results. It is one file of 1.4 MB. Median of 3 to 5 runs on one Windows laptop with 12 threads, including starting, reading, checking and writing:

| Input | Compress | Memory | Decompress | Memory |
|---|---|---|---|---|
| Source code, 5 MB | 0.058 s | 43 MiB | 0.022 s | 15 MiB |
| Mixed, 64 MiB | 0.65 s | 170 MiB | 0.20 s | 105 MiB |
| Random, 64 MiB | 1.21 s | 214 MiB | 0.22 s | 150 MiB |

Ctrl+C stops it with exit code 130 and removes the unfinished file, as in the Python version.

The rest of this page is the plan as it was accepted.

## Why

BitWeave's archives are about as small as gzip's, but Python makes it slow, and it needs Python installed. Finding repeats alone takes about 90 % of the compression time.

## Speed test

A throwaway Rust version of the LZ77 codec, without any outside package, gave exactly the same bytes as the Python version for all 4,877 blocks compared. One Windows laptop, 256 KiB blocks, median of 5 runs (Python version: one run).

| 5 MB of Python source code | Compress | Decompress |
|---|---|---|
| BitWeave in Python | 1.5 MB/s | 19 MB/s |
| Rust, 1 thread | 53 MB/s | 437 MB/s |
| Rust, 4 threads | 148 MB/s | 1251 MB/s |
| Rust, 8 threads | 203 MB/s | 1684 MB/s |
| Python's gzip, level 6 (compiled C, 1 thread) | 73 MB/s | 756 MB/s |

The Rust numbers cover only the codec. The finished program also has to read files, calculate SHA-256 and check each new archive, so it will be somewhat slower.

## Options

| | A: only the slow parts in Rust | B: the whole core in Rust |
|---|---|---|
| Users need Python | yes | no |
| Install | `pip`, one package file per system | one program file per system, `pip` possible later |
| Rust code to write | about 250 lines | about 800 lines (estimate) |
| Later GUI | has to bring Python along | can use the core directly |

**Recommendation: B.** Option A fixes the speed but not the installing. The slow parts are already most of the difficult code, so B is not much harder.

The Python version stays in the repository as the readable reference. Both versions are tested against each other.

## Steps

1. **Core library:** codecs, archive format and engine in Rust. Done when it gives the same bytes as Python, passes the same damage tests, and reads version 1 and 2 archives.
2. **Command line:** the same commands, options and exit codes, using several processor cores. Done when the existing command-line tests pass against it.
3. **Installing:** GitHub builds and tests the program for Windows, Linux and macOS and attaches it to each release. After that, look at winget and `pip`.
4. **Large files:** process files in pieces instead of loading them whole, raise the 64 MiB limit, and test files of several GB. Built 2026-12-25 (D38).
5. **Later, with the GUI:** folders and several files in one archive, then encryption. [Plan for folders](format-v3-proposal.md), accepted 2026-12-25.

The file format does not change in steps 1 to 3.

## Risks

- **Two versions to maintain.** The byte-for-byte tests catch differences. New features go into Rust first.
- **Deliberately nasty input.** The fast search table can be made slow on purpose. The real version needs a limit on search steps, and a test for it.
- **Windows warnings.** Windows may warn about downloaded programs that are not signed. Signing certificates usually cost money.
- **Review.** This is new code written with an AI assistant. It needs its own review.

## Outside packages

- **SHA-256:** Rust has none built in. Proposed: the `sha2` package. It is a checksum, not a compression method.
- **Encryption (step 5):** only well-known, reviewed packages. Home-made encryption is not safe, so the "own algorithms" rule should cover compression only.
