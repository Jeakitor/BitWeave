"""Check that the Rust and the Python version of BitWeave behave the same.

    cargo build --release --bins --examples
    python tests/compare.py <path to the pipe program> [seconds] [seed]

Compressing must give the same bytes, and damaged archives the same result or the same error.
"""

import base64
import os
import random
import struct
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT), str(ROOT / "tests")]

from bitweave import engine                                     # noqa: E402
from bitweave.archive import ArchiveError, SizeLimitError       # noqa: E402
from test_v1_compat import SAMPLES                              # noqa: E402

DEFAULT, ALL, DECOMPRESS = 4, 5, 6  # operations of examples/pipe.rs; 0..3 force one codec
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


def python(operation, data, block_size=0):
    try:
        if operation == DECOMPRESS:
            return b"=", engine.decompress(data)
        force = operation if operation < DEFAULT else None
        return b"=", engine.compress(data, block_size, force, operation == ALL)[0]
    except tuple(KINDS) as e:
        return KINDS[type(e)], str(e).encode()


def check(rust, operation, data, block_size=0):
    """Return the common answer, or save the input and stop if there is none."""
    ours, theirs = python(operation, data, block_size), rust.call(operation, data, block_size)
    if operation == DECOMPRESS and ours[0] == b"S" and theirs[0] in b"AS":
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
    files = 0
    source = b"".join(p.read_bytes() for p in sorted((ROOT / "bitweave").glob("*.py")))
    for operation in range(DECOMPRESS):
        for block_size in (1024, 262144):
            files += check(rust, operation, source, block_size)[0] == b"="

    trips = broken = accepted = 0
    messages = set()
    while time.monotonic() < end:
        data = random_data(r)
        operation = r.randrange(DECOMPRESS)
        _, archive = check(rust, operation, data, r.choice((1024, 4096, 262144)))
        assert check(rust, DECOMPRESS, archive) == (b"=", data)
        trips += 1
        for _ in range(20):
            status, result = check(rust, DECOMPRESS, damage(r, archive))
            broken += 1
            if status == b"=":
                accepted += 1
                assert result == data, "a damaged archive gave wrong data"
            else:
                messages.add("".join(c for c in result.decode() if not c.isdigit()))
    print(f"seed {seed}: {files} source runs, {trips} random inputs and {broken} damaged archives: "
          f"no difference. {accepted} damaged ones still gave the right data. "
          f"{len(messages)} kinds of error message seen.")


if __name__ == "__main__":
    main()
