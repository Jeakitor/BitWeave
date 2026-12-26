"""BitWeave archive format (versions 1 and 2): header, block records, validation, file reads.

Version 2 has the same layout and adds codec 3. Version 2 is written; both are read.

Must not import bitio or any codec module (one-way dependency, D22).
Block bodies are opaque here; only raw bodies have a structural length rule.
"""

import os
import struct
from typing import NamedTuple

MAGIC = b"BWV\x00"
VERSION = 2                      # written; READABLE_VERSIONS lists what can be read
HEADER_FORMAT = "<4sBIQI32s"     # magic, version, B, n, block_count, sha256
HEADER_SIZE = struct.calcsize(HEADER_FORMAT)
BLOCK_HEADER_FORMAT = "<BI"      # codec_id, body_len
BLOCK_HEADER_SIZE = struct.calcsize(BLOCK_HEADER_FORMAT)
MIN_BLOCK_SIZE = 1024
MAX_BLOCK_SIZE = 1 << 20
MAX_ORIGINAL = 64 * (1 << 20)
CODEC_RAW, CODEC_HUFFMAN, CODEC_LZW, CODEC_LZ77 = 0, 1, 2, 3
CODECS_BY_VERSION = {1: (CODEC_RAW, CODEC_HUFFMAN, CODEC_LZW),
                     2: (CODEC_RAW, CODEC_HUFFMAN, CODEC_LZW, CODEC_LZ77)}
READABLE_VERSIONS = tuple(CODECS_BY_VERSION)
VALID_CODECS = CODECS_BY_VERSION[VERSION]
# worst-case metadata: Huffman 32 + 256 + 4 bytes, LZ77 34 + 265 + 3 + 20 + 4 bytes
MAX_BODY_OVERHEAD = {1: 292, 2: 326}

assert HEADER_SIZE == 53 and BLOCK_HEADER_SIZE == 5


class BitWeaveError(Exception):
    """Base class for all BitWeave errors."""


class ArchiveError(BitWeaveError):
    """Archive is truncated, malformed or fails verification."""


class SizeLimitError(BitWeaveError):
    """Input or declared original size exceeds the supported limit."""


class Header(NamedTuple):
    block_size: int
    original_size: int
    block_count: int
    sha256: bytes
    version: int = VERSION


