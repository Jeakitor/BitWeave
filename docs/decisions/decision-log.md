# BitWeave — Decision Log

Format: one entry per decision. Status is `accepted`, `deferred` or `superseded`.
New decisions go at the bottom with the next number. Do not edit accepted entries; supersede them.

---

### D01 — Independent fixed-size blocks
- **Date:** 2026-11-27 · **Status:** accepted
- **Decision:** Split input into blocks of B bytes (last block shorter). Each block encoded independently; codec state reset per block.
- **Rationale:** Enables per-block codec choice, bounds memory per block, keeps decoder simple.
- **Trade-off:** Codecs lose cross-block context (LZW dictionary, Huffman statistics). Measured in Q2.

### D02 — Default block size 64 KiB; sweep 4/16/64/256 KiB
- **Date:** 2026-11-27 · **Status:** accepted
- **Rationale:** Huffman metadata (up to 292 bytes) is significant at 4 KiB and negligible at 64 KiB. Sweep turns this trade-off into a finding.
- **Allowed range:** 1024 ≤ B ≤ 1 048 576.

### D03 — Adaptive selection by actual serialised size
- **Date:** 2026-11-27 · **Status:** accepted
- **Decision:** Encode every candidate; keep the smallest `len(body)`. Tie order raw → Huffman → LZW.
- **Rationale:** Exact by construction; no estimate bugs. Tie order prefers cheapest decode.
- **Consequence:** "Adaptive ≤ every forced mode" is a correctness property (S3), not an evaluation finding.

### D04 — Raw fallback always a candidate
- **Date:** 2026-11-27 · **Status:** accepted
- **Rationale:** Guarantees bounded expansion `A ≤ n + 53 + 5·⌈n/B⌉` (S2). Never assumes compression helps.

### D05 — Canonical Huffman, bitmap + lengths metadata
- **Date:** 2026-11-27 · **Status:** accepted
- **Options compared (k distinct symbols):** serialised tree ≈ (10k−1)/8 B; sparse pairs 1+2k B; bitmap + lengths 32+k B; dense 4-bit lengths 128 B (needs length limit ≤ 15).
- **Decision:** 32-byte presence bitmap + one length byte per present symbol.
- **Rationale:** No tree in the decoder; deterministic; no length-limiting algorithm needed (L ≤ 32 bound); canonical codes are explainable. Serialised tree slightly smaller but harder to validate.

### D06 — Deterministic Huffman tie-breaking
- **Date:** 2026-11-27 · **Status:** accepted
- **Decision:** Heap entries `(freq, min_symbol, node)`.
- **Rationale:** `min_symbol` is unique per subtree, so ties resolve without comparing nodes; output reproducible.

### D07 — Explicit Huffman `payload_bit_count` (u32)
- **Date:** 2026-11-27 · **Status:** accepted
- **Decision:** Body = `bitmap | lengths | payload_bit_count | payload`.
- **Rationale:** Explicit payload boundary; enables bound checks before decoding (`m·minL ≤ bits ≤ m·maxL`) and exact consumption check.
- **Cost:** 4 bytes per Huffman block. Redundant on valid archives (decoding m symbols already fixes the boundary); accepted for clarity and validation.

### D08 — Two-sided canonical decode check
- **Date:** 2026-11-27 · **Status:** accepted
- **Decision:** Accept code only if `count[L] > 0 and first_code[L] <= code < first_code[L] + count[L]`.
- **Rationale:** One-sided `code − first < count` accepts negative offsets; Python negative indexing would return a wrong symbol silently.

### D09 — Fixed-width 12-bit LZW, 4096 entries, freeze when full
- **Date:** 2026-11-27 · **Status:** accepted
- **Rationale:** Simplest synchronised design; no CLEAR code needed because blocks reset the dictionary.
- **Trade-off:** 1.5 bytes per unmatched byte; random data expands 50% (raw fallback catches it).
- **Deferred:** variable-width codes (9→12 bits), CLEAR code.

### D10 — LZW encoder dictionary holds extensions only
- **Date:** 2026-11-27 · **Status:** accepted
- **Decision:** Empty dict `(prefix_code, next_byte) -> new_code`; codes 0–255 are byte values implicitly.
- **Rationale:** No unused entries; O(1) lookups with tuple keys (no growing byte-string keys).

