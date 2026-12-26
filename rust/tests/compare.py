"""Check that the Rust and the Python version of BitWeave behave the same.

    cargo build --release --bins --examples
    python tests/compare.py <path to the pipe program> [seconds] [seed]

Compressing must give the same bytes, and damaged archives the same result or the same error.
Half of the time goes to single files (format version 2), half to folders (version 3).
"""

import base64
import os
import posixpath
import random
import struct
import subprocess
import sys
import time
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT), str(ROOT / "tests")]

from bitweave import engine, folder                             # noqa: E402
from bitweave.archive import ArchiveError, SizeLimitError       # noqa: E402
from test_v1_compat import SAMPLES                              # noqa: E402

DEFAULT, ALL, DECOMPRESS = 4, 5, 6  # operations of examples/pipe.rs; 0..3 force one codec
FILES = 10  # added to them for version 3
FORWARD = 20  # the same, written from start to end as for encryption
KINDS = {ArchiveError: b"A", SizeLimitError: b"S", ValueError: b"V"}


class Rust:
    def __init__(self, program):
        self.process = subprocess.Popen([os.path.abspath(program)], stdin=subprocess.PIPE,
                                        stdout=subprocess.PIPE)

    def call(self, operation, data, block_size=0):
        pipe = self.process
        pipe.stdin.write(struct.pack("<BII", operation, block_size, len(data)) + data)
        pipe.stdin.flush()
        head = pipe.stdout.read(5)
        if len(head) < 5:
            sys.exit(f"the Rust program stopped: exit code {pipe.wait()}")
        status, size = struct.unpack("<cI", head)
        return status, pipe.stdout.read(size)


def pack_files(entries):
    return b"".join(struct.pack(folder.ENTRY_FORMAT, e.kind, len(e.data), e.modified,
                                len(e.name.encode())) + e.name.encode() + e.data
                    for e in entries) + b"."


def python(operation, data, block_size=0):
    """`data` is a list of entries when compressing for version 3."""
    try:
        if operation == FILES + DECOMPRESS:
            return b"=", pack_files(folder.decompress(data))
        if operation >= FILES:
            flags = 0
            if operation >= FORWARD:
                flags = folder.TRAILER | (folder.SINGLE if folder.is_single(data) else 0)
            operation %= FILES
            force = operation if operation < DEFAULT else None
            return b"=", folder.compress(data, block_size, force, operation == ALL, flags)[0]
        if operation == DECOMPRESS:
            return b"=", engine.decompress(data)
        force = operation if operation < DEFAULT else None
        return b"=", engine.compress(data, block_size, force, operation == ALL)[0]
    except tuple(KINDS) as e:
        return KINDS[type(e)], str(e).encode()


def check(rust, operation, data, block_size=0):
    """Return the common answer, or save the input and stop if there is none."""
    ours = python(operation, data, block_size)
    if isinstance(data, list):
        data = pack_files(data)
    theirs = rust.call(operation, data, block_size)
    if operation % FILES == DECOMPRESS and ours[0] == b"S" and theirs[0] in b"AS":
        return ours  # Rust has a higher size limit, so it may find another reason to refuse
    if ours != theirs:
        Path("difference.tmp").write_bytes(data)
        sys.exit(f"DIFFERENT for operation {operation}, block size {block_size}; the input is in "
                 f"difference.tmp\nPython: {ours[0]} {ours[1][:100]}\nRust:   {theirs[0]} {theirs[1][:100]}")
    return ours


