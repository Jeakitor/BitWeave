"""Check the age encryption of the Rust version with the official test files and age_reference.py.

    cargo build --release --examples
    python tests/age_check.py <path to the pipe program> [seed] [--messages]

--messages also prints why the program refused each file.
"""

import hashlib
import os
import random
import struct
import subprocess
import sys
import time
import zlib
from pathlib import Path

import age_reference as age
from age_reference import CHUNK, TAG, AgeError

FILES = Path(__file__).resolve().parent / "age"
# Of all names and contents. Line ends changed by git would make some of the tests worthless.
FILES_SHA256 = "d1da9b3d1eaa4bcf56f3f9025ceba2301bad352a2186adb34ca48ff6ce69fc3a"
KEYS = {"expect", "payload", "identity", "passphrase", "armored", "file key", "comment",
        "compressed"}

ENCRYPT, DECRYPT = 30, 31  # operations of examples/pipe.rs
OK = (b"\0", b"=")  # every other status is an error
LOG_N = 10  # what operation 30 uses
SEALED = CHUNK + TAG
PASSWORD = "Gr\u00fc\u00dfe \U0001f511".encode()


class Stopped(Exception):
    """It makes no sense to go on."""


class Program:
    def __init__(self, path):
        self.process = subprocess.Popen([os.path.abspath(path)], stdin=subprocess.PIPE,
                                        stdout=subprocess.PIPE)

    def call(self, operation, password, data):
        """Return whether it worked, and the result or the error message."""
        data = struct.pack("<H", len(password)) + password + data
        pipe = self.process
        pipe.stdin.write(struct.pack("<BII", operation, 1024, len(data)) + data)
        pipe.stdin.flush()
        head = pipe.stdout.read(5)
        if len(head) < 5:
            raise Stopped(f"the program stopped: exit code {pipe.wait()}")
        status, size = struct.unpack("<cI", head)
        return status in OK, pipe.stdout.read(size)


class Checker:
    def __init__(self, program, r):
        self.program = program
        self.r = r
        self.failures = []
        self.messages = []
        self.randoms = []  # salt, file key and nonce of everything the program encrypted
        self.accepted = self.refused = 0

    def fail(self, text):
        self.failures.append(text)

    def decrypt(self, name, data, password):
        """Return the answers of the program and of the reference; None means refused."""
        try:
            ok, answer = self.program.call(DECRYPT, password, data)
        except Stopped as e:
            raise Stopped(f"{name}: {e}")
        if not ok:
            self.messages.append((name, answer.decode(errors="replace")))
        try:
            ours = age.decrypt(data, password)
        except AgeError:
            ours = None
        return {"the program": answer if ok else None, "the reference": ours}

    def must_refuse(self, name, data, password=PASSWORD):
        self.refused += 1
        for who, answer in self.decrypt(name, data, password).items():
            if answer is not None:
                self.fail(f"{name}: {who} accepted it and returned {len(answer)} bytes")

    def must_accept(self, name, data, plain_sha256, password=PASSWORD):
        self.accepted += 1
        for who, answer in self.decrypt(name, data, password).items():
            if answer is None:
                self.fail(f"{name}: {who} refused it")
            elif hashlib.sha256(answer).hexdigest() != plain_sha256:
                self.fail(f"{name}: {who} returned wrong data ({len(answer)} bytes)")

    def encrypt(self, name, plain, password=PASSWORD):
        try:
            ok, file = self.program.call(ENCRYPT, password, plain)
        except Stopped as e:
            raise Stopped(f"{name}: {e}")
        if not ok:
            raise Stopped(f"{name}: the program cannot encrypt: {file.decode(errors='replace')}")
        return file

    def encrypt_and_split(self, name, plain):
        """Return the file and the length of its header."""
        file = self.encrypt(name, plain)
        try:
            return file, len(file) - len(age.read_header(file, PASSWORD)[1])
        except AgeError as e:
            raise Stopped(f"{name}: the reference refused what the program encrypted: {e}")


def random_values(r):
    return [r.randbytes(16) for _ in range(3)]  # salt, file key, nonce


