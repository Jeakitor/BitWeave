"""Command-line front end: compress, decompress, inspect.

Exit codes: 0 success, 1 file or system error, 2 bad arguments (argparse),
3 malformed or damaged archive, 4 size limit exceeded, 5 a new archive failed its check
(a bug in BitWeave), 130 stopped with Ctrl+C.
"""

import argparse
import os
import sys

from bitweave import __version__, engine
from bitweave.archive import (CODEC_HUFFMAN, CODEC_LZ77, CODEC_LZW, CODEC_RAW, MAX_BLOCK_SIZE,
                              MIN_BLOCK_SIZE, ArchiveError, SizeLimitError, block_length,
                              read_archive_file, read_input_file, unpack)

CODEC_NAMES = {CODEC_RAW: "raw", CODEC_HUFFMAN: "huffman", CODEC_LZW: "lzw", CODEC_LZ77: "lz77"}


class CheckFailed(Exception):
    """A new archive does not restore its input."""


def block_size(text):
    n = int(text)  # argparse turns ValueError into a usage error
    if not MIN_BLOCK_SIZE <= n <= MAX_BLOCK_SIZE:
        raise argparse.ArgumentTypeError(f"must be {MIN_BLOCK_SIZE}..{MAX_BLOCK_SIZE} bytes")
    return n


def check_output(path, overwrite, source):
    """Fail before the slow work. shortcut: a file created after this check is still replaced."""
    folder = os.path.dirname(path) or "."
    if not os.path.isdir(folder):
        raise FileNotFoundError(f"output folder does not exist: {folder}")
    if os.path.exists(path):
        if not os.path.isfile(path):
            raise FileExistsError(f"output is not a regular file: {path}")
        if os.path.samefile(source, path):
            raise FileExistsError(f"input and output are the same file: {path}")
        if not overwrite:
            raise FileExistsError(f"output already exists (use --overwrite to replace it): {path}")


def check_archive(archive, data):
    """Restore a new archive in memory, so success means the input can really be restored."""
    try:
        good = engine.decompress(archive) == data
    except ArchiveError:
        good = False
    if not good:
        raise CheckFailed("the new archive does not restore the input, so it was not written")


def write_output(path, data):
    """Write beside the target, then rename, so a failure never leaves a partial output (D17)."""
    tmp = f"{path}.{os.getpid()}.tmp"
    f = open(tmp, "xb")
    try:
        with f:
            f.write(data)
        os.replace(tmp, path)
    except BaseException:  # includes Ctrl+C
        os.remove(tmp)
        raise


def size_summary(n, a):
    if n == 0:
        return f"0 -> {a} bytes, ratio n/a, saved n/a"
    return f"{n} -> {a} bytes, ratio {n / a:.3f}, saved {100 * (1 - a / n):.2f}%"


# File names are never printed to stdout: a redirected Windows stdout may be unable to encode them.

def cmd_compress(args):
    check_output(args.output, args.overwrite, args.input)
    data = read_input_file(args.input)
    archive, infos = engine.compress(data, args.block_size, all_codecs=args.all_codecs)
    check_archive(archive, data)
    write_output(args.output, archive)
    if args.report:
        tried = [c for c in CODEC_NAMES if args.all_codecs or c in engine.DEFAULT_CODECS]
        names = [CODEC_NAMES[c] for c in tried]
        print(f"{'block':>6} {'original':>9} " + " ".join(f"{s:>9}" for s in names) + "  chosen")
        for i, info in enumerate(infos):
            sizes = " ".join(f"{info.sizes[c]:>9}" for c in tried)
            print(f"{i:>6} {info.orig_len:>9} {sizes}  {CODEC_NAMES[info.codec]}")
    print(size_summary(len(data), len(archive)) + ", restore checked")


def cmd_decompress(args):
    check_output(args.output, args.overwrite, args.archive)
    data = engine.decompress(read_archive_file(args.archive))
    write_output(args.output, data)
    print(f"{len(data)} bytes restored, SHA-256 matches")


def cmd_inspect(args):
    data = read_archive_file(args.archive)
    h, blocks = unpack(data)
    print(f"version     {h.version}")
    print(f"block size  {h.block_size}")
    print(f"blocks      {h.block_count}")
    print(f"sha-256     {h.sha256.hex()}")
    print(f"size        {size_summary(h.original_size, len(data))}")
    if blocks:
        print(f"\n{'block':>6} {'original':>9} {'stored':>9}  codec")
    for i, (codec, body) in enumerate(blocks):
        print(f"{i:>6} {block_length(h, i):>9} {len(body):>9}  {CODEC_NAMES[codec]}")
    print("\nLayout only: block contents were not decoded or checked.")


def build_parser():
    parser = argparse.ArgumentParser(prog="bitweave", description="Lossless block compressor.")
    parser.add_argument("--version", action="version", version=f"bitweave {__version__}")
    sub = parser.add_subparsers(dest="command", required=True)

    p = sub.add_parser("compress", help="compress a file into a .bwv archive")
    p.add_argument("input")
    p.add_argument("output")
    p.add_argument("--block-size", type=block_size, default=engine.DEFAULT_BLOCK_SIZE,
                   metavar="BYTES", help="default: %(default)s")
    p.add_argument("--report", action="store_true", help="show the size of each codec tried, per block")
    p.add_argument("--all-codecs", action="store_true",
                   help="also try Huffman and LZW alone: slower, rarely smaller")
    p.add_argument("--overwrite", action="store_true", help="replace an existing output file")
    p.set_defaults(run=cmd_compress)

    p = sub.add_parser("decompress", help="restore the original file from an archive")
    p.add_argument("archive")
    p.add_argument("output")
    p.add_argument("--overwrite", action="store_true", help="replace an existing output file")
    p.set_defaults(run=cmd_decompress)

    p = sub.add_parser("inspect", help="show an archive's header and block layout")
    p.add_argument("archive")
    p.set_defaults(run=cmd_inspect)
    return parser


def main(argv=None):
    args = build_parser().parse_args(argv)
    try:
        args.run(args)
    except SizeLimitError as e:
        print(f"bitweave: size limit: {e}", file=sys.stderr)
        return 4
    except ArchiveError as e:
        print(f"bitweave: bad archive: {e}", file=sys.stderr)
        return 3
    except OSError as e:
        print(f"bitweave: {e}", file=sys.stderr)
        return 1
    except CheckFailed as e:
        print(f"bitweave: internal error: {e}", file=sys.stderr)
        return 5
    except KeyboardInterrupt:
        print("bitweave: stopped", file=sys.stderr)
        return 130
    return 0


if __name__ == "__main__":
    sys.exit(main())
