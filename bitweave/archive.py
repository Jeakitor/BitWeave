"""BitWeave v1 archive format: header, block records, validation and bounded file reads.

Must not import bitio or any codec module (one-way dependency, D22).
Block bodies are opaque here; only raw bodies have a structural length rule.
"""

import os
import struct
from typing import NamedTuple

MAGIC = b"BWV\x00"
VERSION = 1
HEADER_FORMAT = "<4sBIQI32s"     # magic, version, B, n, block_count, sha256
HEADER_SIZE = struct.calcsize(HEADER_FORMAT)
BLOCK_HEADER_FORMAT = "<BI"      # codec_id, body_len
BLOCK_HEADER_SIZE = struct.calcsize(BLOCK_HEADER_FORMAT)
MIN_BLOCK_SIZE = 1024
MAX_BLOCK_SIZE = 1 << 20
MAX_ORIGINAL = 64 * (1 << 20)
CODEC_RAW, CODEC_HUFFMAN, CODEC_LZW = 0, 1, 2
VALID_CODECS = (CODEC_RAW, CODEC_HUFFMAN, CODEC_LZW)
MAX_BODY_OVERHEAD = 292          # Huffman worst case: 32 + 256 + 4 bytes of metadata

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
    # every valid body is at most 4m + 292 bytes
    return HEADER_SIZE + (BLOCK_HEADER_SIZE + MAX_BODY_OVERHEAD) * h.block_count + 4 * h.original_size


def parse_header(head):
    if len(head) != HEADER_SIZE:
        raise ArchiveError(f"header must be {HEADER_SIZE} bytes, got {len(head)}")
    magic, version, block_size, n, count, digest = struct.unpack(HEADER_FORMAT, head)
    if magic != MAGIC:
        raise ArchiveError("not a BitWeave archive (bad magic)")
    if version != VERSION:
        raise ArchiveError(f"unsupported version {version}")
    if not MIN_BLOCK_SIZE <= block_size <= MAX_BLOCK_SIZE:
        raise ArchiveError(f"block size {block_size} out of range")
    # count before limit: a corrupted n almost always breaks this and is reported as malformed
    if count != expected_block_count(n, block_size):
        raise ArchiveError(f"block count {count} inconsistent with size {n}")
    if n > MAX_ORIGINAL:
        raise SizeLimitError(f"original size {n} exceeds the {MAX_ORIGINAL}-byte limit")
    return Header(block_size, n, count, digest)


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
    blocks = []
    pos = HEADER_SIZE
    for i in range(h.block_count):
        if pos + BLOCK_HEADER_SIZE > len(data):
            raise ArchiveError(f"block {i}: truncated block header")
        codec, body_len = struct.unpack_from(BLOCK_HEADER_FORMAT, data, pos)
        pos += BLOCK_HEADER_SIZE
        if codec not in VALID_CODECS:
            raise ArchiveError(f"block {i}: invalid codec id {codec}")
        if body_len > len(data) - pos:
            raise ArchiveError(f"block {i}: body length {body_len} exceeds remaining data")
        if codec == CODEC_RAW and body_len != block_length(h, i):
            raise ArchiveError(f"block {i}: raw body length {body_len} != {block_length(h, i)}")
        blocks.append((codec, bytes(data[pos:pos + body_len])))
        pos += body_len
    if pos != len(data):
        raise ArchiveError(f"{len(data) - pos} unexpected trailing bytes")
    return h, blocks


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


def read_input_file(path):
    """Size-checked input read: refuses oversized files before reading them."""
    if os.stat(path).st_size > MAX_ORIGINAL:
        raise SizeLimitError(f"input exceeds the {MAX_ORIGINAL}-byte limit")
    with open(path, "rb") as f:
        data = f.read(MAX_ORIGINAL + 1)  # bounded even if the file grew after stat
    if len(data) > MAX_ORIGINAL:
        raise SizeLimitError(f"input exceeds the {MAX_ORIGINAL}-byte limit")
    return data
