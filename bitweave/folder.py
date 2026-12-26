"""BitWeave archive format version 3: folders and several files in one archive.

All files are joined into one stream, which is cut into blocks. A compressed list at the end holds
the blocks and the files. The format is described in docs/architecture/bitweave-v3.md.

This module works in memory and never touches the disk. Names that only Windows cannot store are
not refused here: that is up to the code that restores files.
"""

import hashlib
import struct
from typing import NamedTuple

from bitweave.archive import (CODEC_RAW, MAGIC, MAX_BLOCK_SIZE, MAX_BODY_OVERHEAD, MAX_ORIGINAL,
                              MIN_BLOCK_SIZE, VALID_CODECS, VERSION as BLOCKS_VERSION, ArchiveError,
                              Header, SizeLimitError, block_length, expected_block_count,
                              read_blocks)
from bitweave.engine import (DECODERS, DEFAULT_BLOCK_SIZE, DEFAULT_CODECS, check_options,
                             compress_block)

VERSION = 3
HEADER_FORMAT = "<4sBBIQI"   # magic, version, flags, block size, stored and original list length
CHECKED_SIZE = struct.calcsize(HEADER_FORMAT)  # then a SHA-256 of these bytes and the list
HEADER_SIZE = CHECKED_SIZE + 32
START_SIZE = struct.calcsize("<4sBBI")
# Flags. TRAILER: everything after the block size is at the end of the archive, so that it can be
# written from start to end. Encryption needs that. SINGLE: the archive holds one file, which is
# restored as a file and not as a folder.
TRAILER, SINGLE = 1, 2
COUNTS_FORMAT = "<II"        # blocks, entries
BLOCK_FORMAT = "<BI32s"      # codec, stored length, SHA-256 of the original block
ENTRY_FORMAT = "<BQqH"       # kind, size, date of the last change, length of the name; the name
LIST_BLOCK_SIZE = MAX_BLOCK_SIZE
MAX_LIST = 256 << 20         # it is held in memory
MAX_BLOCKS = 1 << 22
MAX_ENTRIES = 1 << 20
FILE, EXECUTABLE, EMPTY_FOLDER = 0, 1, 2

assert HEADER_SIZE == 54


class Entry(NamedTuple):
    name: str      # parts separated by "/"
    kind: int
    modified: int  # nanoseconds since 1970, UTC
    data: bytes = b""


def order(name):
    """Sort key: "/" comes first, so everything in a folder directly follows its name."""
    return name.replace(b"/", b"\0")  # no name contains a zero byte


def name_problem(name, previous):
    """Return why `name` cannot follow `previous` in a list, or None. Both are bytes."""
    if len(name) > 0xFFFF:
        return "name too long"
    try:
        name.decode()
    except UnicodeDecodeError:
        return "name is not UTF-8"
    # an empty part also means a "/" at the start or the end
    if b"\0" in name or any(part in (b"", b".", b"..") for part in name.split(b"/")):
        return "unsafe name"
    if previous is not None:
        if order(name) <= order(previous):
            return "name appears twice or is not in order"
        if name.startswith(previous + b"/"):
            return "lies inside a file or an empty folder"
    return None


def join_blocks(blocks):
    return b"".join(struct.pack("<BI", codec, len(body)) + body for codec, body in blocks)


