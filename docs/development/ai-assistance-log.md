# BitWeave — AI Assistance Log

> **Closed on 2026-12-24.** Kept as history and no longer updated (D33). See the note in the [README](../../README.md#how-it-was-made) instead.

Purpose: a transparent record of where AI assistance (Claude, via Claude Code) was used, what I did with it, and how I checked it. AI-generated material is identified as such; it is not presented as my independent work.

Rules I follow:
- One entry per session or task.
- "AI assistance provided" states what the AI produced, not what I wish it had.
- "Reviewed / changed / decided" records only what I actually did.
- "Verified" records only checks actually carried out. "Not yet verified" is a valid answer.

## Template

```
### YYYY-MM-DD — <task>
- AI assistance provided:
- What I reviewed, changed or decided:
- How I verified the result:
```

---

## Entries

### 2026-11-27 — Architecture planning (initial draft)
- **AI assistance provided:** The AI drafted the full initial architecture from my written brief: suitability critique, problem framing, success criteria, directory structure, module signatures, binary archive format, Huffman and LZW pseudocode, adaptive selection costs, complexity analysis, test matrix, implementation order, CLI vs Tkinter comparison and risk list.
- **What I reviewed, changed or decided:** I wrote the brief (project idea, constraints, required components and outputs). I reviewed the draft and identified corrections (see next entries).
- **How I verified the result:** Not yet verified by implementation or tests.

### 2026-11-27 — Architecture review and corrections
- **AI assistance provided:** The AI revised the specification according to my corrections and wrote the revised pseudocode and criteria text.
- **What I reviewed, changed or decided:** I identified and specified these corrections:
  - Canonical Huffman decode range must be two-sided (`first_code[L] <= code < first_code[L] + count[L]`); metadata validation before decoding.
  - LZW encoder dictionary simplified to extensions only; strict decoder checks (overshoot, incomplete streams, exact length, padding, synchronisation at 4096).
  - S4 weakened to remove the impossible "detect every corruption" claim.
  - Problem reframed as a transparent educational workbench; no claims against ZIP/7-Zip.
  - Success criteria rechecked (S2 bound, S3 complete-archive comparison, ratio definitions, empty-file reporting).
- **How I verified the result:** Reasoned review of the revised text. Not yet verified by implementation or tests.

### 2026-11-27 — Final architecture amendments
- **AI assistance provided:** The AI applied my amendments and produced the consolidated frozen v1 specification, including the archive size bound `53 + 297·count + 4n` and the `BitWeaveError` / `SizeLimitError` hierarchy.
- **What I reviewed, changed or decided:** I specified: Huffman `payload_bit_count` field and its validations; `bytearray` + `extend` in the LZW decoder; 64 MiB limit with a distinct error; integrity wording for SHA-256; audience and problem framing; Q1 by category × block size; throughput as a measured characteristic; and the frozen decision list.
- **How I verified the result:** Not yet verified by implementation or tests. The L ≤ 28 Fibonacci bound and the size bound are AI derivations I still need to check myself.

### 2026-11-27 — Documentation bootstrap
- **AI assistance provided:** The AI proposed the file-based archive read workflow (`read_archive_file`, decision D16) and wrote the files in `docs/`, `README.md` and `.gitignore` from the frozen specification.
- **What I reviewed, changed or decided:** I specified the documentation structure, contents and the requirement for a bounded file-based read workflow. Review of the generated files: _pending_.
- **How I verified the result:** _pending_ — read each document against the frozen specification.

### 2026-11-27 — M1 bit-level I/O
- **AI assistance provided:** The AI wrote `bitweave/bitio.py`, `bitweave/archive.py` (exception classes only), `bitweave/__init__.py` and `tests/test_bitio.py` (21 tests), and proposed decision D22 (exact reader length, error types, `bits_left`).
- **What I reviewed, changed or decided:** I specified the M1 requirements (MSB-first, 1–32-bit widths, value validation, explicit bit count, boundary errors). Code review and D22 acceptance: _pending_.
- **How I verified the result:** AI ran `py -m unittest discover tests -v`: 21/21 passed. My own review / re-run: _pending_.

### 2026-11-27 — M2 raw-only archive
- **AI assistance provided:** The AI wrote `bitweave/archive.py` (format, validation, bounded file reads), `bitweave/engine.py` (raw-only compress/decompress with SHA-256), `tests/test_archive.py` and `tests/test_engine.py` (45 new tests, including every-prefix truncation and every-bit-flip fuzz), and proposed D23 (header check order, helper functions, temporary M2 behaviours).
- **What I reviewed, changed or decided:** I specified the M2 scope, the files, the functions to implement and the test focus. I accepted D23 on 2026-11-27. Code review: _pending_.
- **How I verified the result:** AI ran `py -m unittest discover tests -v`: 66/66 passed. My own review / re-run: _pending_.

### 2026-11-27 — M3 canonical Huffman codec
- **AI assistance provided:** The AI wrote `bitweave/huffman.py` (heap-based tree, `(freq, min_symbol)` tie-break, canonical code assignment, bitmap/lengths/bit-count serialisation, metadata validation, table-driven canonical decoder with two-sided range check) and `tests/test_huffman.py` (31 tests: worked ABRACADABRA example, tie-breaking, Fibonacci depth, all HUF-xx rejection cases, bit-flip and random-garbage fuzz).
- **What I reviewed, changed or decided:** I specified the M3 scope, the requirements and the test focus. Code review: _pending_. Hand-check of the worked example: _pending_.
- **How I verified the result:** AI ran `py -m unittest discover tests -v`: 97/97 passed. My own review / re-run: _pending_.

### 2026-11-27 — M4 LZW codec
- **AI assistance provided:** The AI wrote `bitweave/lzw.py` (extension-dictionary encoder with freeze at 4096, strict decoder with KwKwK handling, overshoot check, body-length bounds and padding validation) and `tests/test_lzw.py` (20 tests: ABABABA worked example, exhaustion and freeze, padding parity, LZW-10..17 rejections, bit-flip and random-garbage fuzz). One AI-written test assumption was wrong (expected code 4095 to be emitted); the AI corrected the test, not the codec.
- **What I reviewed, changed or decided:** I specified the M4 algorithm, scope and test focus. Code review: _pending_. Hand-trace of ABABABA: _pending_.
- **How I verified the result:** AI ran `py -m unittest discover tests -v`: 117/117 passed after the test correction. My own review / re-run: _pending_.

### 2026-11-30 / 2026-12-23 — Onboarding audit and repository baseline
- **AI assistance provided:** The AI audited the repository and proposed a roadmap (from prior knowledge, no web research), created the git repository, corrected stale status text, added `pyproject.toml`, wrote D24 from the owner's brief, and corrected its own wrong M2 test split.
- **What I reviewed, changed or decided:** I set the new project direction and approved the baseline step. Review of these edits: _pending_.
- **How I verified the result:** AI ran `py -m unittest discover tests`: 117/117 passed. My own review / re-run: _pending_.

### 2026-12-23 — M5 adaptive selection
- **AI assistance provided:** The AI connected the Huffman and LZW codecs to `bitweave/engine.py`, updated the raw-only tests, added ENG-03, ENG-06 and ENG-07, ran the broken-engine and real-file checks, and wrote D25.
- **What I reviewed, changed or decided:** I approved starting M5 with the scope listed beforehand. Code review and D25 acceptance: _pending_.
- **How I verified the result:** AI ran `py -m unittest discover tests`: 120/120 passed. My own review / re-run: _pending_.

### 2026-12-23 — M6 command-line tool
- **AI assistance provided:** The AI wrote `bitweave/cli.py` and `tests/test_cli.py` (13 tests), ran the real-file checks, updated the README and test plan, and wrote D26.
- **What I reviewed, changed or decided:** I approved the M5 commit and asked for M6 to start. Code review and D26 acceptance: _pending_.
- **How I verified the result:** AI ran the full suite: 133/133 passed. My own review / re-run: _pending_.

### 2026-12-23 — M6a faster Huffman decoding
- **AI assistance provided:** The AI profiled the decoder, replaced the bit-by-bit loop with a lookup table, added HUF-25, compared old and new decoders on random and damaged input, and wrote D27.
- **What I reviewed, changed or decided:** I chose this step over starting M7. Code review and D27 acceptance: _pending_.
- **How I verified the result:** AI ran the full suite: 134/134 passed. My own review / re-run: _pending_.

### 2026-12-23 — M6b faster encoding
- **AI assistance provided:** The AI profiled compression, rewrote the bit packing in both encoders, added HUF-08 and LZW-07, compared old and new output, and wrote D28.
- **What I reviewed, changed or decided:** I chose this step. Code review and D28 acceptance: _pending_.
- **How I verified the result:** AI ran the full suite: 136/136 passed. My own review / re-run: _pending_.

### 2026-12-23 — M8 benchmarks
- **AI assistance provided:** The AI wrote the dataset and benchmark scripts and their tests, chose the local files, ran the benchmark, measured memory, and wrote the results page, its findings and D29.
- **What I reviewed, changed or decided:** I asked for the benchmarks. Review of the findings, the code and D29: _pending_.
- **How I verified the result:** AI ran the full suite: 138/138 passed (first logged as 139). My own review / re-run: _pending_.

### 2026-12-23 — Format v2 proposal
- **AI assistance provided:** The AI wrote and measured the prototypes, wrote the proposal and D30, and withdrew its own earlier recommendation to improve LZW.
- **What I reviewed, changed or decided:** I asked for the proposal. Decision on D30: _pending_.
- **How I verified the result:** _pending_.

### 2026-12-23 — M10 format version 2
- **AI assistance provided:** The AI wrote `bitweave/lz77.py`, the version 2 changes, the tests, the v2 specification and the results page, and ran all checks.
- **What I reviewed, changed or decided:** I approved D30 and its recommended settings. Code review: _pending_.
- **How I verified the result:** AI ran the full suite: 155/155 passed. My own review / re-run: _pending_.

### 2026-12-23 — M10a fewer codecs by default
- **AI assistance provided:** The AI proposed the change, measured its cost in size and time, changed the engine and CLI, updated the tests, and wrote D31.
- **What I reviewed, changed or decided:** I approved the change. Code review: _pending_.
- **How I verified the result:** AI ran the full suite: 155/155 passed. My own review / re-run: _pending_.

### 2026-12-23 — M11 release preparation
- **AI assistance provided:** The AI wrote the packaging files, changelog and README install section, and tested the build and install.
- **What I reviewed, changed or decided:** I chose the Apache 2.0 license and the copyright name, and allowed the `setuptools` download. Review of the files: _pending_.
- **How I verified the result:** AI ran the full suite: 156/156 passed. My own review / re-run: _pending_.

### 2026-12-23 — Linux tests on GitHub
- **AI assistance provided:** The AI wrote the GitHub workflow and tried its install step on Windows.
- **What I reviewed, changed or decided:** I asked for the Linux tests. Review of the workflow: _pending_.
- **How I verified the result:** _pending_ — first run on GitHub.

### 2026-12-24 — First Linux run
- **AI assistance provided:** The AI gave the push instructions, read the GitHub results and updated the docs.
- **What I reviewed, changed or decided:** I created the GitHub repository and pushed the commits.
- **How I verified the result:** GitHub ran the tests: all six Linux jobs passed (https://github.com/Jeakitor/BitWeave/actions/runs/51528257498). My own review: _pending_.