def official_files(check):
    paths = sorted(p for p in FILES.iterdir() if p.name != "README.md" and p.name[0] != ".")
    digest = hashlib.sha256()
    for path in paths:
        content = path.read_bytes()
        digest.update(b"%s %d\n" % (path.name.encode(), len(content)) + content)
        head, _, file = content.partition(b"\n\n")
        lines = [line.split(": ", 1) for line in head.decode().split("\n")]
        fields = dict(lines)
        if set(fields) - KEYS:
            check.fail(f"{path.name}: unknown fields {set(fields) - KEYS}")
        if "compressed" in fields:
            assert fields["compressed"] == "zlib", path.name
            file = zlib.decompress(file)

        # "payload failure" files start with good data, but they are errors as a whole
        good = fields["expect"] == "success"
        passwords = [value.encode() for key, value in lines if key == "passphrase"]
        for password in passwords or [b"password"]:
            start = time.monotonic()
            if good and passwords and "armored" not in fields:
                check.must_accept(path.name, file, fields["payload"], password)
            else:
                check.must_refuse(path.name, file, password)
            if path.name == "scrypt_work_factor_23" and time.monotonic() - start > 2:
                check.fail(f"{path.name}: refused only after trying it")

        # All files about the payload use a key pair. With a new header they work for us too.
        if path.name.startswith("stream_"):
            salt, _, _ = random_values(check.r)
            key = bytes.fromhex(fields["file key"])
            payload = file[file.index(b"\n", file.index(b"\n--- ") + 1) + 1:]
            file = age.make_header(PASSWORD, salt, key, LOG_N) + payload
            if good:
                check.must_accept(f"{path.name} with password", file, fields["payload"])
            else:
                check.must_refuse(f"{path.name} with password", file)
    if digest.hexdigest() != FILES_SHA256:
        check.fail(f"the official files are not the original ones: {digest.hexdigest()}")
    return len(paths)


def forged_headers(check):
    """Break one rule at a time. All else is right, also the MAC, so only that rule can refuse."""
    salt, key, nonce = random_values(check.r)
    payload = age.encrypt_payload(key, nonce, b"secret")
    version = age.VERSION_LINE
    good = age.stanza(PASSWORD, salt, key, LOG_N)
    salt64, body64 = age.encode(salt), good.split(b"\n")[1]

    def start(name, header, file_key=key):
        """`header` is everything before the last line."""
        mac = age.encode(age.header_mac(file_key, header + b"---"))
        data = payload if file_key == key else age.encrypt_payload(file_key, nonce, b"secret")
        check.must_refuse(f"forged header, {name}", header + b"--- " + mac + b"\n" + data)

    def not_canonical(text):
        # the last character of our texts has unused bits, which must be zero
        letters = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
        return text[:-1] + letters[letters.index(text[-1]) + 1:][:1]

    whole = age.make_header(PASSWORD, salt, key, LOG_N) + payload
    check.must_accept("good header", whole, hashlib.sha256(b"secret").hexdigest())
    for name, junk in (("line end", b"\n"), ("space", b" "), ("byte order mark", b"\xef\xbb\xbf")):
        check.must_refuse(f"{name} before the header", junk + whole)

    start("version 2", b"age-encryption.org/v2\n" + good)
    start("version 11", b"age-encryption.org/v11\n" + good)
    start("space after the version", b"age-encryption.org/v1 \n" + good)
    start("CRLF after the version", b"age-encryption.org/v1\r\n" + good)
    start("CRLF everywhere", (version + good).replace(b"\n", b"\r\n"))
    start("empty line after the version", version + b"\n" + good)

    def arguments(name, text, body=body64):
        start(name, version + b"-> " + text + b"\n" + body + b"\n")

    arguments("no arguments", b"scrypt")
    arguments("no work factor", b"scrypt " + salt64)
    arguments("no salt", b"scrypt 10")
    arguments("extra argument", b"scrypt " + salt64 + b" 10 10")
    arguments("extra space", b"scrypt  " + salt64 + b" 10")
    arguments("space before the type", b" scrypt " + salt64 + b" 10")
    arguments("tab", b"scrypt\t" + salt64 + b" 10")
    arguments("capital letter", b"Scrypt " + salt64 + b" 10")
    arguments("CRLF after the arguments", b"scrypt " + salt64 + b" 10\r")
    # Adding 2^8, 2^16 ... shows numbers that are cut off instead of refused.
    for factor in ("", "0", "010", "+10", "-10", "10 ", "0xa", "1_0", "10.0", "1e1", "\uff11\uff10",
                   "21", "63", "64", "99", *(str(10 + 2**n) for n in (8, 16, 32, 64, 128)),
                   "9" * 5000):
        begin = time.monotonic()
        arguments(f"work factor {factor[:40]!a}", b"scrypt " + salt64 + b" " + factor.encode())
        if time.monotonic() - begin > 2:
            check.fail(f"work factor {factor[:40]!a}: refused only after trying it")
    nine = age.stanza(PASSWORD, salt, key, 9)
    start("work factor '09'", version + nine.replace(b" 9\n", b" 09\n"))
    arguments("padded salt", b"scrypt " + salt64 + b"== 10")
    arguments("salt not canonical", b"scrypt " + not_canonical(salt64) + b" 10")
    for size in (0, 15, 17, 32):
        other = check.r.randbytes(size)
        start(f"salt of {size} bytes", version + age.stanza(PASSWORD, other, key, LOG_N))

    begin = b"-> scrypt " + salt64 + b" 10\n"
    start("padded body", version + begin + body64 + b"=\n")
    start("body not canonical", version + begin + not_canonical(body64) + b"\n")
    start("no body", version + begin + b"\n")
    start("missing body", version + begin)
    start("body in two lines", version + begin + body64[:20] + b"\n" + body64[20:] + b"\n")
    start("empty line after the body", version + begin + body64 + b"\n\n")
    start("empty line before the body", version + begin + b"\n" + body64 + b"\n")
    start("space after the body", version + begin + body64 + b" \n")
    start("space before the body", version + begin + b" " + body64 + b"\n")
    start("CRLF after the body", version + begin + body64 + b"\r\n")
    text = b""
    while b"/" not in text:
        text = age.stanza(PASSWORD, check.r.randbytes(16), key, LOG_N)
    start("base64 for web addresses", version + text.replace(b"/", b"_"))
    for size in (0, 15, 17, 24, 31):
        other = check.r.randbytes(size)
        text = age.stanza(PASSWORD, salt, other, LOG_N)
        start(f"file key of {size} bytes", version + text, other)
    other = check.r.randbytes(32)  # its body fills one line, so an empty line must follow
    start("file key of 32 bytes", version + age.stanza(PASSWORD, salt, other, LOG_N) + b"\n", other)

    unknown = b"-> grease x\n\n"
    second = age.stanza(PASSWORD, check.r.randbytes(16), key, LOG_N)
    start("no stanza", version)
    start("only an unknown stanza", version + unknown)
    start("two scrypt stanzas", version + good + second)
    start("the same stanza twice", version + good + good)
    start("unknown stanza first", version + unknown + good)
    start("unknown stanza second", version + good + unknown)

    head = version + good + b"---"
    mac = age.encode(age.header_mac(key, head))
    for name, end in (
            ("no MAC", b"\n"), ("no last line", b""), ("no space", mac + b"\n"),
            ("two spaces", b"  " + mac + b"\n"), ("space at the end", b" " + mac + b" \n"),
            ("CRLF", b" " + mac + b"\r\n"), ("no line end", b" " + mac),
            ("padding", b" " + mac + b"=\n"), ("cut off", b" " + mac[:-1] + b"\n"),
            ("longer", b" " + mac + b"A\n"), ("16 of 32 bytes", b" " + mac[:21] + b"A\n"),
            ("not canonical", b" " + not_canonical(mac) + b"\n"),
            ("second MAC", b" " + mac + b" " + mac + b"\n"),
            ("only zeros", b" " + b"A" * 43 + b"\n")):
        check.must_refuse(f"MAC, {name}", head + end + payload)
    with_space = age.encode(age.header_mac(key, head + b" "))
    check.must_refuse("MAC that covers the space", head + b" " + with_space + b"\n" + payload)