def expected_block_count(n, block_size):
    return -(-n // block_size)   # ceil division


def block_length(h, i):
    """Derived original length of block i (lengths are never stored, D13)."""
    if i < h.block_count - 1:
        return h.block_size
    return h.original_size - h.block_size * (h.block_count - 1)


def min_archive_size(h):
    return HEADER_SIZE + BLOCK_HEADER_SIZE * h.block_count


def max_archive_size(h):
    # codes are at most 32 bits per original byte, so a body is at most 4m + metadata bytes
    overhead = BLOCK_HEADER_SIZE + MAX_BODY_OVERHEAD[h.version]
    return HEADER_SIZE + overhead * h.block_count + 4 * h.original_size


def parse_header(head):
    if len(head) != HEADER_SIZE:
        raise ArchiveError(f"header must be {HEADER_SIZE} bytes, got {len(head)}")
    magic, version, block_size, n, count, digest = struct.unpack(HEADER_FORMAT, head)
    if magic != MAGIC:
        raise ArchiveError("not a BitWeave archive (bad magic)")
    if version not in READABLE_VERSIONS:
        raise ArchiveError(f"unsupported version {version}")
    if not MIN_BLOCK_SIZE <= block_size <= MAX_BLOCK_SIZE:
        raise ArchiveError(f"block size {block_size} out of range")
    # count before limit: a corrupted n almost always breaks this and is reported as malformed
    if count != expected_block_count(n, block_size):
        raise ArchiveError(f"block count {count} inconsistent with size {n}")
    if n > MAX_ORIGINAL:
        raise SizeLimitError(f"original size {n} exceeds the {MAX_ORIGINAL}-byte limit")
    return Header(block_size, n, count, digest, version)


def pack(n, block_size, sha, blocks):
    """Build an archive. Inputs come from the engine, so bad arguments are ValueErrors."""
    if not MIN_BLOCK_SIZE <= block_size <= MAX_BLOCK_SIZE:
        raise ValueError(f"block size {block_size} out of range")
    if n > MAX_ORIGINAL:
        raise SizeLimitError(f"original size {n} exceeds the {MAX_ORIGINAL}-byte limit")
    if len(sha) != 32:
        raise ValueError("sha must be 32 bytes")
    if len(blocks) != expected_block_count(n, block_size):
        raise ValueError("block count does not match n and block size")
    parts = [struct.pack(HEADER_FORMAT, MAGIC, VERSION, block_size, n, len(blocks), sha)]
    for codec, body in blocks:
        if codec not in VALID_CODECS:
            raise ValueError(f"invalid codec {codec}")
        parts.append(struct.pack(BLOCK_HEADER_FORMAT, codec, len(body)))
        parts.append(body)
    return b"".join(parts)


def unpack(data):
    """Validate structure and return (header, [(codec, body), ...]). Bodies are not decoded."""
    if len(data) < HEADER_SIZE:
        raise ArchiveError("archive shorter than header")
    h = parse_header(data[:HEADER_SIZE])
    if not min_archive_size(h) <= len(data) <= max_archive_size(h):
        raise ArchiveError(f"archive size {len(data)} outside valid bounds")
    return h, read_blocks(h, data, HEADER_SIZE)


def read_blocks(h, data, pos):
    """Return the block records from pos to the end of data, which they must fill exactly."""
    blocks = []
    for i in range(h.block_count):
        if pos + BLOCK_HEADER_SIZE > len(data):
            raise ArchiveError(f"block {i}: truncated block header")
        codec, body_len = struct.unpack_from(BLOCK_HEADER_FORMAT, data, pos)
        pos += BLOCK_HEADER_SIZE
        if codec not in CODECS_BY_VERSION[h.version]:
            raise ArchiveError(f"block {i}: invalid codec id {codec} for version {h.version}")
        if body_len > len(data) - pos:
            raise ArchiveError(f"block {i}: body length {body_len} exceeds remaining data")
        if codec == CODEC_RAW and body_len != block_length(h, i):
            raise ArchiveError(f"block {i}: raw body length {body_len} != {block_length(h, i)}")
        if body_len > 4 * block_length(h, i) + MAX_BODY_OVERHEAD[h.version]:
            raise ArchiveError(f"block {i}: body length {body_len} impossible for "
                               f"{block_length(h, i)} bytes")
        blocks.append((codec, bytes(data[pos:pos + body_len])))
        pos += body_len
    if pos != len(data):
        raise ArchiveError(f"{len(data) - pos} unexpected trailing bytes")
    return blocks


def read_archive_file(path):
    """Bounded archive read (D16): size and header are checked before the body is read."""
    size = os.stat(path).st_size
    if size < HEADER_SIZE:
        raise ArchiveError("file shorter than archive header")
    with open(path, "rb") as f:
        head = f.read(HEADER_SIZE)
        if len(head) != HEADER_SIZE:
            raise ArchiveError("short read of header")
        h = parse_header(head)
        if not min_archive_size(h) <= size <= max_archive_size(h):
            raise ArchiveError(f"file size {size} outside valid bounds for this header")
        rest = f.read(size - HEADER_SIZE)
        if len(rest) != size - HEADER_SIZE:
            raise ArchiveError("short read: file changed while reading")
        if f.read(1):
            raise ArchiveError("file grew while reading")
    return head + rest


AGE_MAGIC = b"age-encryption.org/"  # start of an encrypted archive


def archive_version(path):
    """Return the version byte, or None if this is no BitWeave archive."""
    with open(path, "rb") as f:
        head = f.read(len(AGE_MAGIC))
    if head == AGE_MAGIC:
        raise OSError(f"encrypted, which only the Rust version of BitWeave supports: {path}")
    return head[4] if len(head) >= 5 and head[:4] == MAGIC else None


def read_input_file(path):
    """Size-checked input read: refuses oversized files before reading them."""
    if os.stat(path).st_size > MAX_ORIGINAL:
        raise SizeLimitError(f"input exceeds the {MAX_ORIGINAL}-byte limit")
    with open(path, "rb") as f:
        data = f.read(MAX_ORIGINAL + 1)  # bounded even if the file grew after stat
    if len(data) > MAX_ORIGINAL:
        raise SizeLimitError(f"input exceeds the {MAX_ORIGINAL}-byte limit")
    return data
