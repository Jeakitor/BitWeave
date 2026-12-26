"""Check BitWeave's encryption against the official `age` program, in both directions.

    python age_official.py <bitweave program> <age program>

Works on Linux and macOS only, because `age` accepts passwords only from a terminal.
"""

import os
import pty
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))

from bitweave import folder  # noqa: E402

PASSWORD = "correct horse battery \u00fc"


def with_terminal(*command):
    """Run a program and give the password wherever it asks for one."""
    pid, terminal = pty.fork()
    if pid == 0:
        os.execvp(command[0], command)
    shown = b""
    answered = 0
    try:
        while data := os.read(terminal, 1000):  # macOS returns b"" at the end of the program
            shown += data
            if shown.rstrip().endswith(b":") and shown.count(b":", answered):
                answered = len(shown)
                time.sleep(0.3)  # typing is hidden just after the prompt
                os.write(terminal, PASSWORD.encode() + b"\n")
    except OSError:  # Linux reports the end like this
        pass
    code = os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1])
    os.close(terminal)
    if code:
        sys.exit(f"{command[0]} failed: {code}\n{shown.decode(errors='replace')}")


def main():
    bitweave, age = map(os.path.abspath, sys.argv[1:3])
    with tempfile.TemporaryDirectory() as tmp:
        os.chdir(tmp)
        Path("password").write_text(PASSWORD, encoding="utf-8")
        files = {"a.txt": b"some text " * 50_000, "b/c.bin": os.urandom(200_000), "empty": b""}
        for name, data in files.items():
            path = Path("in", name)
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)

        def run(*argv):
            subprocess.run([bitweave, *argv, "--password-file", "password"], check=True)

        run("compress", "in", "ours.bwv", "--encrypt")
        with_terminal(age, "--decrypt", "--output", "plain.bwv", "ours.bwv")
        entries = folder.decompress(Path("plain.bwv").read_bytes())  # the Python version
        assert {e.name: e.data for e in entries} == files

        with_terminal(age, "--passphrase", "--output", "theirs.bwv", "plain.bwv")
        run("decompress", "theirs.bwv", "out")
        for name, data in files.items():
            assert Path("out", name).read_bytes() == data, name
    print("both directions work with the official age program")


if __name__ == "__main__":
    main()
