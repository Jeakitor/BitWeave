"""The age format with a password (scrypt), written a second time to check the Rust version.

TEST TOOL ONLY. NEVER USE IT FOR REAL DATA. It is not constant-time, so its running time can
give away secrets, and it takes the random values from the caller.

Written from the specifications alone, not from any other code: https://c2sp.org/age for the
format, RFC 8439 for ChaCha20-Poly1305 and RFC 5869 for HKDF. Only the standard library is used.

    python tests/age_reference.py       runs the test vectors of these RFCs
"""

import base64
import hashlib
import hmac
import re
import struct

CHUNK = 64 * 1024
TAG = 16
MAX_LOG_N = 20  # needs 1 GiB of memory
VERSION_LINE = b"age-encryption.org/v1\n"

# The specification allows many headers, but with a password exactly one stanza. Its salt has
# 16 bytes and its body 32, so every line has a fixed form.
STANZA = re.compile(rb"-> scrypt ([A-Za-z0-9+/]{22}) ([1-9][0-9]*)\n([A-Za-z0-9+/]{43})\n")
END = re.compile(rb"--- ([A-Za-z0-9+/]{43})\n")


class AgeError(Exception):
    pass


# ChaCha20-Poly1305 (RFC 8439)

def chacha20_stream(key, nonce, counter, blocks):
    """Return the key stream of several blocks, which are all computed at the same time.

    Each of the 16 words of the state is one large integer. It holds that word for all blocks,
    with 64 bits of space for each 32-bit value, so that sums and shifts do not collide.
    """
    ones = int.from_bytes(b"\1\0\0\0\0\0\0\0" * blocks, "little")
    mask = 0xFFFFFFFF * ones
    words = struct.unpack("<4I8I", b"expand 32-byte k" + key)
    counters = b"".join(struct.pack("<Q", counter + i) for i in range(blocks))
    start = [word * ones for word in words]
    start.append(int.from_bytes(counters, "little"))
    start += [word * ones for word in struct.unpack("<3I", nonce)]
    x = list(start)

    def rotate(value, n):
        return (value << n | value >> (32 - n)) & mask

    def quarter_round(a, b, c, d):
        x[a] = (x[a] + x[b]) & mask
        x[d] = rotate(x[d] ^ x[a], 16)
        x[c] = (x[c] + x[d]) & mask
        x[b] = rotate(x[b] ^ x[c], 12)
        x[a] = (x[a] + x[b]) & mask
        x[d] = rotate(x[d] ^ x[a], 8)
        x[c] = (x[c] + x[d]) & mask
        x[b] = rotate(x[b] ^ x[c], 7)

    for _ in range(10):
        quarter_round(0, 4, 8, 12)
        quarter_round(1, 5, 9, 13)
        quarter_round(2, 6, 10, 14)
        quarter_round(3, 7, 11, 15)
        quarter_round(0, 5, 10, 15)
        quarter_round(1, 6, 11, 12)
        quarter_round(2, 7, 8, 13)
        quarter_round(3, 4, 9, 14)

    stream = bytearray(64 * blocks)
    for i in range(16):
        word = ((x[i] + start[i]) & mask).to_bytes(8 * blocks, "little")
        for k in range(4):
            stream[4 * i + k::64] = word[k::8]
    return bytes(stream)


def xor(data, stream):
    n = len(data)
    return (int.from_bytes(data, "big") ^ int.from_bytes(stream[:n], "big")).to_bytes(n, "big")