def cross_check(check):
    r = check.r
    sizes = [0, 1, CHUNK - 1, CHUNK, CHUNK + 1, 2 * CHUNK, 2 * CHUNK + 1]
    sizes += [r.randrange(200), r.randrange(CHUNK), r.randrange(5 * CHUNK)]
    passwords = [PASSWORD, b"x", b" password ", b"0" * 64, "\u00e4\u4e2d".encode() * 300]
    for i, size in enumerate(sizes):
        plain, password = r.randbytes(size), passwords[i % len(passwords)]
        digest = hashlib.sha256(plain).hexdigest()
        for _ in range(2):  # twice, to see that the random values differ
            file = check.encrypt(f"{size} random bytes", plain, password)
            check.must_accept(f"{size} bytes from the program", file, digest, password)
            try:
                file_key, payload = age.read_header(file, password)
            except AgeError:
                continue  # must_accept has reported it
            check.randoms += [age.STANZA.search(file)[1], file_key, payload[:16]]
            if b" 10\n" not in file[:80]:
                check.fail(f"{size} bytes from the program: the work factor is not 2^10")
        salt, file_key, nonce = random_values(r)
        file = age.encrypt(plain, password, salt, file_key, nonce, r.randrange(1, 13))
        check.must_accept(f"{size} bytes from the reference", file, digest, password)
    if len(set(check.randoms)) != len(check.randoms):
        check.fail("the program used a salt, file key or nonce twice")
    return len(sizes)