### D11 — Strict LZW decoder
- **Date:** 2026-11-27 · **Status:** accepted
- **Decision:** `bytearray` output with `extend`; reject an entry that would exceed m before extending; reject invalid/incomplete streams; require exact length; require final padding ∈ {0, 4} bits, all zero.

### D12 — Archive format v1
- **Date:** 2026-11-27 · **Status:** accepted
- **Decision:** 53-byte header (magic, version, B, n, block_count, SHA-256); blocks of `codec u8 | body_len u32 | body`. Little-endian, MSB-first bits, zero padding.
- **Rationale:** Minimal, fully validatable.

### D13 — Per-block original length derived, not stored
- **Date:** 2026-11-27 · **Status:** accepted
- **Rationale:** Derivable from B and n; a stored copy adds only a disagreement failure mode. Saves 4 bytes per block.

### D14 — SHA-256 of original content in header
- **Date:** 2026-11-27 · **Status:** accepted
- **Meaning:** Verifies reconstructed content against the stored digest. Detects accidental corruption. Not authentication.
- **Consequence:** Not every byte change is detected — a change that still decodes to correct content is accepted (S4 wording).

### D15 — 64 MiB original-size limit; separate `SizeLimitError`
- **Date:** 2026-11-27 · **Status:** accepted
- **Rationale:** Whole-file in-memory design; bounds memory. Oversized input is unsupported, not malformed, so a distinct error.

### D16 — File-based archive read separated from in-memory decoder
- **Date:** 2026-11-27 · **Status:** accepted
- **Problem:** `decompress(archive: bytes)` needs the full archive in memory, but size checks must happen before a large read.
- **Decision:** `archive.read_archive_file(path)`: stat size → read 53-byte header → `parse_header` → check `53 + 5·count ≤ size ≤ 53 + 297·count + 4n` → read remainder (short read → `ArchiveError`) → return bytes. `engine.decompress(bytes)` unchanged and re-validates. Same for input: `read_input_file` checks stat size before reading.
- **Rationale:** Bounded reads for the CLI; pure in-memory API kept for unit tests; engine stays I/O-free.

### D17 — Atomic output writes
- **Date:** 2026-11-27 · **Status:** accepted
- **Decision:** Write to a temp file in the target directory, then `os.replace`; delete temp on error.
- **Rationale:** No partial output files (S4).

### D18 — Ratio convention `R = n / A`; empty file A = 53, R/S `n/a`
- **Date:** 2026-11-27 · **Status:** accepted
- Aggregates use `Σn / ΣA`; empty files excluded from aggregates.

### D19 — CLI essential; Tkinter optional
- **Date:** 2026-11-27 · **Status:** accepted
- **Rationale:** CLI is testable and scriptable for benchmarks. Tkinter (stdlib) only after the engine works, as a thin layer. No web stack.

### D20 — Standard library only; `unittest`
- **Date:** 2026-11-27 · **Status:** accepted
- **Rationale:** No dependency installs; avoids any compression library.

### D21 — Deferred features
- **Date:** 2026-11-27 · **Status:** deferred
- Archive-level checksum (v2): +32 bytes; S2 bound would become `n + 85 + 5·⌈n/B⌉`; detects accidental changes to archive bytes; still not authentication.
- Variable-width LZW codes; CLEAR code.
- Automatic block-size selection; streaming I/O.
- zlib reference line in benchmarks (done later as the ZIP and gzip comparison, D33).

### D22 — bitio error and boundary rules (M1)
- **Date:** 2026-11-27 · **Status:** accepted
- **Decision:**
  - Exception classes live in `archive.py` (as specified); created in M1 with the classes only. `bitio` imports `ArchiveError` from it; `archive` must never import `bitio` or the codecs (avoids a cycle).
  - `BitReader(data, nbits)` requires `len(data) == ⌈nbits/8⌉` exactly → else `ArchiveError` (nbits normally comes from archive data). Padding bits are never readable.
  - Programmer misuse (bad widths, out-of-range values, wrong types) raises `ValueError` / `TypeError`, not `ArchiveError`.
  - `BitReader.bits_left()` added alongside `bits_used()` (used by the LZW padding check).
- **Rationale:** No trailing bytes silently ignored; data faults and code faults stay distinguishable.
- **Consequence for codecs:** they must validate body lengths before constructing a reader, or let the reader's `ArchiveError` propagate. They must never pass archive-derived widths to `read`.

