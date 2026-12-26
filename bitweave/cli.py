"""Command-line front end: compress, decompress, inspect.

A single file becomes a format version 2 archive, folders and several files version 3.

Exit codes: 0 success, 1 file or system error, 2 bad arguments (argparse),
3 malformed or damaged archive, 4 size limit exceeded, 5 a new archive failed its check
(a bug in BitWeave), 130 stopped with Ctrl+C.
"""

import argparse
import os
import shutil
import sys
import time
from pathlib import Path

from bitweave import __version__, engine, files, folder
from bitweave.archive import (CODEC_HUFFMAN, CODEC_LZ77, CODEC_LZW, CODEC_RAW, MAX_BLOCK_SIZE,
                              MAX_ORIGINAL, MIN_BLOCK_SIZE, ArchiveError, SizeLimitError,
                              archive_version, block_length, read_archive_file, read_input_file,
                              unpack)

CODEC_NAMES = {CODEC_RAW: "raw", CODEC_HUFFMAN: "huffman", CODEC_LZW: "lzw", CODEC_LZ77: "lz77"}


CHECK_FAILED = "the new archive does not restore the input, so it was not written"


class CheckFailed(Exception):
    """A new archive does not restore its input."""


def block_size(text):
    n = int(text)  # argparse turns ValueError into a usage error
    if not MIN_BLOCK_SIZE <= n <= MAX_BLOCK_SIZE:
        raise argparse.ArgumentTypeError(f"must be {MIN_BLOCK_SIZE}..{MAX_BLOCK_SIZE} bytes")
    return n


def check_output_folder(path):
    parent = os.path.dirname(path) or "."
    if not os.path.isdir(parent):
        raise FileNotFoundError(f"output folder does not exist: {parent}")


def check_output(path, overwrite, sources):
    """Fail before the slow work. shortcut: a file created after this check is still replaced."""
    check_output_folder(path)
    if os.path.exists(path):
        if not os.path.isfile(path):
            raise FileExistsError(f"output is not a regular file: {path}")
        if any(os.path.samefile(source, path) for source in sources):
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
        raise CheckFailed(CHECK_FAILED)


def write_folder(path, entries):
    """Restore beside the target, then rename, so a failure never leaves a partial folder."""
    tmp = f"{path}.{os.getpid()}.tmp"
    os.mkdir(tmp)  # fails if it exists, so everything in it is ours
    try:
        files.restore(entries, tmp)
        rename_folder(tmp, path)
    except BaseException:  # includes Ctrl+C
        try:
            shutil.rmtree(tmp, ignore_errors=True)  # the first error is the one to report
        except RecursionError:  # very deep folders, before Python 3.13
            pass
        if os.path.exists(tmp):
            print(f"bitweave: could not remove {tmp}", file=sys.stderr)
        raise


def rename_folder(tmp, path):
    """Windows refuses while a virus scanner still reads one of the new files, so try again."""
    for attempt in range(20):
        try:
            return os.rename(tmp, path)
        except PermissionError:
            if attempt == 19 or os.name != "nt" or os.path.lexists(path):
                raise
            time.sleep(0.1)


def write_output(path, data, entry=None):
    """Write beside the target, then rename, so a failure never leaves a partial output (D17)."""
    tmp = f"{path}.{os.getpid()}.tmp"
    f = open(tmp, "xb")
    try:
        with f:
            f.write(data)
        if entry:
            files.set_date(tmp, entry)
            if entry.kind == folder.EXECUTABLE:
                files.make_executable(tmp)
        os.replace(tmp, path)
    except BaseException:  # includes Ctrl+C
        os.remove(tmp)
        raise


def size_summary(n, a):
    if n == 0:
        return f"0 -> {a} bytes, ratio n/a, saved n/a"
    return f"{n} -> {a} bytes, ratio {n / a:.3f}, saved {100 * (1 - a / n):.2f}%"


def cmd_compress(args):
    check_output(args.output, args.overwrite, args.input)
    if len(args.input) > 1 or os.path.isdir(args.input[0]):
        return compress_folders(args)
    data = read_input_file(args.input[0])
    archive, infos = engine.compress(data, args.block_size, all_codecs=args.all_codecs)
    check_archive(archive, data)
    write_output(args.output, archive)
    print_report(args, infos)
    print(size_summary(len(data), len(archive)) + ", restore checked")


def compress_folders(args):
    # "compress *.txt --overwrite" without an archive name must not replace the last text file
    if os.path.exists(args.output) and archive_version(args.output) is None:
        raise FileExistsError("only a BitWeave archive can be replaced when compressing folders or "
                              f"several files: {args.output}")
    parent = Path(os.path.dirname(args.output)).resolve()
    for path in args.input:
        if os.path.isdir(path) and parent.is_relative_to(Path(path).resolve()):
            raise OSError(f"the archive cannot be inside a folder that is compressed: {args.output}")
    entries, skipped = files.read_folders(args.input, args.skip_links)
    archive, infos = folder.compress(entries, args.block_size, all_codecs=args.all_codecs)
    try:
        good = sorted(folder.decompress(archive)) == sorted(entries)
    except ArchiveError:
        good = False
    if not good:
        raise CheckFailed(CHECK_FAILED)
    write_output(args.output, archive)
    print_report(args, infos)
    summary = size_summary(sum(len(e.data) for e in entries), len(archive))
    print(f"{count(entries)}: {summary}, restore checked" +
          (f", {plural(skipped, 'link')} left out" if skipped else ""))