def damage(check):
    r = check.r
    file, header = check.encrypt_and_split("a small file", r.randbytes(100))
    for i in range(len(file)):
        for bit in range(8) if i < header else [r.randrange(8)]:
            changed = bytearray(file)
            changed[i] ^= 1 << bit
            check.must_refuse(f"bit {bit} of byte {i} changed", bytes(changed))
        check.must_refuse(f"cut off after {i} bytes", file[:i])
    for password in (b"x", PASSWORD + b" ", PASSWORD[:-1], PASSWORD.lower()):
        check.must_refuse(f"wrong password {password}", file, password)

    other = check.encrypt("another small file", r.randbytes(100))
    check.must_refuse("header and payload of different files", file[:header] + other[header:])
    check.must_refuse("two files in a row", file + other)

    for size in (3 * CHUNK + 100, 3 * CHUNK):
        file, start = check.encrypt_and_split("a large file", r.randbytes(size))
        start += 16  # after the nonce
        before = file[:start]
        chunks = [file[i:i + SEALED] for i in range(start, len(file), SEALED)]

        def order(name, *numbers):
            changed = before + b"".join(chunks[i] for i in numbers)
            check.must_refuse(f"{size} bytes, {name}", changed)

        count = len(chunks)
        everything = list(range(count))
        order("all chunks missing")
        order("first chunk missing", *everything[1:])
        order("middle chunk missing", 0, *everything[2:])
        order("last chunk missing", *everything[:-1])
        order("only the last chunk", count - 1)
        order("chunks 0 and 1 swapped", 1, 0, *everything[2:])
        order("last two chunks swapped", *everything[:-2], count - 1, count - 2)
        order("middle chunk twice", 0, 1, 1, *everything[2:])
        order("last chunk twice", *everything, count - 1)
        order("first chunk at the end", *everything, 0)

        borders = [start + i * SEALED for i in range(count)] + [len(file)]
        cuts = {border + i for border in borders for i in (-TAG - 1, -TAG, -1, 0, 1, TAG, TAG + 1)}
        cuts |= {r.randrange(start, len(file)) for _ in range(10)}
        for cut in sorted(cuts):
            if cut < len(file):
                check.must_refuse(f"{size} bytes, cut off after {cut}", file[:cut])
        for extra in (1, TAG - 1, TAG, TAG + 1, SEALED):
            check.must_refuse(f"{size} bytes, {extra} zeros added", file + bytes(extra))
            check.must_refuse(f"{size} bytes, {extra} random added", file + r.randbytes(extra))
        # first and last byte of the data and of the tag of each chunk, and some in between
        places = {border + i for border in borders for i in (-TAG - 1, -TAG, -1, 0)}
        places |= {r.randrange(start, len(file)) for _ in range(20)}
        for i in sorted(places):
            if start <= i < len(file):
                changed = bytearray(file)
                changed[i] ^= 1 << r.randrange(8)
                check.must_refuse(f"{size} bytes, byte {i} changed", bytes(changed))

    # an attacker without the password cannot make this one, but a faulty program could
    salt, key, nonce = random_values(r)
    payload_key = age.hkdf(key, nonce, b"payload")
    header = age.make_header(PASSWORD, salt, key, LOG_N) + nonce
    full = age.seal(payload_key, age.chunk_nonce(0, False), bytes(CHUNK))
    short = age.seal(payload_key, age.chunk_nonce(0, False), bytes(9))
    empty = age.seal(payload_key, age.chunk_nonce(1, True), b"")
    nine = age.seal(payload_key, age.chunk_nonce(1, True), bytes(9))
    check.must_refuse("empty last chunk after a full one", header + full + empty)
    check.must_refuse("short chunk that is not the last", header + short + nine)
    little_endian = age.seal(payload_key, b"\1" + bytes(10) + b"\1", bytes(9))
    check.must_refuse("chunk counter in the wrong byte order", header + full + little_endian)
    check.must_accept("the same file without a mistake", header + full + nine,
                      hashlib.sha256(bytes(CHUNK + 9)).hexdigest())


def main():
    options = [a for a in sys.argv[1:] if a.startswith("--")]
    program, *seed = [a for a in sys.argv[1:] if not a.startswith("--")]
    seed = int(seed[0]) if seed else 1
    check = Checker(Program(program), random.Random(seed))
    files = sizes = 0
    try:
        files = official_files(check)
        forged_headers(check)
        sizes = cross_check(check)
        damage(check)
    except Stopped as e:
        check.fail(str(e))
    if "--messages" in options:
        for name, message in check.messages:
            print(f"{name}: {message}")
    for failure in check.failures[:20]:
        print("FAILED:", failure)
    print(f"seed {seed}: {files} official files, {sizes} sizes in both directions; program and "
          f"reference accepted {check.accepted} good files and refused {check.refused} bad ones; "
          f"{len(check.failures)} failures")
    sys.exit(1 if check.failures else 0)


if __name__ == "__main__":
    main()