def random_data(r):
    size = r.choice((r.randrange(40), r.randrange(3000), r.randrange(20000)))
    kind = r.randrange(5)
    if kind == 0:
        return r.randbytes(size)
    if kind == 1:  # few different bytes
        return bytes(r.choices(range(r.choice((1, 2, 3, 20))), k=size))
    if kind == 2:  # very uneven, which gives long codes
        return bytes(min(int(r.expovariate(0.3)), 255) for _ in range(size))
    words = [r.randbytes(r.randrange(1, 12)) for _ in range(r.randrange(1, 60))]
    data = b"".join(r.choices(words, k=size // 6 + 1))
    if kind == 3:
        return data
    return data[:size // 2] + bytes(size // 3) + data + r.randbytes(size // 9) + data  # mixed


def damage(r, archive):
    data = bytearray(archive)
    for _ in range(r.choice((1, 1, 1, 2, 5))):
        # most damage near the start, where the header and the code tables are
        i = r.randrange(min(len(data), r.choice((53, 60, 400, len(data)))))
        if r.randrange(3) == 0:  # or near the end, where version 3 has its list
            i = len(data) - 1 - r.randrange(min(len(data), 100))
        kind = r.randrange(6)
        if kind < 3:
            data[i] ^= 1 << r.randrange(8)
        elif kind == 3:
            data[i] = r.choice((0, 1, 255, r.randrange(256)))
        elif kind == 4 and len(data) > 1:
            del data[i:i + r.choice((1, 1, 4, len(data)))]
        else:
            data[i:i] = r.randbytes(r.choice((1, 4)))
        if not data:
            break
    return bytes(data)


def random_files(r):
    parts = ["a", "b", "B", "a!", "a.txt", "Ordner", "\u00fc", "\U0001f600", " ", "-", "NUL", "a\\b"]
    if r.randrange(8) == 0:
        parts += ["", ".", "..", "\0", "a/"]  # not allowed
    entries = []
    for _ in range(r.choice((0, 1, 2, 5, 12, 60))):
        name = "/".join(r.choices(parts, k=r.choice((1, 1, 2, 3, 5))))
        if r.randrange(4) or not entries:
            name += f"_{len(entries)}"  # mostly no conflicts
        kind = r.choice((folder.FILE, folder.FILE, folder.EXECUTABLE, folder.EMPTY_FOLDER))
        data = b"" if kind == folder.EMPTY_FOLDER else random_data(r)[:r.choice((0, 9, 1024, 20000))]
        entries.append(folder.Entry(name, kind, r.choice((0, -1, r.randrange(-2**63, 2**63))), data))
    return entries


def assert_safe(files):
    """Judge accepted names without using BitWeave's own rules."""
    names, taken, pos = [], set(), 0
    while files[pos:] != b".":
        _, size, _, length = struct.unpack_from(folder.ENTRY_FORMAT, files, pos)
        pos += struct.calcsize(folder.ENTRY_FORMAT)
        names.append(files[pos:pos + length].decode())
        pos += length + size
    for name in names:
        path = posixpath.join("/target", name)
        assert posixpath.normpath(path) == path and path.startswith("/target/"), name
        assert "\0" not in name and path not in taken, name
        taken.add(path)
    for name in names:
        for parent in PurePosixPath("/target", name).parents:
            assert str(parent) not in taken, name


def forge(r, archive):
    """Change the list or the header, then correct the checksum, as an attacker would."""
    block_size, listing, blocks_start, end = folder.read_list(archive)
    flags = archive[5] if r.randrange(4) else r.randrange(5)
    changed = bytearray(listing)
    counts = struct.calcsize(folder.COUNTS_FORMAT)
    first_entry = counts + struct.unpack_from("<I", listing)[0] * struct.calcsize(folder.BLOCK_FORMAT)
    for _ in range(r.choice((1, 1, 2))):
        start = r.choice((0, counts, first_entry, first_entry))
        if start >= len(changed):
            start = 0
        i = r.randrange(start, len(changed))
        kind = r.randrange(7)
        if kind == 0:
            changed[i] ^= 1 << r.randrange(8)
        elif kind == 1:
            changed[i] = r.choice(b"/.\0a\xff") if r.randrange(2) else r.randrange(4)
        elif kind == 2:
            changed[i] = (changed[i] + r.choice((-1, 1))) % 256
        elif kind == 3 and len(changed) > counts + 4:
            del changed[max(i, counts):max(i, counts) + r.choice((1, 19, 37))]
        elif kind == 4:
            changed[i:i] = r.choice((b"/", b"../", b"\0", r.randbytes(3)))
        elif kind == 5:
            changed += r.randbytes(r.choice((1, 20)))
        elif r.randrange(4) == 0:
            block_size = r.choice((1023, 1024, 4096, 1 << 20, (1 << 20) + 1))
    bodies = archive[blocks_start:end]
    if r.randrange(8) == 0:
        bodies = bodies[:-1] if r.randrange(2) else bodies + b"x"
    changed = bytes(changed)
    return folder.seal(block_size, bodies, changed, folder.join_blocks([(0, changed)]), flags)


def main():
    rust = Rust(sys.argv[1])
    seconds = float(sys.argv[2]) if len(sys.argv) > 2 else 20
    seed = int(sys.argv[3]) if len(sys.argv) > 3 else 1
    r = random.Random(seed)
    end = time.monotonic() + seconds

    for name, (_, _, text) in SAMPLES.items():  # archives in format version 1
        status, _ = check(rust, DECOMPRESS, base64.b64decode(text))
        assert status == b"=", name
    for size in (0, 1023, (1 << 20) + 1):
        assert check(rust, DEFAULT, b"x", size)[0] == b"V"
    files_run = 0
    source = b"".join(p.read_bytes() for p in sorted((ROOT / "bitweave").glob("*.py")))
    for operation in range(DECOMPRESS):
        for block_size in (1024, 262144):
            files_run += check(rust, operation, source, block_size)[0] == b"="

    trips = broken = accepted = forged = forged_accepted = 0
    messages = set()

    def broken_archive(operation, archive):
        status, result = check(rust, operation, archive)
        if status != b"=":
            messages.add("".join(c for c in result.decode() if not c.isdigit()))
        return status, result

    while time.monotonic() < end:
        operation = r.randrange(DECOMPRESS)
        block_size = r.choice((1024, 4096, 262144))
        if trips % 2:
            data, files = random_data(r), 0
        else:
            data, files = random_files(r), r.choice((FILES, FORWARD))
        trips += 1
        status, archive = check(rust, files + operation, data, block_size)
        if status == b"V":  # names that are not allowed
            messages.add("".join(c for c in archive.decode() if not c.isdigit()))
            continue
        files = min(files, FILES)  # reading makes no difference
        status, restored = check(rust, files + DECOMPRESS, archive)
        assert status == b"="
        if files:
            data = pack_files(sorted(data, key=lambda e: folder.order(e.name.encode())))
        assert restored == data
        for _ in range(20):
            status, result = broken_archive(files + DECOMPRESS, damage(r, archive))
            broken += 1
            if status == b"=":
                accepted += 1
                assert result == data, "a damaged archive gave wrong data"
        for _ in range(20 if files else 0):
            status, result = broken_archive(FILES + DECOMPRESS, forge(r, archive))
            forged += 1
            if status == b"=":
                forged_accepted += 1
                assert_safe(result)
    print(f"seed {seed}: {files_run} source runs, {trips} random inputs, {broken} damaged and "
          f"{forged} forged archives: no difference. {accepted} damaged ones still gave the right "
          f"data, {forged_accepted} forged ones were valid. "
          f"{len(messages)} kinds of error message seen.")
    if "--messages" in sys.argv:
        print(*sorted(messages), sep="\n")

if __name__ == "__main__":
    main()