def plural(n, word):
    return f"{n} {word}" + ("" if n == 1 else "s")


def count(entries):
    empty = sum(e.kind == folder.EMPTY_FOLDER for e in entries)
    return plural(len(entries) - empty, "file") + (
        " and " + plural(empty, "empty folder") if empty else "")


def print_report(args, infos):
    if args.report:
        tried = [c for c in CODEC_NAMES if args.all_codecs or c in engine.DEFAULT_CODECS]
        names = [CODEC_NAMES[c] for c in tried]
        print(f"{'block':>6} {'original':>9} " + " ".join(f"{s:>9}" for s in names) + "  chosen")
        for i, info in enumerate(infos):
            sizes = " ".join(f"{info.sizes[c]:>9}" for c in tried)
            print(f"{i:>6} {info.orig_len:>9} {sizes}  {CODEC_NAMES[info.codec]}")


def read_folder_archive(path):
    """Return the archive, refusing sizes that this version cannot restore anyway."""
    limit = 4 * MAX_ORIGINAL + folder.MAX_LIST
    with open(path, "rb") as f:
        data = f.read(limit + 1)
    if len(data) > limit:
        raise SizeLimitError(f"archive exceeds {limit} bytes")
    return data


def cmd_decompress(args):
    if args.only is not None:
        return decompress_one(args)
    if archive_version(args.archive) == folder.VERSION:
        archive = read_folder_archive(args.archive)
        if archive[5:6] and archive[5] & folder.SINGLE:
            check_output(args.output, args.overwrite, [args.archive])
            (entry,) = folder.decompress(archive)
            write_output(args.output, entry.data, entry)
            print(f"{len(entry.data)} bytes restored, checksums match")
            return
        output = str(Path(args.output))  # without a "/" at the end
        check_output_folder(output)
        if os.path.lexists(output):
            raise FileExistsError("the archive holds a folder, which needs a new name, but this "
                                  f"exists: {output}")
        entries = folder.decompress(archive)
        files.check_names(entries)
        write_folder(output, entries)
        size = sum(len(e.data) for e in entries)
        print(f"{count(entries)}: {size} bytes restored, all checksums match")
        return
    check_output(args.output, args.overwrite, [args.archive])
    data = engine.decompress(read_archive_file(args.archive))
    write_output(args.output, data)
    print(f"{len(data)} bytes restored, SHA-256 matches")


def decompress_one(args):
    if archive_version(args.archive) not in (None, folder.VERSION):
        raise OSError("--only needs an archive of a folder or several files; this one holds a "
                      "single file, without a name")
    check_output(args.output, args.overwrite, [args.archive])
    try:
        entry = folder.decompress_one(read_folder_archive(args.archive), args.only)
    except KeyError as e:
        raise OSError(e.args[0]) from None
    write_output(args.output, entry.data, entry)
    print(f"{len(entry.data)} bytes restored, checksums match")


def inspect_folder(archive):
    h, blocks, entries = folder.read_layout(archive)
    print(f"version     {folder.VERSION}")
    print(f"block size  {h.block_size}")
    print(f"blocks      {len(blocks)}")
    print(f"content     {count([e for e, _ in entries])}")
    print(f"size        {size_summary(sum(size for _, size in entries), len(archive))}")
    if entries:
        print(f"\n{'size':>13}  {'changed (UTC)':19}  {'kind':7}  name")
    for e, size in entries:
        kind = ("file", "program", "folder")[e.kind]
        print(f"{size:>13}  {files.date(e.modified)}  {kind:7}  {files.printable(e.name)}")
    print("\nList only: file contents were not decoded or checked.")


def cmd_inspect(args):
    if archive_version(args.archive) == folder.VERSION:
        return inspect_folder(read_folder_archive(args.archive))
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

    p = sub.add_parser("compress", help="compress files or folders into a .bwv archive")
    p.add_argument("input", nargs="+", help="a file, a folder, or several of them")
    p.add_argument("output")
    p.add_argument("--block-size", type=block_size, default=engine.DEFAULT_BLOCK_SIZE,
                   metavar="BYTES", help="default: %(default)s")
    p.add_argument("--report", action="store_true", help="show the size of each codec tried, per block")
    p.add_argument("--all-codecs", action="store_true",
                   help="also try Huffman and LZW alone: slower, rarely smaller")
    p.add_argument("--skip-links", action="store_true",
                   help="leave out links inside folders instead of stopping")
    p.add_argument("--overwrite", action="store_true", help="replace an existing output file")
    p.set_defaults(run=cmd_compress)

    p = sub.add_parser("decompress", help="restore the original file or folder from an archive")
    p.add_argument("archive")
    p.add_argument("output")
    p.add_argument("--only", metavar="NAME",
                   help="take out one file of a folder, named as inspect shows it")
    p.add_argument("--overwrite", action="store_true", help="replace an existing output file")
    p.set_defaults(run=cmd_decompress)

    p = sub.add_parser("inspect", help="show an archive's header and its blocks or files")
    p.add_argument("archive")
    p.set_defaults(run=cmd_inspect)
    return parser


def main(argv=None):
    args = build_parser().parse_args(argv)
    if hasattr(sys.stdout, "reconfigure"):  # a redirected Windows stdout may not know all names
        sys.stdout.reconfigure(errors="backslashreplace")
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