def compress(entries, block_size=DEFAULT_BLOCK_SIZE, force=None, all_codecs=False, flags=0):
    """Return (archive, [BlockInfo]). The entries may come in any order."""
    if flags & SINGLE and not is_single(entries):
        raise ValueError("not a single file")
    candidates = check_options(block_size, force, all_codecs)
    entries = sorted(((e.name.encode(), e) for e in entries), key=lambda pair: order(pair[0]))
    if len(entries) > MAX_ENTRIES:
        raise SizeLimitError(f"more than {MAX_ENTRIES} files and folders")
    previous = None
    for i, (name, e) in enumerate(entries):
        problem = name_problem(name, previous)
        if e.kind not in (FILE, EXECUTABLE, EMPTY_FOLDER):
            problem = f"unknown kind {e.kind}"
        elif e.kind == EMPTY_FOLDER and e.data:
            problem = "an empty folder has a size"
        if problem:
            raise ValueError(f"entry {i}: {problem}")
        previous = name
    data = b"".join(e.data for _, e in entries)
    if len(data) > MAX_ORIGINAL:
        raise SizeLimitError(f"the files exceed the {MAX_ORIGINAL}-byte limit in total")

    bodies, records, infos = [], [], []
    for start in range(0, len(data), block_size):
        block = data[start:start + block_size]
        body, info = compress_block(block, candidates)
        bodies.append(body)
        infos.append(info)
        records.append(struct.pack(BLOCK_FORMAT, info.codec, len(body),
                                   hashlib.sha256(block).digest()))
    listing = struct.pack(COUNTS_FORMAT, len(records), len(entries)) + b"".join(records)
    listing += b"".join(struct.pack(ENTRY_FORMAT, e.kind, len(e.data), e.modified, len(name)) + name
                        for name, e in entries)
    if len(listing) > MAX_LIST:
        raise SizeLimitError(f"the list of files exceeds the {MAX_LIST}-byte limit")
    stored = []
    for start in range(0, len(listing), LIST_BLOCK_SIZE):
        body, info = compress_block(listing[start:start + LIST_BLOCK_SIZE], DEFAULT_CODECS)
        stored.append((info.codec, body))
    return seal(block_size, b"".join(bodies), listing, join_blocks(stored), flags), infos


def is_single(entries):
    return len(entries) == 1 and entries[0].kind != EMPTY_FOLDER


def seal(block_size, bodies, listing, stored_list, flags=0):
    head = struct.pack(HEADER_FORMAT, MAGIC, VERSION, flags, block_size, len(stored_list),
                       len(listing))
    head += hashlib.sha256(head + listing).digest()
    if flags & TRAILER:
        return head[:START_SIZE] + bodies + stored_list + head[START_SIZE:]
    return head + bodies + stored_list


def read_list(archive):
    """Check header and checksum. Return (block size, list, start and end of the blocks)."""
    if len(archive) < HEADER_SIZE:
        raise ArchiveError("archive shorter than header")
    start, end = HEADER_SIZE, len(archive)
    head = archive[:HEADER_SIZE]
    if head[5] & TRAILER:
        start, end = START_SIZE, len(archive) - (HEADER_SIZE - START_SIZE)
        head = archive[:start] + archive[end:]
    head, digest = head[:CHECKED_SIZE], head[CHECKED_SIZE:]
    magic, version, flags, block_size, stored, original = struct.unpack(HEADER_FORMAT, head)
    if magic != MAGIC:
        raise ArchiveError("not a BitWeave archive (bad magic)")
    if version != VERSION:
        raise ArchiveError(f"unsupported version {version}")
    if flags & ~(TRAILER | SINGLE):
        raise ArchiveError(f"unknown flags {flags}")
    if not MIN_BLOCK_SIZE <= block_size <= MAX_BLOCK_SIZE:
        raise ArchiveError(f"block size {block_size} out of range")
    if not struct.calcsize(COUNTS_FORMAT) <= original <= MAX_LIST:
        raise ArchiveError(f"list length {original} out of range")
    if stored > end - start:
        raise ArchiveError(f"list of {stored} bytes exceeds the archive")
    end -= stored
    # stored like the blocks of a version 2 archive
    h = Header(LIST_BLOCK_SIZE, original, expected_block_count(original, LIST_BLOCK_SIZE), b"",
               BLOCKS_VERSION)
    try:
        listing = b"".join(DECODERS[codec](body, block_length(h, i))
                           for i, (codec, body) in enumerate(read_blocks(h, archive[:end + stored], end)))
    except ArchiveError as e:
        raise ArchiveError(f"list: {e}") from None
    if hashlib.sha256(head + listing).digest() != digest:
        raise ArchiveError("list: checksum does not match")
    return block_size, listing, start, end


