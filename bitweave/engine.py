"""Block splitting, adaptive codec selection and whole-archive compress/decompress."""

import hashlib
from dataclasses import dataclass

from bitweave import huffman, lz77, lzw
from bitweave.archive import (CODEC_HUFFMAN, CODEC_LZ77, CODEC_LZW, CODEC_RAW, MAX_BLOCK_SIZE,
                              MAX_ORIGINAL, MIN_BLOCK_SIZE, ArchiveError, SizeLimitError, block_length, pack,
                              unpack)

DEFAULT_BLOCK_SIZE = 262144  # larger blocks give smaller archives but need more memory (D34)
# Tried for every block unless asked otherwise. Huffman or LZW alone almost never beat LZ77 (D31).
DEFAULT_CODECS = (CODEC_RAW, CODEC_LZ77)

# codec id -> encode(block). Order matters: on equal size the earlier codec wins.
ENCODERS = {CODEC_RAW: bytes, CODEC_HUFFMAN: huffman.encode, CODEC_LZW: lzw.encode,
            CODEC_LZ77: lz77.encode}
# codec id -> decode(body, original block length). unpack() already checked raw body lengths.
DECODERS = {CODEC_RAW: lambda body, m: body, CODEC_HUFFMAN: huffman.decode, CODEC_LZW: lzw.decode,
            CODEC_LZ77: lz77.decode}


@dataclass
class BlockInfo:
    codec: int
    orig_len: int
    sizes: dict  # codec id -> candidate body size, for every codec tried


def compress(data, block_size=DEFAULT_BLOCK_SIZE, force=None, all_codecs=False):
    """Return (archive, [BlockInfo]). Each block keeps the smallest result of DEFAULT_CODECS, or
    of every codec if all_codecs is true. force=<codec id> uses only that codec, even when the
    result is larger."""
    if not isinstance(data, (bytes, bytearray)):
        raise TypeError("data must be bytes or bytearray")
    if len(data) > MAX_ORIGINAL:
        raise SizeLimitError(f"input exceeds the {MAX_ORIGINAL}-byte limit")
    candidates = check_options(block_size, force, all_codecs)
    blocks, infos = [], []
    for start in range(0, len(data), block_size):
        body, info = compress_block(bytes(data[start:start + block_size]), candidates)
        blocks.append((info.codec, body))
        infos.append(info)
    archive = pack(len(data), block_size, hashlib.sha256(data).digest(), blocks)
    return archive, infos


def check_options(block_size, force=None, all_codecs=False):
    """Return the codecs to try."""
    if type(block_size) is not int or not MIN_BLOCK_SIZE <= block_size <= MAX_BLOCK_SIZE:
        raise ValueError(f"block size must be {MIN_BLOCK_SIZE}..{MAX_BLOCK_SIZE}")
    if force is not None and (type(force) is not int or force not in ENCODERS):
        raise ValueError(f"unknown codec {force!r}")
    if force is not None:
        return (force,)
    return ENCODERS if all_codecs else DEFAULT_CODECS


def compress_block(block, candidates):
    """Return (body, BlockInfo) for the codec with the smallest result."""
    bodies = {c: ENCODERS[c](block) for c in candidates}
    sizes = {c: len(body) for c, body in bodies.items()}
    codec = min(sizes, key=sizes.get)  # min() returns the first of equal sizes
    return bodies[codec], BlockInfo(codec, len(block), sizes)


def decompress(archive):
    h, blocks = unpack(archive)
    out = bytearray()
    for i, (codec, body) in enumerate(blocks):
        out += DECODERS[codec](body, block_length(h, i))
    if hashlib.sha256(out).digest() != h.sha256:
        raise ArchiveError("SHA-256 mismatch: reconstructed content differs from stored digest")
    return bytes(out)
