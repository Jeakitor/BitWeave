# BitWeave archive format, version 3

Status: **final** since the release of version 0.4.0. Accepted in D39 and implemented in `bitweave/folder.py` and `rust/src/folder.rs`. Later versions of BitWeave must keep reading it. The two flags come with version 0.5.0 and may still change until its release; version 0.4.0 refuses archives that use them.

Version 3 holds folders and several files. Archives of a single file stay [version 2](bitweave-v2.md). The reasons are in the [proposal](format-v3-proposal.md).

## 1. Layout

| Part | Content |
|---|---|
| Header | 54 bytes |
| Blocks | the stored blocks, one after the other, with nothing in between |
| List | the stored list of blocks and files |

The contents of all files are joined in the order of the list and cut into blocks. Every block has the block size of the header, except that the last one can be shorter. All numbers are little-endian. The three parts fill the archive exactly.

### Header

| Offset | Size | Field |
|---|---|---|
| 0 | 4 | `BWV\0` |
| 4 | 1 | version, 3 |
| 5 | 1 | flags, see below. A reader refuses unknown ones |
| 6 | 4 | block size, 1024 to 1,048,576 |
| 10 | 8 | stored length of the list |
| 18 | 4 | original length of the list, 8 to 268,435,456 |
| 22 | 32 | SHA-256 of bytes 0 to 21 followed by the original list |

### Flags

| Bit | Meaning |
|---|---|
| 1 | **Written from start to end.** The header has only its first 10 bytes. Its other 44 bytes (from "stored length of the list" on) are at the end of the archive, after the list. The SHA-256 covers the same bytes in the same order as above |
| 2 | **Single file.** There is exactly one entry, a file, which is restored as a file and not as a folder |

BitWeave sets them only in [encrypted archives](encryption.md): encryption cannot go back to the start to fill in a header. All other archives have the flags 0 and are the same as in version 0.4.0.

### List

Two counts of 4 bytes each: blocks (at most 4,194,304) and entries (at most 1,048,576). Then one record of 37 bytes per block:

| Size | Field |
|---|---|
| 1 | codec, 0 to 3 as in version 2 |
| 4 | stored length |
| 32 | SHA-256 of the original block |

Then one record per entry:

| Size | Field |
|---|---|
| 1 | kind: 0 file, 1 executable file, 2 empty folder |
| 8 | size, 0 for an empty folder |
| 8 | date of the last change, signed, in nanoseconds since 1970 (UTC) |
| 2 | length of the name in bytes |
| n | name |

The list is stored as block records like those of a version 2 archive (codec, stored length, body), with a block size of 1 MiB.

## 2. Names

- UTF-8, parts separated by `/`, 1 to 65,535 bytes.
- No zero byte, and no part that is empty, `.` or `..`. So a name cannot start or end with `/`.
- **Order:** by bytes, with `/` before everything else. A folder's content therefore directly follows its name. No name appears twice.
- No entry lies inside a file or an empty folder. Because of the order, comparing each name with the one before it is enough.
- A folder that is not empty has no entry of its own.

The format allows names that some systems cannot store, such as `NUL` or `a:b` on Windows. **A program that restores files must check them for its own system.** BitWeave does so in `bitweave/files.py` and `rust/src/files.rs`. Following the rules above is not enough on Windows, where `C:\x` and `..\x` would leave the folder.

## 3. Limits

All files together have at most 1 TiB; the Python version reads and writes up to 64 MiB. With small blocks, the block limit is reached earlier: at 4 GiB with 1 KiB blocks.

## 4. Order of the checks

Both versions check in this order and give the same messages:

1. Header fields, one by one.
2. The stored list: block records, then decoding.
3. The checksum of header and list.
4. The two counts, then every entry, then every block record.
5. The lengths of all blocks against the size of the archive. With flag 2, that there is exactly one file.
6. While restoring: each block is decoded and compared with its checksum.

Restoring starts only after step 5. A block's checksum is compared before its data is handed out.

## 5. What the checksums do

They find damage: in our tests, no changed or missing byte went unnoticed. They do **not** protect against someone who changes an archive on purpose, because that person can also correct the checksums. This is why step 4 checks everything again.

## 6. Example

`tests/test_folder.py` contains a small archive with five entries. It must stay readable as long as version 3 is supported.