### D23 — M2 archive/engine implementation details
- **Date:** 2026-11-27 · **Status:** accepted
- **Header check order:** magic → version → B → block_count consistency → n ≤ 64 MiB. Count is checked before the limit so a corrupted n is reported as `ArchiveError` (malformed); only a self-consistent header declaring n > 64 MiB gives `SizeLimitError`.
- **Helpers added to `archive.py`** (not in the §6 list, needed by the frozen rules): `expected_block_count`, `block_length` (derived m, D13), `min_archive_size`, plus format constants. No new behaviour.
- **`pack` argument errors** are `ValueError` (engine bug), except n > 64 MiB → `SizeLimitError`.
- **`compress(force=0)` default in M2**: only raw exists. Spec default `force=None` (adaptive) is restored in M5.
- **Codec ids 1/2 in M2**: structurally valid per v1 format; `engine.decompress` raises `ArchiveError("not supported in this build")` until M3/M4.
- **`read_archive_file`** also reads one extra byte after the body to detect a file that grew during reading.
- **OS errors** (missing file, permission) are not wrapped; the CLI (M6) will report them.

### D24 — Project direction: from IA project to published software
- **Date:** 2026-11-30 · **Status:** accepted (owner's onboarding brief)
- **Decision:** BitWeave is now developed as an open-source compression tool, not a school assessment. The IA scope limits no longer apply. Existing tested code is kept and evolved, not rewritten.
- **Consequence:** the v1 specification stays the reference for the current format and code. Its audience and purpose wording is historical. The binary format is not changed by this decision.
- **Still open, needs the owner:** repository location, license, minimum Python version (`pyproject.toml` proposes 3.10), long-term format policy, development-only dependencies, possible native core.

### D25 — M5 engine details
- **Date:** 2026-12-23 · **Status:** accepted (owner, 2026-12-24)
- `force=None` (adaptive) is the default again; this ends the temporary M2 behaviour in D23.
- With `force` set, `BlockInfo.sizes` holds only the forced codec, because the others are not run.
- `force` must be exactly an `int` codec id; `True` and `1.0` are rejected with `ValueError`.

### D26 — CLI behaviour (M6)
- **Date:** 2026-12-23 · **Status:** accepted (owner, 2026-12-24)
- **No silent overwrite:** an existing output is refused unless `--overwrite` is given. The v1 workflow (D17) only said `os.replace`, which would destroy the old file without warning. Folders and other non-regular files are always refused.
- **Exit codes:** 0 success, 1 file or system error, 2 bad arguments, 3 `ArchiveError`, 4 `SizeLimitError`.
- **Temp file:** `OUTPUT.<pid>.tmp` in the target folder, created exclusively, so the output gets normal file permissions.
- **`inspect`** says that it did not check block contents, because a damaged archive can still have a valid layout.
- **Known limit:** a file created at the output path after the first check is still replaced.

### D27 — Table-driven Huffman decoding
- **Date:** 2026-12-23 · **Status:** accepted (owner, 2026-12-24)
- **Problem:** the decode loop in the v1 specification (section 9.1) makes a function call per bit: 0.3 to 0.5 MB/s.
- **Decision:** look up the next 11 bits in a table giving symbol and code length; codes longer than 11 bits use the two-sided range check (D08). This changes the method only. The body format and the set of accepted bodies stay the same.
- **Overrun check moved:** bits past the end of the payload read as zero, and the total bit count is compared with `payload_bit_count` after the last symbol. Work stays bounded by the block length.
- **Alternative not taken:** table entries holding several symbols. Probably faster on text, but larger tables and more code.

### D28 — Whole-block bit packing in the encoders
- **Date:** 2026-12-23 · **Status:** accepted (owner, 2026-12-24)
- **Problem:** one `BitWriter.write` call per symbol took most of the compression time.
- **Decision:** Huffman joins its codes as text and converts them once with `int(bits, 2)`; LZW packs codes as 16-bit values in hex and drops the unused digit. The bytes produced are the same as before.
- **Cost:** more temporary memory per block, about one byte per output bit for Huffman.
- **Consequence:** `BitWriter` is no longer used by the package itself. It stays as the simple reference that the tests compare against. `BitReader` is still used by the LZW decoder.

### D29 — Benchmark dataset without downloads
- **Date:** 2026-12-23 · **Status:** accepted (owner, 2026-12-24)
- **Decision:** the first dataset uses seeded generated files plus files from the local Python installation, instead of the Canterbury corpus named in the methodology.
- **Rationale:** it runs offline and nothing has to be redistributed. SHA-256 values in the results show whether two runs used the same data.
- **Cost:** results cannot be compared with published corpus results, and the files change with the Python version.
- **Still open:** adding the Canterbury corpus later.

### D30 — Format v2 with an LZ77 + Huffman codec
- **Date:** 2026-12-23 · **Status:** accepted (owner, 2026-12-23) and implemented
- **Problem:** v1 loses compression on larger blocks, probably because the LZW dictionary freezes.
- **Proposal:** add codec 3 (LZ77 matches + Huffman) in format version 2 instead of changing LZW. Prototype archives were about 24 % smaller, against 9 % for the best LZW change. Compression would take roughly 3.5 times as long.
- **Details and open questions:** [format-v2-proposal.md](../architecture/format-v2-proposal.md).
- **Settled with the approval:** slower compression by default, no `--fast` option for now; LZW stays a candidate; no other format changes in version 2.
- **Result:** ratio 2.784 at 64 KiB (target 2.6), 3 to 3.5 times the compression time (limit 5). See [results](../benchmarks/results-2026-12-23-v2.md).
- **Current format:** [bitweave-v2.md](../architecture/bitweave-v2.md). This supersedes v1 for writing; reading v1 stays supported.

### D31 — Try only raw and LZ77 by default
- **Date:** 2026-12-23 · **Status:** accepted (owner, 2026-12-23) and implemented
- **Problem:** with LZ77 in place, Huffman alone won no benchmark block and LZW won 1 of 778, but trying them took about 30 % of the compression time.
- **Decision:** the engine tries raw and LZ77. `all_codecs=True` / `--all-codecs` tries all four. `force` is unchanged, and all four codecs stay readable.
- **Cost in size:** none on the benchmark files at 4, 16 and 64 KiB blocks; 227 bytes in total (0.03 %) at 256 KiB. Binary samples of 50 to 100 bytes lost about 7 bytes each, those of 500 bytes 0.3; nothing was lost at 1000 bytes or more.
- **Changes S3:** the version 1 criterion "adaptive is never larger than any forced codec" now holds only with all codecs on. By default it holds for raw and LZ77. The growth limit S2 still always holds.
- **Changes S5:** `--report` shows the codecs that were tried. Add `--all-codecs` to see all four.

### D32 — Release 0.1.0 packaging
- **Date:** 2026-12-23 · **Status:** accepted for license and copyright name (owner, 2026-12-23); proposed for the rest
- **License:** Apache 2.0, copyright line `Gregory "Jeakitor" Mathew` in `NOTICE`. This settles the license question left open in D24.
- **Version:** 0.1.0, kept only in `bitweave/__init__.py`.
- **Commands:** `bitweave`, or `python -m bitweave` where the scripts folder is not on the PATH.
- **Build tool:** `setuptools` 77 or newer, needed only to build. BitWeave still has no dependencies.
- **Repository:** https://github.com/Jeakitor/BitWeave (created by the owner, 2026-12-24). This settles the repository location left open in D24.
- **Where:** a GitHub release with the wheel and source package attached. Not on PyPI for now.
- **Minimum Python version:** 3.10 stays proposed. The test suite and install pass on Linux with 3.10 to 3.15 (2026-12-24).

### D33 — Compare with ZIP and gzip, and keep fewer logs
- **Date:** 2026-12-24 · **Status:** accepted (owner, 2026-12-24)
- **Comparison:** `bench/compare.py` measures ZIP and gzip from Python's standard library as a reference. The package itself still uses no compression library. Results: [comparison](../benchmarks/comparison-2026-12-24.md).
- **Logs:** the progress log, test plan and AI assistance log were partly written for a school assessment. They are closed and kept as history. The changelog, this log, the format specs and the benchmark pages stay current. The README says how AI is used.
- **Still planned when the logs closed:** the remaining fuzz and truncation tests (M7) and a GUI (M9).

### D34 — Better match search and 256 KiB default blocks
- **Date:** 2026-12-24 · **Status:** accepted (owner, 2026-12-24)
- **Problem:** default archives were 4.8 % larger than those of the `gzip` program.
- **Decision:** hold each match for one byte in case the next one is better (lazy matching), and weigh length against distance bits. The default block size goes from 64 to 256 KiB. The format and the decoder do not change.
- **Result on the benchmark files:** 850,847 to 811,252 bytes in total (4.7 % smaller), level with `gzip`.
- **Result on 12 files not used in the benchmark:** the search alone saves 1.3 % at 64 KiB and 1.6 % at 256 KiB. On four larger inputs (1.6 to 3 MiB), 256 KiB blocks save another 1.8 to 6.3 % over 64 KiB.
- **Cost:** compression takes about 1.7 times as long (3.2 to 1.95 MB/s side by side) and needs about 35 MiB instead of 11.5. Decompression is about 10 % faster.
- **Where it hurts:** `mixed.bin`, which changes data type every 87 KiB, is 4.2 % larger with 256 KiB blocks than with 64 KiB. `--block-size 65536` restores the old size.
- **Not taken:** 1 MiB blocks (a further 1 to 4 % smaller on those larger inputs, but about 133 MiB of memory). Searching deeper than 32 positions (0.1 to 0.3 % for up to 1.6 times the matching time). Choosing the cheapest combination of matches over the whole block: a prototype saved up to 4 % more on text, tables and source, but its matching took about 6 times as long as the old search, and it failed badly on very repetitive data.

### D35 — Safer command line (0.1.1)
- **Date:** 2026-12-24 · **Status:** accepted (owner, 2026-12-24)
- **Problem:** found while preparing the owner's review of `cli.py`. "Success" did not prove that an archive restores its input, `--overwrite` could replace the input with its own archive, and Ctrl+C printed a long error.
- **Decision:** restore and compare every new archive in memory before writing it (exit code 5 if that fails), refuse the same file as input and output, and end Ctrl+C with one line and exit code 130. This adds to D26.
- **Cost:** about 9 % more time on 3 MiB of source code, and memory for one more copy of the input.
- **Known limits:** the check happens before writing, so it does not catch disk faults. After a power cut the new file could be incomplete, because the data is not forced onto the disk before the rename.

### D36 — Rust version of the core
- **Date:** 2026-12-24 · **Status:** accepted (owner, 2026-12-24); steps 1 and 2 of 5 implemented
- **Problem:** Python makes BitWeave slow, and people need Python to use it.
- **Decision:** write the whole core in Rust, not only the slow parts. The Python version stays as the readable reference, and both must write the same bytes. Plan: [Rust version](../architecture/rust-core-proposal.md).
- **Dependency:** `sha2` for SHA-256, which brings in nine small packages, all under MIT or Apache 2.0. All compression code stays our own, and `unsafe` code is forbidden in ours.
- **Nasty input:** the match search uses a hash table. With a fixed hash, a prepared 1 MB file took a test version 13 seconds. The hash now uses a random number on every run, which changes the speed but never the output.
- **Checks:** `rust/tests/compare.py` sends random and damaged data to both versions and stops at the first difference. GitHub runs it on Linux, Windows and macOS. `tests/test_cli.py` runs against both commands.
- **Several cores:** blocks are compressed and restored in rounds of 2 MiB per thread and always joined in order, so the number of threads never changes the archive.
- **Differences from the Python command:** no shortened options, other wording for system errors, and hard links to the input are not refused because replacing one leaves the input intact.
- **Ctrl+C:** handled with the `ctrlc` package (accepted by the owner, 2026-12-24), because Rust's standard library cannot catch it. Without it, 4 of 40 stops left a temporary file. Version 3.4.7 is used on purpose: 3.5 needs extra tools to build with the GNU toolchain on Windows. Its helper packages are also under MIT or Apache 2.0.

### D37 — Ready-made downloads
- **Date:** 2026-12-25 · **Status:** accepted (owner, 2026-12-25); no release made yet
- **Systems:** Windows (x64), Linux (x64) and macOS (Apple chip), which are the ones the tests run on. Others when someone asks.
- **No extra files needed:** the Windows program includes the C runtime, and the Linux program includes its C library (musl), so it does not depend on one Linux version.
- **Built only by GitHub,** from a version tag, as a draft that the owner publishes. A `SHA256SUMS` file is attached.
- **Licences:** every download contains the licence texts of BitWeave, its packages, the Rust standard library and, on Linux, musl.
- **Not signed:** Windows and macOS may warn about an unknown developer. Signing usually costs money.
- **One version number** for the Rust and the Python version. The planned 0.1.1 was never released; its changes are part of 0.2.0. (Proposed 2026-12-25.)
- **Later:** winget and `pip`.

### D38 — Large files
- **Date:** 2026-12-25 · **Status:** built while the owner was away, added at the owner's request the same day
- **Work in pieces:** the Rust version reads, compresses and writes about 2 MiB per thread at a time. Memory depends on the number of threads and the block size, not on the file.
- **Limit:** 1 TiB in the Rust version instead of 64 MiB (changes D15). A limit still protects against absurd sizes in a damaged header. The Python version keeps 64 MiB and stays the simple reference.
- **Format unchanged.** The header holds the size and checksum, which are known only at the end, so it is written last. The output must therefore be a normal file, not a pipe.
- **Check from disk:** the new archive is read back, restored and compared by SHA-256. Before, it was compared byte by byte in memory.
- **Structure first:** `decompress` checks all block records before restoring anything, then reads the file a second time.
- **Limit per block:** a body longer than 32 bits per byte plus the largest header is refused, so one block cannot claim gigabytes of memory. No BitWeave version ever wrote such a block.
- **Known limit:** a small archive can restore to a very large file, as with ZIP. `inspect` shows the size beforehand.

### D39 — Folders and several files (format v3)
- **Date:** 2026-12-25 · **Status:** accepted (owner, 2026-12-25); built 2026-12-25, see [bitweave-v3.md](../architecture/bitweave-v3.md)
- **Proposal:** [format-v3-proposal.md](../architecture/format-v3-proposal.md), with measurements.
- **Decided:** files are joined, ordered by path; single files stay version 2; restoring always makes a new folder; links stop `compress` unless `--skip-links` is given; names that Windows cannot store are refused only when restoring there; the Python version gets it too, up to 64 MiB.
- **Order:** after the release of 0.3.0.
- **Changed while building:** in the sort order, `/` comes before every other character. Checking that no file is also used as a folder then needs only the neighbouring name.
- **Added in step 2:** (a) `compress` on Windows also stops at names Windows cannot store, so an archive made there can be restored there. (b) With a folder or several inputs, `--overwrite` replaces only BitWeave archives: a forgotten archive name in `compress *.txt --overwrite` would otherwise destroy the last text file. (c) A folder is restored under a temporary name beside its target, like a file (D17).
- **Added in step 3:** `--only` takes out one file, not a folder. `--overwrite` works with it, since the output is a file.

### D40 — Encryption
- **Date:** 2026-12-26 · **Status:** accepted (owner, 2026-12-26); part of version 0.5.0. See [encryption.md](../architecture/encryption.md)
- **Proposal:** [encryption-proposal.md](../architecture/encryption-proposal.md), with all six recommendations: the age format with passwords only; small packages and our own code around them; names always hidden; a warning below 12 characters; `--password-file` for scripts; no encryption in the Python version.
- **New packages:** `chacha20poly1305`, `scrypt`, `hkdf`, `hmac`, `getrandom`, `base64ct`, `rpassword` (the prompt), and on Windows `winapi-util` (puts the console back after Ctrl+C at the prompt). The list in `Cargo.lock` grows from 25 to 50 entries.
- **Added while building:** (a) a password for an archive that is not encrypted is an error. (b) With a folder or several inputs, `--overwrite` replaces an encrypted file only if its name ends with `.bwv`. (c) The file handling of the command moved into the library (`rust/src/tasks.rs`), so that the command and the GUI share it.
- **Review:** a second AI assistant, which had not written the code, reviewed it on 2026-12-26. It found no mistake in the encryption, and seven in the handling of files, memory and the console. All are fixed. This does not replace a review by independent experts.

### D41 — GUI
- **Date:** 2026-12-26 · **Status:** started at the owner's request; first version built, not released. The owner tried it on 2026-12-26 and keeps it as the beta; a design of our own, developed together with the owner, follows. The toolkit was chosen by the AI assistant and can still be changed by the owner
- **Decision:** a separate Rust program in `rust/gui`, which uses the same library as the command (`rust/src/tasks.rs`). It does not call the command.
- **Toolkit:** egui with eframe. It is written in Rust, needs no browser engine and no Qt, gives one program file, and looks the same on all systems. Price: it does not look like a native Windows program, and it brings many packages: 157 in the Windows program, 402 in `rust/gui/Cargo.lock` for all systems and tests. The program has about 7 MB.
- **Why separate:** those packages stay out of the command and its download.
- **Icons and art** come later, from the owner. All colours, fonts, sizes and pictures are in `rust/gui/src/theme.rs`; `rust/gui/assets/README.md` lists what can be added.
- **Open:** whether and how the GUI becomes a download. Before that, a file with the licences of its packages and fonts is needed, and a test on Linux and macOS.
