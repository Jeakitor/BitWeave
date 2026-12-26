# Proposal: archive format v3 for folders and several files

Status: **accepted**, 2026-12-25, with all six recommendations under [Decisions](#decisions) (D39). All steps are built. The format is specified in [bitweave-v3.md](bitweave-v3.md).

## Summary

- Today an archive holds one file, without its name. Version 3 holds folders and several files, with names and dates.
- All files are joined into one long stream and cut into blocks, which are compressed as today. A list at the end says where each file starts.
- On two folders of small files, this gave archives 9 % and 35 % smaller than ZIP. One file can still be taken out without restoring the rest.
- An archive must never write outside the chosen folder. Restoring always goes into a new folder.
- Archives of a single file stay version 2, and all old archives still open.
- There is a place for encryption, so that it needs no version 4. It is not part of this step.

## Measurements

Two folders of public software, up to 1,500 files each, 256 KiB blocks. The version 3 sizes are estimates: real compressed blocks plus a compressed trial list, made with today's program.

| | Python's library | npm |
|---|---|---|
| Files | 825 | 1,500 |
| Total size | 16.8 MB | 10.1 MB |
| Half of the files are smaller than | 8.3 kB | 2.2 kB |

Archive size in bytes:

| Layout | Python's library | npm |
|---|---|---|
| Each file on its own, our codec | 5,994,898 | 3,424,281 |
| **Joined, ordered by path** | **5,467,915** | **2,218,987** |
| Joined, ordered by file type | 5,445,086 | 2,187,925 |
| Joined, by path, plus a checksum per file | 5,496,003 | 2,267,535 |
| ZIP, level 6 | 6,000,486 | 3,398,269 |
| tar + gzip, level 6 | 5,611,201 | 2,528,895 |

- Joining helps most with many small files, because they can share repeats and code tables.
- Ordering by file type saves only another 0.4 % and 1.4 %. Not worth a second order.
- A checksum per file adds 0.5 % and 2.2 %. One per block does the same job for less.

These are two folders of program code. Photos, videos and other compressed files will gain almost nothing.

**Checksum speed:** one SHA-256 over 1 GiB takes 0.53 s, because it cannot be split over processor cores. One per 256 KiB block takes 0.07 s on 12 threads.

## Options

| | A: tar inside today's format | B: each file on its own | C: joined, with a list |
|---|---|---|---|
| New format version | no | yes | **yes** |
| Small files | good | poor | **good** |
| Show the file list quickly | no, restores everything | yes | **yes** |
| Take out one file quickly | no | yes | **yes, only its blocks** |
| Name rules | tar's, with many special cases | our own | **our own** |

**Recommendation: C.**

## Layout

| Part | Content |
|---|---|
| Header | 54 bytes |
| Blocks | the compressed blocks, one after the other |
| List | the compressed list of blocks and files |

The list comes last because sizes are only certain after reading. A file that grows meanwhile is stored as it was read.

### Header

All numbers are little-endian.

| Bytes | Field |
|---|---|
| 4 | `BWV\0`, as before |
| 1 | version, 3 |
| 1 | flags, 0. A reader refuses any flag it does not know |
| 4 | block size |
| 8 | stored length of the list |
| 4 | original length of the list, at most 256 MiB |
| 32 | SHA-256 of the 22 bytes above and the uncompressed list |

### List

It starts with the number of blocks and the number of entries, 4 bytes each. Then, for each block:

| Bytes | Field |
|---|---|
| 1 | codec, 0 to 3 as in version 2 |
| 4 | stored length |
| 32 | SHA-256 of the original block |

And for each entry:

| Bytes | Field |
|---|---|
| 1 | kind: 0 file, 1 executable file, 2 empty folder |
| 8 | size, 0 for a folder |
| 8 | date of the last change, signed, in nanoseconds since 1970 (UTC) |
| 2 | length of the name |
| n | name in UTF-8, parts separated by `/` |

- Entries are sorted by the bytes of their names, and no name appears twice. (Built with one change: `/` comes before every other character, so a folder's content stays together and hostile names are quick to check.) File contents follow in the same order.
- All blocks except the last are full. Their total length is the sum of the file sizes.
- The list is compressed like a version 2 archive body: blocks of 1 MiB, each with codec and length in front.
- Header, blocks and list must fill the archive exactly, so nothing can be hidden in between.

The checksums form a chain: the header protects the list, and the list protects every block. This finds damage. It does not stop someone who changes an archive on purpose and corrects the checksums.

### Limits

| | Limit | Reason |
|---|---|---|
| Total size | 1 TiB | as today |
| Blocks | 4,194,304 | 1 TiB at the default block size; smaller blocks mean a lower total |
| Entries | 1,048,576 | |
| List | 256 MiB uncompressed | it is held in memory |

A prepared archive can make BitWeave use memory for a full list, but not more.

## Restoring safely

Names in an archive can be hostile, for example `../../startup/bad.exe`.

1. **Every system refuses:** an empty name, a name starting with `/`, the parts `.` and `..`, empty parts, zero bytes, text that is not UTF-8, and a file that is also used as a folder.
2. **Windows also refuses** names it cannot store or treats specially: `\ : * ? " < > |`, control characters, a dot or space at the end of a part, and device names such as `NUL` or `COM1`.
3. All names are checked before anything is written. The message says which name is the problem.
4. **Always a new folder.** Files go into a temporary folder beside the target, which gets its real name only when everything is right. Nothing existing is overwritten or followed, and an error or Ctrl+C leaves nothing behind.
5. Names that differ only in capital letters collide on Windows and usually on macOS. BitWeave then stops with an error instead of replacing one with the other.

Each of these rules gets its own test.

## What is stored

| Stored | Not stored |
|---|---|
| Names and folders | owner, permissions and access rights |
| Contents | creation date, hidden and read-only marks |
| Date of the last change | dates of folders |
| Whether a file is executable (Linux and macOS) | extra data streams on Windows |

**Links** are not followed, since they could lead out of the folder or in a circle. `compress` stops and names the link. With `--skip-links` it leaves links out and says how many.

A file that cannot be read stops `compress`. There is no archive with silently missing files.

## Commands

```
bitweave compress   INPUT... OUTPUT        the last name is always the archive
bitweave decompress ARCHIVE OUTPUT         OUTPUT becomes a file or a new folder
bitweave decompress ARCHIVE OUTPUT --only NAME
bitweave inspect    ARCHIVE                also lists the files
```

- One file gives a version 2 archive, exactly as today. A folder or several inputs give version 3.
- Two inputs with the same last name are an error.
- The archive cannot be placed inside a folder being compressed.
- `--overwrite` still replaces files. For folders it is refused at first, because merging or deleting folders is easy to get wrong.

## Encryption later

Not part of this step, and no promise about it yet. (Decided differently later: see [encryption.md](encryption.md).) The format leaves room like this:

- One flag means "encrypted". Older programs then refuse the archive instead of misreading it. The data for the password check follows the header.
- Blocks and list are encrypted separately, so names, dates and checksums are hidden and single files can still be taken out.
- The size of the archive, the block size and the length of the list stay visible.
- Only well-known, reviewed packages. The method gets its own proposal.

## Steps

1. **Format:** write and read version 3 in Rust and Python, with damage tests and a comparison of both.
2. **Command:** folders, several inputs, safe restoring, the list in `inspect`.
3. **Taking out one file** with `--only`.
4. **Specification** as `bitweave-v3.md`, with an example archive kept in the tests.

Large files (0.3.0) should be released before this, so that the two changes stay apart. The full-disk test is still open there.

## Risks

- **A format is hard to change once people have archives.** This is why the layout is decided before any code.
- **Restoring names is where archive programs often had security holes.** The rules above are strict on purpose and need careful review.
- **A damaged list makes the whole archive unreadable,** even if the blocks are fine. A second copy would cost about as much as the list itself; it is left out.
- **Changing an archive** (adding or deleting files) means writing it again.
- More code in two languages.

## Decisions

| # | Question | Recommendation |
|---|---|---|
| 1 | Join files or store each on its own? | Join, ordered by path |
| 2 | Keep version 2 for single files? | Yes. Nothing changes for current users |
| 3 | Restore into an existing folder? | No, always a new one |
| 4 | Links | Stop by default, `--skip-links` to leave them out |
| 5 | Names that Windows cannot store | Allowed in the archive, refused when restoring on Windows |
| 6 | Build it in Python too? | Yes, up to 64 MiB. Two independent versions find mistakes in the format |
