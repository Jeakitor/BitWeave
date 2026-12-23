"""Block splitting, codec selection and whole-archive compress/decompress.

M2: raw codec only. Huffman and LZW are added in M3/M4.
"""

import hashlib
from dataclasses import dataclass

from bitweave.archive import (CODEC_RAW, MAX_BLOCK_SIZE, MAX_ORIGINAL, MIN_BLOCK_SIZE,
                              ArchiveError, SizeLimitError, pack, unpack)

DEFAULT_BLOCK_SIZE = 65536
SUPPORTED_CODECS = (CODEC_RAW,)


@dataclass
class BlockInfo:
    codec: int
    orig_len: int
    sizes: dict  # codec id -> candidate body size


def compress(data, block_size=DEFAULT_BLOCK_SIZE, force=CODEC_RAW):
    if not isinstance(data, (bytes, bytearray)):
        raise TypeError("data must be bytes or bytearray")
    if len(data) > MAX_ORIGINAL:
        raise SizeLimitError(f"input exceeds the {MAX_ORIGINAL}-byte limit")
    if type(block_size) is not int or not MIN_BLOCK_SIZE <= block_size <= MAX_BLOCK_SIZE:
        raise ValueError(f"block size must be {MIN_BLOCK_SIZE}..{MAX_BLOCK_SIZE}")
    if force not in SUPPORTED_CODECS:
        raise ValueError(f"codec {force!r} not available in this build")

    blocks, infos = [], []
    for start in range(0, len(data), block_size):
        body = bytes(data[start:start + block_size])
        blocks.append((CODEC_RAW, body))
        infos.append(BlockInfo(CODEC_RAW, len(body), {CODEC_RAW: len(body)}))
    archive = pack(len(data), block_size, hashlib.sha256(data).digest(), blocks)
    return archive, infos


def decompress(archive):
    h, blocks = unpack(archive)
    out = bytearray()
    for i, (codec, body) in enumerate(blocks):
        if codec != CODEC_RAW:
            # valid v1 codec id, but its decoder is not built yet (M3/M4)
            raise ArchiveError(f"block {i}: codec {codec} not supported in this build")
        out += body
    if hashlib.sha256(out).digest() != h.sha256:
        raise ArchiveError("SHA-256 mismatch: reconstructed content differs from stored digest")
    return bytes(out)
