"""Create the benchmark dataset in bench/data/<category>/.  Run: py -m bench.make_dataset

Generated files use fixed seeds. The others are copied from the local Python installation, so
they differ between Python versions: compare the SHA-256 values in the results before comparing
numbers from two machines. Nothing is downloaded.
"""

import os
import pyexpat
import random
import sys
import sysconfig
from pydoc_data import topics

DATA_DIR = os.path.join(os.path.dirname(os.path.abspath(__file__)), "data")
SIZE = 256 * 1024  # one full block at the largest benchmarked block size


def generated_files():
    """{(category, name): bytes}, identical on every machine."""
    rng = random.Random(2026)
    rows = ["id,city,temperature,status\n"]
    for i in range(1, 20000):  # more than SIZE bytes; cut below
        rows.append(f"{i},{rng.choice(('Oslo', 'Lima', 'Cairo', 'Tokyo', 'Quito'))},"
                    f"{rng.randrange(-200, 400) / 10},{rng.choice(('ok', 'ok', 'ok', 'late'))}\n")
    table = "".join(rows).encode()
    noise = rng.randbytes(SIZE)
    phrase = b"All work and no play makes Jack a dull boy.\n"
    third = SIZE // 3
    return {
        ("table", "readings.csv"): table[:SIZE],
        ("repetitive", "zeros.bin"): bytes(SIZE),
        ("repetitive", "phrase.txt"): (phrase * (SIZE // len(phrase) + 1))[:SIZE],
        ("random", "random.bin"): noise,
        ("empty", "empty.bin"): b"",
        ("mixed", "mixed.bin"): table[:third] + noise[:third] + bytes(third),
    }


def local_files():
    """{(category, name): bytes} from the running Python installation."""
    lib = sysconfig.get_path("stdlib")
    out = {("text", "python-docs.txt"): "\n".join(topics.topics.values()).encode()[:SIZE]}
    paths = {
        ("text", "idle-news.txt"): os.path.join(lib, "idlelib", "News3.txt"),
        ("source", "pydecimal.py"): os.path.join(lib, "_pydecimal.py"),
        ("source", "typing.py"): os.path.join(lib, "typing.py"),
        ("binary", "python-executable.bin"): sys.executable,
        ("binary", "pyexpat-library.bin"): getattr(pyexpat, "__file__", ""),
        ("compressed", "idle_256.png"): os.path.join(lib, "idlelib", "Icons", "idle_256.png"),
    }
    for key, path in paths.items():
        if os.path.isfile(path):
            with open(path, "rb") as f:
                out[key] = f.read()
        else:
            print(f"skipped {'/'.join(key)}: not in this Python installation", file=sys.stderr)
    return out


def main(data_dir=DATA_DIR):
    for (category, name), data in {**generated_files(), **local_files()}.items():
        os.makedirs(os.path.join(data_dir, category), exist_ok=True)
        with open(os.path.join(data_dir, category, name), "wb") as f:
            f.write(data)
        print(f"{len(data):>8}  {category}/{name}")


if __name__ == "__main__":
    main()