def parse_list(listing, block_size, bodies_size):
    """Return ([(codec, stored length, SHA-256)], [(entry without data, size)]).

    The checksum was right, so only a wrong or malicious program makes these checks fail."""
    count, entry_count = struct.unpack_from(COUNTS_FORMAT, listing)
    if count > MAX_BLOCKS or entry_count > MAX_ENTRIES:
        raise ArchiveError(f"too many blocks ({count}) or entries ({entry_count})")
    pos = struct.calcsize(COUNTS_FORMAT) + count * struct.calcsize(BLOCK_FORMAT)
    if pos > len(listing):
        raise ArchiveError("list too short for its blocks")
    blocks = list(struct.iter_unpack(BLOCK_FORMAT, listing[struct.calcsize(COUNTS_FORMAT):pos]))

    entries, total, previous = [], 0, None
    for i in range(entry_count):
        name_start = pos + struct.calcsize(ENTRY_FORMAT)
        if name_start > len(listing):
            raise ArchiveError(f"entry {i}: truncated")
        kind, size, modified, name_len = struct.unpack_from(ENTRY_FORMAT, listing, pos)
        pos = name_start + name_len
        if pos > len(listing):
            raise ArchiveError(f"entry {i}: truncated")
        if kind not in (FILE, EXECUTABLE, EMPTY_FOLDER):
            raise ArchiveError(f"entry {i}: unknown kind {kind}")
        if kind == EMPTY_FOLDER and size:
            raise ArchiveError(f"entry {i}: an empty folder has a size")
        name = listing[name_start:pos]
        problem = name_problem(name, previous)
        if problem:
            raise ArchiveError(f"entry {i}: {problem}")
        previous = name
        total += size
        if total > MAX_ORIGINAL:
            raise SizeLimitError(f"the files exceed the {MAX_ORIGINAL}-byte limit in total")
        entries.append((Entry(name.decode(), kind, modified), size))
    if pos != len(listing):
        raise ArchiveError(f"list: {len(listing) - pos} unexpected trailing bytes")

    if count != expected_block_count(total, block_size):
        raise ArchiveError(f"block count {count} inconsistent with size {total}")
    h = Header(block_size, total, count, b"")
    for i, (codec, body_len, _) in enumerate(blocks):
        length = block_length(h, i)
        if codec not in VALID_CODECS:
            raise ArchiveError(f"block {i}: invalid codec id {codec} for version {VERSION}")
        if codec == CODEC_RAW and body_len != length:
            raise ArchiveError(f"block {i}: raw body length {body_len} != {length}")
        if body_len > 4 * length + MAX_BODY_OVERHEAD[BLOCKS_VERSION]:
            raise ArchiveError(f"block {i}: body length {body_len} impossible for {length} bytes")
    if sum(body_len for _, body_len, _ in blocks) != bodies_size:
        raise ArchiveError("archive size does not match its blocks")
    return blocks, entries


def decompress(archive):
    """Return the entries, in the order of the archive."""
    result = []
    pos = 0
    h, blocks, entries = read_layout(archive)
    data = restore_range(archive, h, blocks, 0, h.original_size)
    for entry, size in entries:
        result.append(entry._replace(data=data[pos:pos + size]))
        pos += size
    return result


def decompress_one(archive, name):
    """Return one file. Only the blocks that hold it are decoded and checked."""
    h, blocks, entries = read_layout(archive)
    pos = 0
    for entry, size in entries:
        if entry.name == name and entry.kind != EMPTY_FOLDER:
            return entry._replace(data=restore_range(archive, h, blocks, pos, pos + size))
        pos += size
    if any(entry.name == name or entry.name.startswith(name + "/") for entry, _ in entries):
        raise KeyError(f"--only takes out one file, but this is a folder: {name}")
    raise KeyError(f"not in the archive (inspect shows the names): {name}")


def read_layout(archive):
    """Return (header, blocks, entries) after all checks that need no decoding."""
    block_size, listing, start, end = read_list(archive)
    blocks, entries = parse_list(listing, block_size, end - start)
    if archive[5] & SINGLE and not is_single([entry for entry, _ in entries]):
        raise ArchiveError("marked as a single file, but holds something else")
    return Header(block_size, sum(size for _, size in entries), len(blocks), b""), blocks, entries


def restore_range(archive, h, blocks, start, end):
    """Return the bytes from start to end of the joined files."""
    if start == end:
        return b""
    first, last = start // h.block_size, (end - 1) // h.block_size
    data = bytearray()
    pos = START_SIZE if archive[5] & TRAILER else HEADER_SIZE
    pos += sum(body_len for _, body_len, _ in blocks[:first])
    for i in range(first, last + 1):
        codec, body_len, digest = blocks[i]
        block = DECODERS[codec](archive[pos:pos + body_len], block_length(h, i))
        if hashlib.sha256(block).digest() != digest:
            raise ArchiveError(f"block {i}: checksum does not match")
        data += block
        pos += body_len
    return bytes(data[start - first * h.block_size:end - first * h.block_size])