def chacha20(key, nonce, counter, data):
    return xor(data, chacha20_stream(key, nonce, counter, (len(data) + 63) // 64))


def poly1305(key, message):
    r = int.from_bytes(key[:16], "little") & 0x0FFFFFFC0FFFFFFC0FFFFFFC0FFFFFFF
    total = 0
    for i in range(0, len(message), 16):
        block = message[i:i + 16] + b"\1"
        total = (total + int.from_bytes(block, "little")) * r % (2**130 - 5)
    total += int.from_bytes(key[16:], "little")
    return (total % 2**128).to_bytes(16, "little")


def tag_of(one_time_key, aad, ciphertext):
    def padded(data):
        return data + bytes(-len(data) % 16)
    return poly1305(one_time_key, padded(aad) + padded(ciphertext)
                    + struct.pack("<QQ", len(aad), len(ciphertext)))


def seal(key, nonce, plain, aad=b""):
    # block 0 of the stream gives the key for the tag, the data starts at block 1
    stream = chacha20_stream(key, nonce, 0, 1 + (len(plain) + 63) // 64)
    ciphertext = xor(plain, stream[64:])
    return ciphertext + tag_of(stream[:32], aad, ciphertext)


def unseal(key, nonce, sealed, aad=b""):
    """Return None if the tag is wrong."""
    if len(sealed) < TAG:
        return None
    ciphertext, tag = sealed[:-TAG], sealed[-TAG:]
    stream = chacha20_stream(key, nonce, 0, 1 + (len(ciphertext) + 63) // 64)
    if tag_of(stream[:32], aad, ciphertext) != tag:
        return None
    return xor(ciphertext, stream[64:])


# The parts of age

def hkdf(ikm, salt, info):
    """HKDF-SHA-256 for 32 bytes, which is a single step of HKDF-Expand."""
    prk = hmac.digest(salt, ikm, "sha256")
    return hmac.digest(prk, info + b"\1", "sha256")


def encode(data):
    return base64.b64encode(data).rstrip(b"=")


def decode(text):
    data = base64.b64decode(text + b"=" * (-len(text) % 4), validate=True)
    if encode(data) != text:  # unused bits at the end are not zero
        raise AgeError("base64 is not canonical")
    return data


def wrap_key(password, salt, log_n):
    return hashlib.scrypt(password, salt=b"age-encryption.org/v1/scrypt" + salt, n=1 << log_n,
                          r=8, p=1, dklen=32, maxmem=2**31 - 1)


def stanza(password, salt, file_key, log_n):
    body = seal(wrap_key(password, salt, log_n), bytes(12), file_key)
    return b"-> scrypt %s %d\n%s\n" % (encode(salt), log_n, encode(body))


def header_mac(file_key, start):
    """`start` is the header up to and including the three dashes."""
    return hmac.digest(hkdf(file_key, b"", b"header"), start, "sha256")


def make_header(password, salt, file_key, log_n):
    start = VERSION_LINE + stanza(password, salt, file_key, log_n) + b"---"
    return start + b" " + encode(header_mac(file_key, start)) + b"\n"


def read_header(data, password):
    """Return the file key and what follows the header."""
    if not data.startswith(VERSION_LINE):
        raise AgeError("not an age file of version 1")
    found = STANZA.match(data, len(VERSION_LINE))
    if not found:
        raise AgeError("the first stanza is not a valid scrypt stanza")
    end = END.match(data, found.end())
    if not end:
        raise AgeError("the scrypt stanza is not followed by a valid last line")
    salt, body, mac = decode(found[1]), decode(found[3]), decode(end[1])
    if len(found[2]) > 2 or int(found[2]) > MAX_LOG_N:
        raise AgeError("the work factor is too high")
    file_key = unseal(wrap_key(password, salt, int(found[2])), bytes(12), body)
    if file_key is None:
        raise AgeError("wrong password or damaged stanza")
    if header_mac(file_key, data[:end.start() + 3]) != mac:
        raise AgeError("the header was changed")
    return file_key, data[end.end():]


def chunk_nonce(number, last):
    return number.to_bytes(11, "big") + bytes([last])


def encrypt_payload(file_key, nonce, plain):
    key = hkdf(file_key, nonce, b"payload")
    out = [nonce]
    count = max(1, (len(plain) + CHUNK - 1) // CHUNK)  # nothing still gives one empty chunk
    for i in range(count):
        out.append(seal(key, chunk_nonce(i, i == count - 1), plain[i * CHUNK:(i + 1) * CHUNK]))
    return b"".join(out)


def decrypt_payload(file_key, payload):
    if len(payload) < 16:
        raise AgeError("the nonce is cut off")
    key = hkdf(file_key, payload[:16], b"payload")
    out, pos, number = [], 16, 0
    while True:
        sealed = payload[pos:pos + CHUNK + TAG]
        pos += CHUNK + TAG
        last = pos >= len(payload)
        plain = unseal(key, chunk_nonce(number, last), sealed)
        if plain is None:
            raise AgeError(f"chunk {number} is damaged, or not in its place")
        if not plain and number > 0:
            raise AgeError("the last chunk is empty")
        out.append(plain)
        if last:
            return b"".join(out)
        number += 1


def encrypt(plain, password, salt, file_key, nonce, log_n):
    """`salt`, `file_key` and `nonce` are 16 bytes each and random."""
    return make_header(password, salt, file_key, log_n) + encrypt_payload(file_key, nonce, plain)


def decrypt(data, password):
    file_key, payload = read_header(data, password)
    return decrypt_payload(file_key, payload)


def self_test():
    text = (b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the "
            b"future, sunscreen would be it.")
    key = bytes(range(32))

    # RFC 8439, 2.3.2: one block
    block = chacha20_stream(key, bytes.fromhex("000000090000004a00000000"), 1, 1)
    assert block == bytes.fromhex(
        "10f1e7e4d13b5915500fdd1fa32071c4c7d1f4c733c068030422aa9ac3d46c4e"
        "d2826446079faa0914c2d705d98b02a2b5129cd1de164eb9cbd083e8a2503c4e")

    # 2.4.2: encryption
    nonce = bytes.fromhex("000000000000004a00000000")
    ciphertext = chacha20(key, nonce, 1, text)
    assert ciphertext == bytes.fromhex(
        "6e2e359a2568f98041ba0728dd0d6981e97e7aec1d4360c20a27afccfd9fae0b"
        "f91b65c5524733ab8f593dabcd62b3571639d624e65152ab8f530c359f0861d8"
        "07ca0dbf500d6a6156a38e088a22b65e52bc514d16ccf806818ce91ab7793736"
        "5af90bbf74a35be6b40b8eedf2785e42874d")

    # 2.5.2: Poly1305
    one_time_key = bytes.fromhex(
        "85d6be7857556d337f4452fe42d506a80103808afb0db2fd4abff6af4149f51b")
    tag = poly1305(one_time_key, b"Cryptographic Forum Research Group")
    assert tag == bytes.fromhex("a8061dc1305136c6c22b8baf0c0127a9")

    # 2.8.2: both together
    key, nonce = bytes(range(0x80, 0xA0)), bytes.fromhex("070000004041424344454647")
    aad = bytes.fromhex("50515253c0c1c2c3c4c5c6c7")
    sealed = seal(key, nonce, text, aad)
    assert sealed == bytes.fromhex(
        "d31a8d34648e60db7b86afbc53ef7ec2a4aded51296e08fea9e2b5a736ee62d6"
        "3dbea45e8ca9671282fafb69da92728b1a71de0a9e060b2905d6a5b67ecd3b36"
        "92ddbd7f2d778b8c9803aee328091b58fab324e4fad675945585808b4831d7bc"
        "3ff4def08e4b7a9de576d26586cec64b6116"
        "1ae10b594f09e26a7e902ecbd0600691")  # the tag
    assert unseal(key, nonce, sealed, aad) == text
    assert unseal(key, nonce, sealed[:-1] + b"\0", aad) is None

    # many blocks at once must give the same as one after the other
    alone = b"".join(chacha20_stream(key, nonce, i, 1) for i in range(5))
    assert chacha20_stream(key, nonce, 0, 5) == alone

    # RFC 5869, test case 3, the first 32 bytes
    assert hkdf(b"\x0b" * 22, b"", b"") == bytes.fromhex(
        "8da4e775a563c18f715f802a063c5a31b8a11f5c5ee1879ec3454e5f3c738d2d")

    for size in (0, 1, CHUNK, CHUNK + 1):
        plain = bytes(i % 251 for i in range(size))
        file = encrypt(plain, b"secret", bytes(16), key[:16], bytes(16), 10)
        assert decrypt(file, b"secret") == plain
    print("age_reference.py: all test vectors are right")


if __name__ == "__main__":
    self_test()
